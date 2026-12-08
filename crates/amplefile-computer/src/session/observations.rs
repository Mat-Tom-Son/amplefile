//! Preserve public refs independently of the look-specific native handles.
use super::{outline::Node, Capture};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

type StructuralToken<'a> = [&'a str; 5];

fn structural_keys(nodes: &[Node]) -> Vec<Vec<(StructuralToken<'_>, usize)>> {
    let mut counts = HashMap::new();
    let mut keys: Vec<Vec<_>> = Vec::with_capacity(nodes.len());
    for n in nodes {
        let token = [
            n.role.as_str(),
            n.subrole.as_str(),
            n.identifier.as_str(),
            n.name.as_str(),
            n.text.as_str(),
        ];
        let next = counts.entry((n.parent, token)).or_insert(0);
        let mut key = n
            .parent
            .map_or_else(Vec::new, |parent| keys[parent].clone());
        key.push((token, *next));
        *next += 1;
        keys.push(key);
    }
    keys
}

fn by_unique<T: std::hash::Hash + Eq>(keys: impl Iterator<Item = T>) -> HashMap<T, Option<usize>> {
    let mut result = HashMap::new();
    for (index, key) in keys.enumerate() {
        result
            .entry(key)
            .and_modify(|slot| *slot = None)
            .or_insert(Some(index));
    }
    result
}

pub(super) fn stabilize(previous: &[Node], next: &mut [Node]) {
    let native = by_unique(previous.iter().map(|n| n.wire.as_str()));
    let identifiers = by_unique(
        previous
            .iter()
            .map(|n| (n.role.as_str(), n.identifier.as_str())),
    );
    let structure = by_unique(structural_keys(previous).into_iter());
    let next_structure = structural_keys(next);
    let next_identifiers = by_unique(
        next.iter()
            .map(|n| (n.role.as_str(), n.identifier.as_str())),
    );
    let mut reserved = HashSet::new();
    let matches = next
        .iter()
        .zip(next_structure)
        .map(|(node, key)| {
            let identity = (node.role.as_str(), node.identifier.as_str());
            native
                .get(node.wire.as_str())
                .copied()
                .flatten()
                .or_else(|| {
                    let unique = !node.identifier.is_empty()
                        && next_identifiers.get(&identity).is_some_and(Option::is_some);
                    unique
                        .then(|| identifiers.get(&identity).copied().flatten())
                        .flatten()
                })
                .or_else(|| structure.get(&key).copied().flatten())
                .filter(|index| reserved.insert(*index))
        })
        .collect::<Vec<_>>();
    let mut next_id = previous
        .iter()
        .filter_map(|n| n.id.strip_prefix("@e")?.parse::<usize>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    for (node, accepted) in next.iter_mut().zip(matches) {
        node.id = if let Some(index) = accepted {
            previous[index].id.clone()
        } else {
            let id = format!("@e{next_id}");
            next_id += 1;
            id
        };
    }
}

fn properties(node: &Node, parent: Option<&str>) -> [(&'static str, Value); 7] {
    [
        ("title", json!(node.name)),
        ("description", json!(node.text)),
        ("value", json!(node.value)),
        ("capabilities", json!(node.capabilities)),
        ("focused", json!(node.focused)),
        ("parent", json!(parent)),
        ("truncated", json!(node.truncated)),
    ]
}

fn parent<'a>(node: &Node, observation: &'a Capture) -> Option<&'a str> {
    node.parent.map(|p| observation.nodes[p].id.as_str())
}

fn path(node: &Node, observation: &Capture) -> String {
    let mut refs = vec![node.id.as_str()];
    let mut ancestor = node.parent;
    while let Some(index) = ancestor {
        let node = &observation.nodes[index];
        refs.push(node.id.as_str());
        ancestor = node.parent;
    }
    refs.reverse();
    refs.join(" > ")
}

pub(super) fn replace_with_diff(result: &mut Value, previous: &Capture, next: &Capture) {
    let Some(text) = result["content"][0]["text"].as_str() else {
        return;
    };
    let Some((headline, outline)) = text.split_once("\n\nOutline (") else {
        return;
    };
    let same_root = previous
        .nodes
        .first()
        .zip(next.nodes.first())
        .is_some_and(|(a, b)| a.role == b.role && a.subrole == b.subrole);
    let before: HashMap<_, _> = previous.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let after: HashSet<_> = next.nodes.iter().map(|n| n.id.as_str()).collect();
    let mut changes = Vec::new();
    let mut known = 0;
    for node in &next.nodes {
        let new_parent = parent(node, next);
        if let Some(old) = before.get(node.id.as_str()) {
            known += 1;
            let diff = properties(node, new_parent)
                .into_iter()
                .zip(properties(old, parent(old, previous)))
                .filter(|(new, old)| new.1 != old.1)
                .map(|((key, value), _)| format!("{key}={value}"))
                .collect::<Vec<_>>();
            if !diff.is_empty() {
                changes.push(format!(
                    "~ {} ({}) {}",
                    node.id,
                    path(node, next),
                    diff.join(", ")
                ));
            }
        } else {
            let context = new_parent.map_or_else(String::new, |id| format!(" under {id}"));
            let label = [&node.name, &node.text, &node.value, &node.role]
                .into_iter()
                .find(|s| !s.is_empty())
                .map(String::as_str)
                .unwrap_or("node");
            changes.push(format!("+ {}{context} {}", node.id, json!(label)));
        }
    }
    for node in previous
        .nodes
        .iter()
        .filter(|n| !after.contains(n.id.as_str()))
    {
        let context = parent(node, previous).map_or_else(String::new, |id| format!(" from {id}"));
        changes.push(format!("- {}{context}", node.id));
    }
    let count = changes.len();
    let max = previous.nodes.len().max(next.nodes.len());
    let full = if !same_root {
        Some("root_replaced")
    } else if next.nodes.len() > 8 && known * 5 < next.nodes.len() * 2 {
        Some("identity_confidence_low")
    } else if count > 100 || (count > 20 && count * 100 > max * 65) {
        Some("change_budget_exceeded")
    } else {
        None
    };
    let text = if let Some(reason) = full {
        format!(
            "{headline}\n\n{}",
            format!("Outline ({outline}").replacen(
                "):\n",
                &format!(", full view: {reason}):\n"),
                1
            )
        )
    } else {
        let changes = if changes.is_empty() {
            "(no element changes)".into()
        } else {
            changes.join("\n")
        };
        let image_reason = outline
            .split_once("\n\n")
            .map(|(_, reason)| format!("\n\n{reason}"))
            .unwrap_or_default();
        format!(
            "{headline}\n\nChanges ({count}, {} → {}):\n{changes}\nUse stateId {} for subsequent actions and queries.{image_reason}",
            previous.id, next.id, next.id
        )
    };
    result["content"][0]["text"] = text.into();
}
