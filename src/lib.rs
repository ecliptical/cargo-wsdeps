use cargo_metadata::{
    Dependency, DependencyKind, Package,
    camino::{Utf8Path, Utf8PathBuf},
    cargo_platform::Platform,
};
use cargo_toml::{DepsSet, Manifest, Workspace};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;

pub mod diff;
pub mod show;

/// Describes the dependency of a workspace member crate.
#[derive(Debug, Clone)]
pub struct MemberDependency {
    /// Member crate name.
    pub name: String,
    /// Path to the manifest file of the member crate.
    pub manifest_path: Utf8PathBuf,
    /// Dependency of the member crate.
    pub dependency: Dependency,
}

/// Dependencies to add to and remove from the workspace, and single-use
/// workspace dependencies to move back into their member. A member can
/// declare one dependency in several tables (for example `[dependencies]` and
/// `[target.'cfg(unix)'.dev-dependencies]`), so each list holds one entry per
/// declaration, not per member.
pub type PartitionedDependencies = (
    BTreeMap<String, Vec<MemberDependency>>,
    BTreeSet<String>,
    BTreeMap<String, Vec<MemberDependency>>,
);

/// A dependency declaration in a member manifest: the dependency name, the
/// kind of table it is in, and the platform of the `[target.<cfg>]` table it
/// is under (`None` for a top-level table).
type Declaration = (String, DependencyKind, Option<Platform>);

/// The declarations in a member manifest that inherit from the workspace
/// (`foo.workspace = true`), in top-level and `[target.<cfg>]` tables.
fn inherited_declarations(manifest_path: &Utf8Path) -> anyhow::Result<HashSet<Declaration>> {
    let content = fs::read_to_string(manifest_path.as_std_path())?;
    let manifest = Manifest::from_str(&content)?;

    let mut tables: Vec<(Option<Platform>, DependencyKind, &DepsSet)> = vec![
        (None, DependencyKind::Normal, &manifest.dependencies),
        (
            None,
            DependencyKind::Development,
            &manifest.dev_dependencies,
        ),
        (None, DependencyKind::Build, &manifest.build_dependencies),
    ];
    for (cfg, target) in &manifest.target {
        let platform: Platform = cfg.parse()?;
        tables.push((
            Some(platform.clone()),
            DependencyKind::Normal,
            &target.dependencies,
        ));
        tables.push((
            Some(platform.clone()),
            DependencyKind::Development,
            &target.dev_dependencies,
        ));
        tables.push((
            Some(platform),
            DependencyKind::Build,
            &target.build_dependencies,
        ));
    }

    let mut inherited = HashSet::new();
    for (platform, kind, deps) in tables {
        for (name, dep) in deps {
            if matches!(dep, cargo_toml::Dependency::Inherited(_)) {
                inherited.insert((name.clone(), kind, platform.clone()));
            }
        }
    }

    Ok(inherited)
}

/// The number of distinct members among the given declarations.
fn member_count<'a>(declarations: impl IntoIterator<Item = &'a MemberDependency>) -> usize {
    declarations
        .into_iter()
        .map(|md| &md.manifest_path)
        .collect::<HashSet<_>>()
        .len()
}

pub fn partition_dependencies(
    workspace: &Workspace,
    selected: &[&Package],
    unselected: &[&Package],
    aggressive: bool,
) -> anyhow::Result<PartitionedDependencies> {
    let current_deps: HashSet<_> = workspace.dependencies.keys().cloned().collect();

    // Workspace deps inherited (`foo.workspace = true`) by members outside the
    // selection. These are invisible to the selection-scoped analysis below,
    // but removing their workspace entry would strand the inheriting member's
    // `foo.workspace = true` with nothing to inherit from. Keep them pinned so
    // a narrowed selection (e.g. running without `--workspace` when a member is
    // absent from `default-members`) can't silently delete a dep the rest of
    // the workspace still relies on.
    let mut pinned: HashSet<String> = HashSet::new();
    for &member in unselected {
        for (name, _, _) in inherited_declarations(&member.manifest_path)? {
            if current_deps.contains(&name) {
                pinned.insert(name);
            }
        }
    }

    // Declarations of each dep, split by how the member declares it:
    //   - `needed_deps`: declared inline (`foo = "1"` or `foo = { version = ... }`)
    //   - `ws_users`: declared as `foo.workspace = true`
    // cargo_metadata lists a dependency once per table it is declared in, and
    // does not expose the `workspace` flag, so we re-parse each member manifest
    // with cargo_toml to detect it, matching on the table as well as the name.
    let mut needed_deps: BTreeMap<String, Vec<MemberDependency>> = BTreeMap::new();
    let mut ws_users: BTreeMap<String, Vec<MemberDependency>> = BTreeMap::new();

    for &member in selected {
        let inherited = inherited_declarations(&member.manifest_path)?;
        for dep in member.dependencies.iter() {
            let is_inherited =
                inherited.contains(&(dep.name.clone(), dep.kind, dep.target.clone()));
            // Inline `path = ".."` references to sibling crates aren't workspace
            // candidates — skip them. But inherited deps (`foo.workspace = true`)
            // must always be tracked, even when the workspace entry itself is a
            // path dependency: cargo_metadata resolves the member's reference
            // with `path` set, and dropping it here would cause the tool to
            // delete the still-referenced workspace entry.
            if !is_inherited && dep.path.is_some() {
                continue;
            }
            let md = MemberDependency {
                name: member.name.to_string(),
                manifest_path: member.manifest_path.clone(),
                dependency: dep.clone(),
            };
            if is_inherited {
                ws_users.entry(dep.name.clone()).or_default().push(md);
            } else {
                needed_deps.entry(dep.name.clone()).or_default().push(md);
            }
        }
    }

    // Sort inline users for stable output, then decide which inline members
    // need to be converted to `workspace = true`. A dep is worth sharing only
    // when 2+ distinct members use it in total (inline + already-inherited),
    // however many tables each declares it in, and there must be at least one
    // inline holdout to convert.
    needed_deps.retain(|name, members| {
        members.sort_by(|a, b| a.name.cmp(&b.name));
        let inherited = ws_users.get(name).into_iter().flatten();
        !members.is_empty() && member_count(members.iter().chain(inherited)) > 1
    });

    // A workspace dep is kept if at least one member still references it
    // (either inline as a holdout, or via `workspace = true`), or if a member
    // outside the selection inherits it.
    let (common, mut remove) = current_deps
        .into_iter()
        .partition::<BTreeSet<_>, _>(|name| {
            needed_deps.contains_key(name) || ws_users.contains_key(name) || pinned.contains(name)
        });

    // --aggressive: move a workspace dep back into the sole member that uses
    // it, but only when exactly one member inherits it and no other member
    // references it inline (otherwise consolidation would re-add it). The
    // member may inherit it in several tables; each one is moved inline. A dep
    // pinned by an out-of-selection inheritor is never pulled inline: the
    // workspace entry it inherits from must stay.
    let mut inline: BTreeMap<String, Vec<MemberDependency>> = BTreeMap::new();
    if aggressive {
        for name in &common {
            let inline_count = needed_deps.get(name).map(|v| v.len()).unwrap_or(0);
            if !pinned.contains(name)
                && inline_count == 0
                && ws_users
                    .get(name)
                    .is_some_and(|users| member_count(users) == 1)
                && let Some(users) = ws_users.remove(name)
            {
                inline.insert(name.clone(), users);
                remove.insert(name.clone());
            }
        }
    }

    Ok((needed_deps, remove, inline))
}
