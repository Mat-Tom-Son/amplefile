//! Resume a bounded search of persisted Chat transcripts.
use super::*;
use std::os::unix::fs::FileExt;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMatch {
    pub conversation_id: String,
    pub title: String,
    pub role: String,
    pub created_at: String,
    pub preview: String,
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct ChatCursor {
    after: Option<String>,
    current: Option<ChatPosition>,
    pub(super) done: bool,
}
#[derive(Serialize, Deserialize)]
struct ChatPosition {
    id: String,
    revision: String,
    offset: u64,
    record_start: u64,
    summary: Option<crate::chats::SummaryBuilder>,
    title: Option<String>,
}
fn next_chat(logs: &OwnedFd, after: Option<&str>) -> crate::CoreResult<Option<String>> {
    let mut next = None;
    for e in fs::Dir::read_from(logs)? {
        let e = e?;
        let Some(id) = e
            .file_name()
            .to_str()
            .ok()
            .and_then(|s| s.strip_suffix(".jsonl"))
            .filter(|id| crate::valid_chat_id(id))
        else {
            continue;
        };
        if after.is_none_or(|s| id > s) && next.as_deref().is_none_or(|s| id < s) {
            next = Some(id.to_owned())
        }
    }
    Ok(next)
}

pub(super) fn search_chats(
    scope: &Scope,
    needle: &str,
    options: &SearchOptions,
    cursor: &mut ChatCursor,
    page: &mut SearchPage,
) -> crate::CoreResult<()> {
    let logs = optional(
        child_dir(&scope.root, ".amplefile")
            .and_then(|meta| child_dir(&meta, "conversations"))
            .map_err(std::io::Error::from),
    )?;
    let Some(logs) = logs else {
        cursor.done = true;
        return Ok(());
    };
    let mut count = 0;
    while count < options.max_scanned_files
        && page.chats.len() + page.files.len() + page.names.len() < options.max_matches
        && page.coverage.scanned_bytes < options.max_scanned_bytes
    {
        count += 1;
        let next = match &cursor.current {
            Some(c) => Some(c.id.clone()),
            None => next_chat(&logs, cursor.after.as_deref())?,
        };
        let Some(id) = next else {
            cursor.done = true;
            break;
        };
        if !crate::valid_chat_id(&id) {
            return Err(invalid("Invalid Chat search cursor.").into());
        }
        let Ok(file) = file_at(&logs, &format!("{id}.jsonl")) else {
            cursor.after = Some(id);
            cursor.current = None;
            page.coverage.unreadable += 1;
            continue;
        };
        let info = file.metadata()?;
        let pos = cursor.current.get_or_insert_with(|| ChatPosition {
            id: id.clone(),
            revision: version(&info),
            offset: 0,
            record_start: 0,
            summary: Some(crate::chats::SummaryBuilder::new(&id)),
            title: None,
        });
        if pos.revision != version(&info)
            || pos.offset > info.len()
            || pos.record_start > pos.offset
        {
            cursor.after = Some(id);
            cursor.current = None;
            page.coverage.changed += 1;
            continue;
        }
        let initial_count = page.chats.len();
        let mut buf = [0u8; 64 * 1024];
        while pos.offset < info.len()
            && page.coverage.scanned_bytes < options.max_scanned_bytes
            && page.chats.len() + page.files.len() + page.names.len() < options.max_matches
        {
            let left = options.max_scanned_bytes - page.coverage.scanned_bytes;
            let n = file.read_at(&mut buf[..left.min(64 * 1024)], pos.offset)?;
            if n == 0 {
                page.coverage.changed += 1;
                break;
            }
            page.coverage.scanned_bytes += n;
            let base = pos.offset;
            for line in buf[..n].split_inclusive(|&b| b == b'\n') {
                pos.offset += line.len() as u64;
                if !line.ends_with(b"\n") && pos.offset < info.len() {
                    break;
                }
                let length = (pos.offset - pos.record_start) as usize;
                let msg = if length > 16 * 1024 * 1024 {
                    None
                } else if pos.record_start >= base {
                    crate::chats::parse_line(
                        &buf[(pos.record_start - base) as usize..(pos.offset - base) as usize],
                    )
                } else {
                    // The cursor carries only offsets. Materialize one bounded
                    // record once its boundary is known across scan pages.
                    let mut record = vec![0; length];
                    file.read_exact_at(&mut record, pos.record_start)?;
                    crate::chats::parse_line(&record)
                };
                pos.record_start = pos.offset;
                if let Some(msg) = msg {
                    if let Some(summary) = pos.summary.as_mut() {
                        summary.observe(msg);
                    } else if msg.kind.is_none() {
                        let text = msg.content.split_whitespace().collect::<Vec<_>>().join(" ");
                        let lower = text.to_lowercase();
                        if let Some(index) = lower.find(needle) {
                            let preview = match_preview(
                                &text,
                                lower[..index].chars().count(),
                                needle.chars().count(),
                            );
                            page.chats.push(ChatMatch {
                                conversation_id: id.clone(),
                                title: pos.title.clone().unwrap_or_else(|| "New Chat".into()),
                                role: msg.role,
                                created_at: msg.created_at,
                                preview,
                            });
                        }
                    }
                }
                if page.chats.len() + page.files.len() + page.names.len() >= options.max_matches {
                    break;
                }
            }
        }
        if version(&file.metadata()?) != pos.revision {
            page.chats.truncate(initial_count);
            page.coverage.changed += 1;
            cursor.current = None;
            cursor.after = Some(id);
            continue;
        }
        if pos.offset >= info.len() {
            if let Some(summary) = pos.summary.take().and_then(|s| s.finish()) {
                pos.title = Some(summary.title);
                pos.offset = 0;
                pos.record_start = 0;
            } else {
                cursor.after = Some(id);
                cursor.current = None;
            }
        }
    }
    Ok(())
}
