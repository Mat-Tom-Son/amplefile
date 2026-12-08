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
    pub fn bound(&mut self, result: &mut Value) {
        let Some(parts) = result["content"].as_array_mut() else {
            return;
        };
        let text = parts
            .iter()
            .filter(|v| v["type"] == "text")
            .filter_map(|v| v["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if text.len() <= 48 * 1024 && text.lines().count() <= 2000 {
            return;
        }
        self.counter += 1;
        let key = format!("@o{}", self.counter);
        let retained = end(&text, FIELD_MAX);
        let prefix = &text[..end(&text, PAGE)];
        let preview = prefix.split('\n').take(1996).collect::<Vec<_>>().join("\n");
        let message = format!("{preview}{}", continuation(&key, preview.len()));
        self.entries
            .push_back((key, text[..retained].to_string(), retained == text.len()));
        self.bytes += retained;
        while self.bytes > TOTAL_MAX {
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
        let offset = args["offset"].as_u64().unwrap_or(0).min(s.len() as u64) as usize;
        if !s.is_char_boundary(offset) {
            return Err(bad("Choose a UTF-8 byte offset from the previous page."));
        }
        let next = end(s, offset + PAGE);
        let text = if offset == next {
            "(empty output page)"
        } else {
            &s[offset..next]
        };
        let suffix = if next < s.len() {
            continuation(key, next)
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

fn continuation(key: &str, offset: usize) -> String {
    format!("\n\ncontinue: read_text({{ ref: \"{key}\", offset: {offset} }})")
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
        let app = name("app", "Unknown App");
        let pid = root["pid"]
            .as_u64()
            .map(|pid| format!(" pid {pid}"))
            .unwrap_or_default();
        let bounds = &root["bounds"];
        let geometry = if bounds.is_object() {
            format!(
                " (frame {},{} {}x{})",
                bounds["x"], bounds["y"], bounds["width"], bounds["height"]
            )
        } else {
            String::new()
        };
        let _ = write!(text, "\n- {id} {kind} {app}{pid} — {title}{geometry}");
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
            "bounds":{"x":12,"y":14,"width":500,"height":600}
        }]});
        assert_eq!(
            root_text(&data, &json!({})),
            "Found 1 matching root; returned 1. Use @r refs with observe_ui({ root: \"@rN\" }).\n- @r5 window Files pid 3 — Documents (frame 12,14 500x600)"
        );
        assert_eq!(
            root_text(&json!({"roots":[]}), &json!({"app":"Files"})),
            "No roots matched the supplied filters."
        );
    }

    #[test]
    fn multibyte_text_pages_do_not_split_a_scalar_or_expose_another_turn() {
        let text = "界".repeat(30000);
        let mut result = json!({"content":[{"type":"text","text":text}]});
        let mut pages = Pages::default();
        pages.bound(&mut result);
        assert!(result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("@o1"));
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
