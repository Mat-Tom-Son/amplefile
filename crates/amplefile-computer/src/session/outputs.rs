use super::{bad, Result};
use serde_json::{json, Value};
use std::collections::VecDeque;

const PAGE: usize = 16 * 1024;
const FIELD_MAX: usize = 16 * 1024 * 1024;
const TOTAL_MAX: usize = 64 * 1024 * 1024;
#[derive(Default)]
pub(super) struct Pages {
    entries: VecDeque<(String, String, bool)>,
    counter: u64,
    bytes: usize,
}
fn end(s: &str, n: usize) -> usize {
    s.floor_char_boundary(n.min(s.len()))
}
impl Pages {
    pub fn bound(&mut self, tool: &str, result: &mut Value) {
        let Some(parts) = result["content"].as_array_mut() else {
            return;
        };
        let text = parts
            .iter()
            .filter(|v| v["type"] == "text")
            .filter_map(|v| v["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if text.len() <= 48 * 1024 && text.split('\n').count() <= 2000 {
            return;
        }
        self.counter += 1;
        let key = format!("@o{}", self.counter);
        let retained = if cfg!(target_os = "macos") {
            text.len()
        } else {
            end(&text, FIELD_MAX)
        };
        let prefix = &text[..end(&text, PAGE)];
        let preview = prefix.split('\n').take(1996).collect::<Vec<_>>().join("\n");
        let mut availability = continue_line(&key, preview.len());
        if retained < text.len() {
            availability.push_str(&format!(
                "; only the first {retained} bytes were stored, so refine for the remainder"
            ));
        }
        let message = format!(
            "{preview}\n\noutput truncated: returned {} of {} utf-8 bytes\nrefine: {}\n{availability}",
            preview.len(), text.len(), refinement(tool),
        );
        let complete = retained == text.len();
        let stored = if complete {
            text
        } else {
            text[..retained].to_owned()
        };
        self.entries.push_back((key, stored, complete));
        self.bytes += retained;
        // Evict old results under pressure, never the continuation we just promised.
        while self.entries.len() > 1 && self.bytes > TOTAL_MAX {
            let Some((_, oldest, _)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= oldest.len();
        }
        parts.retain(|v| v["type"] != "text");
        parts.insert(0, json!({"type":"text","text":message}));
    }
    pub fn read(&self, args: &Value) -> Result<Value> {
        let key = args["ref"].as_str().unwrap_or("");
        let (_, s, complete) = self
            .entries
            .iter()
            .find(|(k, _, _)| k == key)
            .ok_or_else(|| {
                bad(format!(
                    "Output ref '{key}' is unavailable or was evicted. Rerun the focused query."
                ))
            })?;
        let requested = args["offset"].as_u64().unwrap_or(0).min(s.len() as u64) as usize;
        let offset = (requested..=s.len())
            .find(|&offset| s.is_char_boundary(offset))
            .unwrap_or(s.len());
        let next = end(s, offset + PAGE);
        let text = if offset == next {
            "(empty output page)"
        } else {
            &s[offset..next]
        };
        let suffix = if next < s.len() {
            format!("\n\n{}", continue_line(key, next))
        } else if *complete {
            String::new()
        } else {
            "\n\ncontinuation storage limit reached; rerun a more focused query for the remainder"
                .into()
        };
        Ok(json!({
            "content":[{"type":"text","text":format!("{text}{suffix}")}],
            "structuredContent":{"ref":key,"offset":offset,"nextOffset":next,"hasMore":next<s.len()},
            "isError":false
        }))
    }
}

fn continue_line(key: &str, offset: usize) -> String {
    format!("continue: read_text({{ ref: \"{key}\", offset: {offset} }})")
}

fn refinement(tool: &str) -> &'static str {
    match tool {
        "search_ui" => "use a more selective text, role, or capability predicate",
        "find_roots" => "use a more selective text, app, bundleId, pid, or kind filter",
        "observe_ui" | "expand_ui" => "use search_ui or expand a more specific ref",
        _ => "request a smaller or more focused result",
    }
}

pub(super) fn root_reply(mut reply: Value, args: &Value) -> Result<Value> {
    let native: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap_or("{}"))?;
    reply["content"][0]["text"] = root_text(&native, args).into();
    reply["structuredContent"] = native;
    Ok(reply)
}

