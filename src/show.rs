use std::collections::{BTreeMap, BTreeSet};

use crate::MemberDependency;

/// Comma-separated names of the members, each listed once even when it
/// declares the dependency in several tables.
fn member_names(members: &[MemberDependency]) -> String {
    members
        .iter()
        .map(|member| member.name.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn print_changes(
    add: &BTreeMap<String, Vec<MemberDependency>>,
    remove: &BTreeSet<String>,
    inline: &BTreeMap<String, Vec<MemberDependency>>,
) {
    if !add.is_empty() {
        println!("Move dependencies from individual crates to [workspace.dependencies]:");
        for (name, members) in add {
            println!("  {name}: {}", member_names(members));
        }
    }

    if !inline.is_empty() {
        println!(
            "Move single-use dependencies from [workspace.dependencies] back into the member:"
        );
        for (name, members) in inline {
            println!("  {name}: {}", member_names(members));
        }
    }

    if !remove.is_empty() {
        let remove_only: Vec<&String> =
            remove.iter().filter(|n| !inline.contains_key(*n)).collect();
        if !remove_only.is_empty() {
            println!("Remove dependencies from [workspace.dependencies]:");
            for name in remove_only {
                println!("  {name}");
            }
        }
    }
}
