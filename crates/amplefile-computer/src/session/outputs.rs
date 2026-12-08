use super::{bad, output, Result};
use serde_json::{json, Value};
use std::collections::VecDeque;

const PAGE: usize = 16 * 1024;
const FIELD_MAX: usize = 16 * 1024 * 1024;
const TOTAL_MAX: usize = 64 * 1024 * 1024;
#[derive(Default)]
pub(super) struct Pages {
    entries: VecDeque<(String, String)>,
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
        let total = text.len();
        let retained = end(&text, FIELD_MAX);
        let prefix = &text[..end(&text, PAGE)];
        let preview = prefix.split('\n').take(1996).collect::<Vec<_>>().join("\n");
        let message=format!("{preview}\n\nReturned {} of {total} UTF-8 bytes. Read more with read_text, ref {key}, offset {}. Stored {retained} bytes.",preview.len(),preview.len());
        self.entries.push_back((key, text[..retained].to_string()));
        self.bytes += retained;
        while self.bytes > TOTAL_MAX {
            let Some((_, oldest)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= oldest.len();
        }
        parts.retain(|v| v["type"] != "text");
        parts.insert(0, json!({"type":"text","text":message}));
    }
    pub fn read(&self, args: &Value) -> Result<Value> {
        let key = args["ref"].as_str().unwrap_or("");
        let (_, s) = self
            .entries
            .iter()
            .find(|(k, _)| k == key)
            .ok_or_else(|| bad("This output belongs to another session or has expired."))?;
        let offset = args["offset"].as_u64().unwrap_or(0).min(s.len() as u64) as usize;
        if !s.is_char_boundary(offset) {
            return Err(bad("Choose a UTF-8 byte offset from the previous page."));
        }
        let next = end(s, offset + PAGE);
        Ok(output(
            json!({"ref":key,"text":&s[offset..next],"offset":offset,"nextOffset":next,"hasMore":next<s.len()}),
            None,
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multibyte_text_pages_do_not_split_a_scalar_or_expose_another_turn() {
        let text = "界".repeat(30000);
        let mut result = output(json!(text), None);
        let mut pages = Pages::default();
        pages.bound(&mut result);
        assert!(result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("@o1"));
        let page = pages.read(&json!({"ref":"@o1"})).unwrap();
        let value: Value =
            serde_json::from_str(page["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(value["hasMore"] == true);
        assert!(pages
            .read(&json!({"ref":"@o1","offset":value["nextOffset"]}))
            .is_ok());
        assert!(Pages::default().read(&json!({"ref":"@o1"})).is_err());
    }
}