fn root_text(result: &Value, args: &Value) -> String {
    use std::fmt::Write;
    let roots = result["roots"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut text = if roots.is_empty() {
        if ["text", "app", "bundleId", "pid", "kind"]
            .iter()
            .any(|key| !args[key].is_null())
        {
            "No roots matched the supplied filters.".to_owned()
        } else {
            "No roots are currently visible.".to_owned()
        }
    } else if roots.iter().all(|root| root["kind"] == "shared_screen") {
        String::new()
    } else {
        let total = result["totalMatches"]
            .as_u64()
            .unwrap_or(roots.len() as u64);
        let plural = if total == 1 { "" } else { "s" };
        let refine = if total > roots.len() as u64 {
            ". Refine the filters for additional roots"
        } else {
            ""
        };
        format!("Found {total} matching root{plural}; returned {}{refine}. Use @r refs with observe_ui({{ root: \"@rN\" }}).", roots.len())
    };
    for root in roots {
        let name = |key: &str, fallback| {
            root[key]
                .as_str()
                .filter(|value| !value.is_empty())
                .unwrap_or(fallback)
        };
        let title = name("title", "(untitled)");
        let id = name("ref", "?");
        let kind = name("kind", "window");
        if kind == "shared_screen" {
            if !text.is_empty() {
                text.push('\n');
            }
            let _ = write!(
                text,
                "{id} shared_screen: {title}. Use observe_ui with this exact root. This is a monitor, not an application window."
            );
            continue;
        }
        let app = name("app", "Unknown App");
        let pid = root["pid"]
            .as_u64()
            .map(|pid| format!(" pid {pid}"))
            .unwrap_or_default();
        let bounds = &root["bounds"];
        let axis = |key| bounds[key].as_f64().map_or(0.0, |n| (n + 0.5).floor());
        let mut flags = Vec::new();
        for (flag, enabled) in [
            ("focused", root["focused"] == true),
            ("main", root["main"] == true),
            ("modal", root["modal"] == true),
        ] {
            if enabled {
                flags.push(flag.to_owned());
            }
        }
        if let Some(sheets) = root["sheetCount"].as_u64().filter(|count| *count > 0) {
            flags.push(format!("sheets={sheets}"));
        }
        for flag in ["onscreen", "minimized"] {
            if root[flag] == true {
                flags.push(flag.to_owned());
            }
        }
        let flags = if flags.is_empty() {
            String::new()
        } else {
            format!(", {}", flags.join(", "))
        };
        let identity = if let Some(window) = root["windowId"].as_u64().filter(|window| *window != 0)
        {
            format!("windowId {window}")
        } else if let Some(reference) = root["nativeRootRef"].as_str() {
            format!("nativeRootRef {reference}")
        } else {
            "unstable root id".into()
        };
        let pairing = root["pairing"]["confidence"]
            .as_str()
            .zip(root["pairing"]["score"].as_f64())
            .map(|(label, score)| format!(", pairing {label}/{}", (score + 0.5).floor()))
            .unwrap_or_default();
        let z = root["zOrder"].as_u64().unwrap_or(0);
        let frame = if bounds.is_object() {
            format!(
                ", frame {},{} {}x{}",
                axis("x"),
                axis("y"),
                axis("width"),
                axis("height")
            )
        } else {
            String::new()
        };
        let _ = write!(
            text,
            "\n- {id} {kind} {app}{pid} — {title} (z {z}, {identity}{frame}{pairing}{flags})"
        );
    }
    if let Some(detail) = result["detail"].as_str() {
        let _ = write!(text, "\n{detail}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_results_include_public_ref_and_native_frame() {
        let data = json!({"totalMatches":1,"roots":[{
            "ref":"@r5","kind":"window","app":"Files","pid":3,"title":"Documents",
            "windowId":123,"zOrder":2,"focused":true,"onscreen":true,
            "bounds":{"x":12,"y":14,"width":500,"height":600}
        }]});
        assert_eq!(
            root_text(&data, &json!({})),
            "Found 1 matching root; returned 1. Use @r refs with observe_ui({ root: \"@rN\" }).\n- @r5 window Files pid 3 — Documents (z 2, windowId 123, frame 12,14 500x600, focused, onscreen)"
        );
        assert_eq!(
            root_text(&json!({"roots":[]}), &json!({"app":"Files"})),
            "No roots matched the supplied filters."
        );
    }

    #[test]
    fn shared_screen_roots_use_the_released_monitor_annotation() -> Result<()> {
        const MONITOR: &str = "@rshare-91 shared_screen: Shared screen. Use observe_ui with this exact root. This is a monitor, not an application window.";
        let row = json!({"ref":"@rshare-91","kind":"shared_screen","title":"Shared screen"});
        let monitor = json!({"totalMatches":1,"roots":[row]});
        let wire = json!({"content":[{"type":"text","text":monitor.to_string()}],"isError":false});
        let reply = root_reply(wire, &json!({"kind":"shared_screen"}))?;
        assert_eq!(reply["content"][0]["text"].as_str(), Some(MONITOR));
        assert_eq!(reply["structuredContent"], monitor);

        let mixed = json!({"totalMatches":2,"roots":[row,{
            "ref":"@r5","kind":"window","app":"Files","pid":3,"title":"Documents"
        }]});
        let text = root_text(&mixed, &json!({}));
        let mut lines = text.lines().skip(1);
        assert_eq!(lines.next(), Some(MONITOR));
        assert!(lines
            .next()
            .is_some_and(|line| line.starts_with("- @r5 window Files")));
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_continuation_reaches_the_end_of_large_results() {
        let mut result = json!({"content":[{"type":"text","text":"a".repeat(FIELD_MAX) + "末尾"}]});
        let mut pages = Pages::default();
        pages.bound("search_ui", &mut result);
        let page = pages
            .read(&json!({"ref":"@o1","offset":FIELD_MAX}))
            .unwrap();
        assert_eq!(page["content"][0]["text"], "末尾");
        assert_eq!(page["structuredContent"]["hasMore"], false);
    }

    #[test]
    fn multibyte_text_pages_do_not_split_a_scalar_or_expose_another_turn() {
        let text = "界".repeat(30000);
        let mut result = json!({"content":[{"type":"text","text":text}]});
        let mut pages = Pages::default();
        pages.bound("search_ui", &mut result);
        assert!(result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("@o1"));
        let preview = result["content"][0]["text"].as_str().unwrap();
        assert!(preview.ends_with("output truncated: returned 16383 of 90000 utf-8 bytes\nrefine: use a more selective text, role, or capability predicate\ncontinue: read_text({ ref: \"@o1\", offset: 16383 })"));
        let page = pages.read(&json!({"ref":"@o1"})).unwrap();
        let value = &page["structuredContent"];
        let next = value["nextOffset"].as_u64().unwrap() as usize;
        assert!(value["hasMore"] == true);
        assert!(text.is_char_boundary(next));
        assert_eq!(
            page["content"][0]["text"],
            format!(
                "{}\n\ncontinue: read_text({{ ref: \"@o1\", offset: {next} }})",
                &text[..next]
            )
        );
        assert!(pages.read(&json!({"ref":"@o1","offset":next})).is_ok());
        assert!(Pages::default().read(&json!({"ref":"@o1"})).is_err());
    }
}
