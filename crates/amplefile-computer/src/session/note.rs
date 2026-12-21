//! Track which top-level regions of a window the Worker has explored.
use super::outline::{label, Node, Window};
use serde_json::{json, Value};
use std::{collections::HashSet, fmt::Write};

#[derive(Clone, Default)]
pub(super) struct WindowNote {
    pairing: &'static str,
    regions: Vec<Region>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Region {
    key: String,
    label: String,
    status: &'static str,
    detail: String,
}

pub(super) fn region_ancestor<'a>(nodes: &'a [Node], mut node: &'a Node) -> &'a Node {
    while let Some(parent) = node.parent.filter(|&index| index != 0) {
        node = &nodes[parent];
    }
    node
}

fn normalized_label(node: &Node) -> String {
    let text = [label(node), &node.role, &node.id]
        .into_iter()
        .find(|text| !text.trim().is_empty())
        .unwrap_or("");
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(super) fn region_key(node: &Node) -> String {
    let role = if node.role.is_empty() {
        "AXUnknown"
    } else {
        node.role.as_str()
    };
    if node.identifier.is_empty() {
        format!("{role}:{}", normalized_label(node))
    } else {
        format!("{role}:{}", node.identifier)
    }
}

impl WindowNote {
    pub(super) fn observe(nodes: &[Node], look: &Value, previous: Option<&Self>) -> Self {
        let pairing = match look["window"]["metadata"]["pairing"]["confidence"].as_str() {
            Some("exact") => "exact",
            Some("high") => "high",
            None if cfg!(target_os = "macos") => "",
            _ => "low",
        };
        let mut regions: Vec<_> = nodes
            .iter()
            .filter(|node| node.parent == Some(0) || nodes.len() == 1)
            .filter(|node| !cfg!(target_os = "macos") || !node.picture_only)
            .map(|node| Region {
                key: region_key(node),
                label: normalized_label(node),
                status: "seen",
                detail: String::new(),
            })
            .collect();
        let seen: HashSet<_> = regions.iter().map(|region| region.key.clone()).collect();
        if let Some(previous) = previous {
            for old in &previous.regions {
                if old.status != "never-looked" && !seen.contains(&old.key) {
                    regions.push(Region {
                        status: "changed",
                        detail: "not matched in latest look".into(),
                        ..old.clone()
                    });
                }
            }
        }
        let mut frontier = nodes.iter().collect::<Vec<_>>();
        // The released outline indexes nodes breadth first.
        frontier.sort_by_key(|node| node.depth);
        for node in frontier {
            let ancestor = region_ancestor(nodes, node);
            let mut add_frontier = |kind, detail| {
                regions.push(Region {
                    key: format!("{}:{kind}:{}", region_key(ancestor), node.id),
                    label: normalized_label(ancestor),
                    status: "never-looked",
                    detail,
                });
            };
            if let Some((seen, total)) = node.scroll_extent.filter(|(seen, total)| seen < total) {
                add_frontier("scroll", format!("{total} rows, {seen} seen"));
            }
            if node.truncated {
                add_frontier("truncated", "subtree not walked".into());
            }
        }
        let mut unique = HashSet::new();
        regions.retain(|region| {
            unique.insert((region.key.clone(), region.status, region.detail.clone()))
        });
        // Captures are bounded. Limit the history of disappeared regions, too.
        regions.truncate(1024);
        Self { pairing, regions }
    }

    pub(super) fn mark_action(&mut self, key: &str) {
        if let Some(region) = self.regions.iter_mut().find(|region| region.key == key) {
            region.status = "changed";
            region.detail = "acted here".into();
        }
    }

    pub(super) fn region_changed(&self, nodes: &[Node], target: &Node) -> bool {
        let key = region_key(region_ancestor(nodes, target));
        self.regions
            .iter()
            .any(|r| r.key == key && r.status == "changed")
    }

    pub(super) fn render(&self, window: &Window) -> String {
        let title: String = window.title.chars().take(512).collect();
        let pairing = if cfg!(target_os = "macos") && self.pairing.is_empty() {
            String::new()
        } else {
            format!("pairing {}, ", self.pairing)
        };
        let mut text = format!(
            "note {} {} ({pairing}looked just now)",
            window.id,
            json!(title)
        );
        for region in self.regions.iter().take(64) {
            let label: String = region.label.chars().take(512).collect();
            let _ = write!(text, "\n  {label:14} {}", region.status);
            if !region.detail.is_empty() {
                let _ = write!(text, "   ({})", region.detail);
            }
        }
        if self.regions.len() > 64 {
            let _ = write!(
                text,
                "\n  … {} more note regions; use search_ui or expand_ui",
                self.regions.len() - 64,
            );
        }
        if text.len() > 8 * 1024 {
            let mut end = 8 * 1024;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str("\n… note byte budget reached");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::outline::{flatten, Capture};

    #[test]
    fn semantic_search_uses_release_note_paths_and_empty_result_text() -> std::io::Result<()> {
        let mut nodes = Vec::new();
        let look = json!({"window":{"metadata":{"pairing":{"confidence":"exact"}}}});
        flatten(
            &json!({
                "ref": "window", "role": "AXWindow", "title": "Fixture",
                "children": [
                    {"ref":"group", "role":"AXGroup", "title":"Document Tools",
                     "children":[{"ref":"save", "role":"AXButton","title":"Save","canPress":true}]}
                ],
            }),
            None,
            0,
            &mut nodes,
        );
        let root = Window {
            id: "@r1".into(),
            wire: "window".into(),
            pid: 1,
            title: "Fixture".into(),
            app: "Fixture".into(),
        };
        assert_eq!(
            WindowNote::observe(&nodes, &json!({"window":{"windowId":11}}), None).render(&root),
            if cfg!(target_os = "macos") {
                "note @r1 \"Fixture\" (looked just now)\n  document tools seen"
            } else {
                "note @r1 \"Fixture\" (pairing low, looked just now)\n  document tools seen"
            },
        );
        let note = WindowNote::observe(&nodes, &look, None);
        let capture = Capture {
            id: "state-id".into(),
            look: "look-id".into(),
            root,
            note,
            nodes,
            epoch: 0,
            time: std::time::Instant::now(),
            #[cfg(target_os = "macos")]
            mode: crate::session::ObservationMode::Fused,
            image_size: None,
            text_search_allowed: false,
            last_element_id: 3,
        };
        let search = |text, escalated| capture.search(&json!({"text":text}), escalated);
        let actions = if cfg!(target_os = "macos") {
            " {press}"
        } else {
            ""
        };
        assert_eq!(
            search("Save", false)?["content"][0]["text"],
            format!(
                concat!(
                    "note @r1 \"Fixture\" (pairing exact, looked just now)\n",
                    "  document tools seen\n\n",
                    "Found 1 outline match; returned 1.\n",
                    "@e3 AXButton \"Save\" [exact]{}\n",
                    "  path: AXWindow \"Fixture\" ▸ AXGroup \"Document Tools\" ▸ AXButton \"Save\"",
                ),
                actions
            )
        );
        assert_eq!(
            search("Icelandic summer", true)?["content"][0]["text"],
            concat!(
                "note @r1 \"Fixture\" (pairing exact, looked just now)\n",
                "  document tools seen\n\n",
                "Found 0 outline matches; returned 0. ",
                "Text recognition was run for this search after the outline had no matches.\n",
            )
        );
        Ok(())
    }
}
