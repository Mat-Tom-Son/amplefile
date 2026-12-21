//! Preserve public refs independently of the look-specific native handles.
use super::{outline::Node, Capture};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

fn structural_tokens(nodes: &[Node]) -> Vec<String> {
    nodes
        .iter()
        .map(|node| {
            [
                &node.role,
                &node.subrole,
                &node.identifier,
                &node.name,
                &node.text,
            ]
            .map(|field| field.trim().to_lowercase())
            .join("|")
        })
        .collect()
}

fn structural_keys<'a>(nodes: &[Node], tokens: &'a [String]) -> Vec<Vec<(&'a str, usize)>> {
    let mut counts = HashMap::new();
    let mut keys: Vec<Vec<_>> = Vec::with_capacity(nodes.len());
    for (n, token) in nodes.iter().zip(tokens) {
        let token = token.as_str();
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
    let native = previous
        .iter()
        .enumerate()
        .filter(|(_, node)| !node.wire.is_empty())
        .map(|(index, node)| (node.wire.as_str(), index))
        .collect::<HashMap<_, _>>();
    let previous_tokens = structural_tokens(previous);
    let structure = by_unique(structural_keys(previous, &previous_tokens).into_iter());
    let next_tokens = structural_tokens(next);
    let next_structure = structural_keys(next, &next_tokens);
    let mut reserved = HashSet::new();
    let matches = next
        .iter()
        .zip(next_structure)
        .map(|(node, key)| {
            native
                .get(node.wire.as_str())
                .copied()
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

fn properties(node: &Node, parent: Option<&str>) -> [(&'static str, Value); 9] {
    [
        ("title", json!(node.name)),
        ("description", json!(node.text)),
        ("value", json!(node.value)),
        ("capabilities", json!(node.capabilities)),
        ("focused", json!(node.focused)),
        ("selected", json!(node.selected)),
        ("disabled", json!(node.disabled)),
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

struct Delta {
    changes: Vec<String>,
    full: Option<&'static str>,
}

impl Delta {
    fn changes(&self) -> String {
        if self.changes.is_empty() {
            "(no element changes)".into()
        } else {
            self.changes.join("\n")
        }
    }
}

fn delta(previous: &Capture, next: &Capture) -> Delta {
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
    Delta { changes, full }
}

pub(super) fn wait_result(
    observed: &mut Value,
    headline: &str,
    previous: &Capture,
    next: &Capture,
) {
    #[cfg(target_os = "macos")]
    if next.image_size.is_some() {
        // Keep the image and its coordinate basis together, including on a full refresh.
        replace_with_diff(observed, previous, next);
        let text = observed["content"][0]["text"].as_str().unwrap_or_default();
        observed["content"][0]["text"] = format!("{headline}\n{text}").into();
        return;
    }
    let view = wait_view(previous, next);
    observed["content"] = json!([{"type":"text","text":format!("{headline}\n{view}")}]);
}

fn wait_view(previous: &Capture, next: &Capture) -> String {
    let delta = delta(previous, next);
    if delta.full.is_some() {
        let view = super::outline::folded_outline(&next.nodes).1;
        if cfg!(target_os = "macos") {
            format!(
                "Use stateId {} for subsequent actions and queries.\n{view}",
                next.id
            )
        } else {
            view
        }
    } else {
        format!(
            "{}\nUse stateId {} for subsequent actions and queries.",
            delta.changes(),
            next.id
        )
    }
}

pub(super) fn replace_with_diff(result: &mut Value, previous: &Capture, next: &Capture) {
    let Some(text) = result["content"][0]["text"].as_str() else {
        return;
    };
    let Some((headline, outline)) = text.split_once("\n\nOutline (") else {
        return;
    };
    let delta = delta(previous, next);
    let text = if let Some(reason) = delta.full {
        format!(
            "{headline}\n\n{}",
            format!("Outline ({outline}").replacen(
                "):\n",
                &format!(", full view: {reason}):\n"),
                1
            )
        )
    } else {
        let changes = delta.changes();
        let count = delta.changes.len();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::outline::{flatten, Window};
    use std::time::Instant;

    struct Transition<'a> {
        description: &'a str,
        before: &'a [(&'a str, &'a str)],
        after: &'a [(&'a str, &'a str)],
        refs: &'a [&'a str],
        changes: &'a [&'a str],
    }

    // These cases use the release's wire-first rule and its normalized
    // same-label sibling ordinals when new native handles are minted.
    const TRANSITIONS: &[Transition<'_>] = &[
        Transition {
            description: "reorder distinct buttons whose native handles changed",
            before: &[("a", "Open"), ("b", "Save")],
            after: &[("new-b", "Save"), ("new-a", "Open")],
            refs: &["@e1", "@e3", "@e2"],
            changes: &[],
        },
        Transition {
            description: "normalized labels match after reordering",
            before: &[("a", "Open"), ("b", "Save")],
            after: &[("new-b", " save "), ("new-a", "Open")],
            refs: &["@e1", "@e3", "@e2"],
            changes: &[r#"~ @e3 (@e1 > @e3) title=" save ""#],
        },
        Transition {
            description: "identical siblings reorder with stable native handles",
            before: &[("first", "Open"), ("second", "Open")],
            after: &[("second", "Open"), ("first", "Open")],
            refs: &["@e1", "@e3", "@e2"],
            changes: &[],
        },
        Transition {
            description: "first identical button disappears, second retains its native handle",
            before: &[("first", "Open"), ("second", "Open")],
            after: &[("second", "Open")],
            refs: &["@e1", "@e3"],
            changes: &["- @e2 from @e1"],
        },
        Transition {
            description:
                "first identical button disappears and the survivor gets a new native handle",
            before: &[("first", "Open"), ("second", "Open")],
            after: &[("new-second", "Open")],
            refs: &["@e1", "@e2"],
            changes: &["- @e3 from @e1"],
        },
        Transition {
            description: "remove and add buttons in one capture",
            before: &[("a", "Open"), ("b", "Save")],
            after: &[("c", "Close"), ("b", "Save")],
            refs: &["@e1", "@e4", "@e3"],
            changes: &[r#"+ @e4 under @e1 "Close""#, "- @e2 from @e1"],
        },
    ];

    fn capture(id: &str, buttons: &[(&str, &str)]) -> Capture {
        let children = buttons
            .iter()
            .map(|(wire, title)| json!({"ref":wire,"role":"button","title":title}))
            .collect::<Vec<_>>();
        let mut nodes = Vec::new();
        flatten(
            &json!({"ref":"window","role":"window","children":children}),
            None,
            0,
            &mut nodes,
        );
        Capture {
            id: id.into(),
            look: id.into(),
            root: Window {
                id: "@r1".into(),
                wire: "window".into(),
                pid: 1,
                title: "Fixture".into(),
                app: "Fixture".into(),
            },
            epoch: 0,
            time: Instant::now(),
            nodes,
            #[cfg(target_os = "macos")]
            mode: crate::session::ObservationMode::Fused,
            image_size: None,
            text_search_allowed: false,
            last_element_id: 3,
            note: Default::default(),
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn visual_text_keeps_frozen_click_targets_beyond_ax_budget() {
        use crate::session::{action, note::WindowNote, ObservationMode};
        let mut children = (1..512)
            .map(|i| json!({"ref":format!("control-{i}"),"role":"Button"}))
            .collect::<Vec<_>>();
        children.push(
            json!({"ref":"line-1","role":"RecognizedText","title":"Find 😀","pictureOnly":true,
            "rect":{"x":10,"y":20,"w":60,"h":10}}),
        );
        let mut cap = capture("new", &[]);
        cap.nodes.clear();
        flatten(
            &json!({"ref":"window","role":"window","children":children}),
            None,
            0,
            &mut cap.nodes,
        );
        cap.mode = ObservationMode::SearchText;
        cap.image_size = Some((128, 128));
        assert!(cap.successor_mode() == ObservationMode::SearchText);
        cap.note = WindowNote::observe(&cap.nodes, &json!({}), None);
        let note = cap.note.render(&cap.root);
        assert!(!note.contains("pairing"));
        assert!(!note.contains("find"));
        let line = cap.node("@e513").unwrap();
        assert_eq!(crate::mac_text_page(&line.value, 0, 6)["text"], "Find ");
        assert_eq!(crate::mac_text_page(&line.value, 6, 10)["text"], "😀");
        assert_eq!(crate::mac_text_page(&line.value, 100, 10)["offset"], 7);
        let search = cap
            .search(&json!({"text":"Find","capability":"click"}), false)
            .unwrap();
        let text = search["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("@e513 RecognizedText"));
        assert!(text.contains("{click,readText} center (40,25)"));
        let click = json!({"action":"click","ref":"@e513"});
        let steps = action::steps(&cap, &json!({"actions":[click]})).unwrap();
        assert_eq!(steps[0]["target"], json!({"x":40.0,"y":25.0}));
        for bad_step in [
            json!({"action":"press","ref":"@e513"}),
            json!({"action":"setText","ref":"@e513","text":"value"}),
            json!({"action":"scroll","x":10,"y":10,"scrollY":0.4}),
            json!({"action":"drag","path":[[5,5],{"x":5,"y":5},[5,5]]}),
        ] {
            assert!(action::steps(&cap, &json!({"actions":[click,bad_step]})).is_err());
        }
        for condition in [
            json!({"ref":"@e513"}),
            json!({"scopeRef":"@e513","text":"Find"}),
            json!({"role":"RecognizedText","text":"Find"}),
        ] {
            assert!(action::condition(&cap, &condition).is_err());
        }
        assert_eq!(
            action::condition(&cap, &json!({"text":"Find","timeoutMs":222})).unwrap()["timeoutMs"],
            222
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wait_refresh_keeps_image_coordinates_and_current_id() {
        let before = capture("old", &[]);
        let mut next = capture("new", &[]);
        next.nodes[0].role = "sheet".into();
        assert!(wait_view(&before, &next).contains("stateId new"));
        next.image_size = Some((40, 20));
        let mut answer = json!({"content":[{"type":"text","text":
            "Observed window.\n\nvisualText Window image 40 × 20 pixels, stateId new.\n\nOutline (1 node, stateId new):\n@e1 sheet"},
            {"type":"image","data":"pixels"}]});
        wait_result(&mut answer, "Condition appeared.", &before, &next);
        let text = answer["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("Condition appeared."));
        assert!(text.contains("40 × 20 pixels, stateId new"));
        assert_eq!(answer["content"][1]["data"], "pixels");
    }

    #[test]
    fn stable_refs_follow_release_wire_identity_and_duplicate_ordinals() {
        for case in TRANSITIONS {
            let before = capture("old", case.before);
            let mut after = capture("new", case.after);
            stabilize(&before.nodes, &mut after.nodes);
            let refs: Vec<_> = after.nodes.iter().map(|node| node.id.as_str()).collect();
            assert_eq!(refs, case.refs, "{}", case.description);
        }
    }

    #[test]
    fn observation_diff_names_each_added_removed_and_updated_ref() {
        for case in TRANSITIONS {
            let before = capture("old", case.before);
            let mut after = capture("new", case.after);
            stabilize(&before.nodes, &mut after.nodes);
            let mut result = json!({
                "content": [
                    {
                        "type": "text",
                        "text": "Observed window\n\nOutline (fixture):\nfull snapshot"
                    }
                ]
            });
            replace_with_diff(&mut result, &before, &after);
            let text = result["content"][0]["text"].as_str().unwrap();
            let expected = if case.changes.is_empty() {
                "(no element changes)".to_owned()
            } else {
                case.changes.join("\n")
            };
            assert_eq!(
                text,
                format!(
                    "Observed window\n\nChanges ({}, old → new):\n{expected}\nUse stateId new for subsequent actions and queries.",
                    case.changes.len()
                ),
                "{}",
                case.description
            );
        }
    }
}
