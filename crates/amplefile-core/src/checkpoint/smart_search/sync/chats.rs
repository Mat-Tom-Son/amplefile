//! Bounded indexing of portable Chat logs with identity checks before publication.

use super::super::*;
use super::{Sync, content::put_content};
use crate::error::SearchRefreshProblem;
use std::io::BufRead;

const CHAT_BYTES: u64 = 16 * 1024 * 1024;
const CHAT_MESSAGES: usize = 5_000;
const CHAT_LINE: usize = 512 * 1024;

impl Sync<'_, '_> {
    pub(super) fn chats(&mut self) -> crate::CoreResult<()> {
        let meta = self.policy.scope.path.join(".amplefile");
        let root = optional(child_dir(&self.policy.scope.root, ".amplefile"))?;
        if root.is_some() {
            (self.monitor)(&meta);
        }
        if let Some(root) = root
            && let Some(logs) = optional(child_dir(&root, "conversations"))?
        {
            (self.monitor)(&meta.join("conversations"));
            for entry in fs::Dir::read_from(&logs)? {
                self.check_running()?;
                let entry = entry?;
                let Some((name, id)) = entry
                    .file_name()
                    .to_str()
                    .ok()
                    .and_then(|n| Some((n, n.strip_suffix(".jsonl")?)))
                else {
                    continue;
                };
                if !crate::valid_chat_id(id) {
                    continue;
                }
                self.db
                    .execute("INSERT INTO seen_chats VALUES (?)", [id])
                    .map_err(sql)?;
                let Ok(file) = file_at(&logs, name) else {
                    self.chats_complete = false;
                    continue;
                };
                let info = file.metadata()?;
                let version = identity(&info);
                if let Some(partial) = self.db.query_row(
                    "SELECT truncated FROM conversations WHERE conversation_id=? AND identity=?",
                    params![id,version], |row| row.get::<_, bool>(0),
                ).optional().map_err(sql)? {
                    self.chats_complete &= !partial;
                    continue;
                }
                let mut summary = crate::chats::SummaryBuilder::new(id);
                let mut reader = BufReader::new((&file).take(CHAT_BYTES));
                self.db
                    .execute("DELETE FROM chat_messages WHERE conversation_id=?", [id])
                    .map_err(sql)?;
                let mut line = Vec::new();
                let mut partial = info.len() > CHAT_BYTES;
                let mut messages = 0;
                loop {
                    self.check_running()?;
                    let Some((oversized, terminated)) = read_chat_line(&mut reader, &mut line)?
                    else {
                        break;
                    };
                    if oversized || (!terminated && info.len() > CHAT_BYTES) {
                        partial = true;
                        continue;
                    }
                    if let Some(m) = crate::chats::parse_line(&line) {
                        if messages == CHAT_MESSAGES {
                            partial = true;
                            break;
                        }
                        messages += 1;
                        if m.kind.is_none()
                            && matches!(m.role.as_str(), "user" | "assistant")
                            && !m.content.trim().is_empty()
                        {
                            let sha = format!(
                                "{:x}",
                                Sha256::digest(format!("chat\0{}", m.content).as_bytes())
                            );
                            put_content(self.db, &sha, "chat", &m.content, &self.now)?;
                            self.db
                                .execute(
                                    "INSERT OR REPLACE INTO chat_messages VALUES(?,?,?,?,?)",
                                    params![id, m.id, m.role, m.created_at, sha],
                                )
                                .map_err(sql)?;
                        }
                        summary.observe(m)
                    }
                }
                if identity(&file.metadata()?) != version {
                    return Err(SearchRefreshProblem::ChatChanged.into());
                }
                if let Some(s) = summary.finish() {
                    self.db.execute("INSERT INTO conversations(conversation_id,identity,truncated,title) VALUES(?,?,?,?) ON CONFLICT(conversation_id) DO UPDATE SET identity=excluded.identity,truncated=excluded.truncated,title=excluded.title",params![id,version,partial,s.title]).map_err(sql)?;
                }
                self.chats_complete &= !partial;
                self.next_slice()?;
            }
        }
        self.db.execute_batch("DELETE FROM conversations WHERE conversation_id NOT IN (SELECT id FROM seen_chats); DELETE FROM chat_messages WHERE conversation_id NOT IN (SELECT conversation_id FROM conversations)").map_err(sql).map_err(Into::into)
    }
}

fn read_chat_line(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
) -> crate::CoreResult<Option<(bool, bool)>> {
    line.clear();
    let mut oversized = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok((!line.is_empty() || oversized).then_some((oversized, false)));
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let consumed = newline.map_or(available.len(), |position| position + 1);
        if line.len() + consumed <= CHAT_LINE {
            line.extend_from_slice(&available[..consumed]);
        } else {
            oversized = true;
        }
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(Some((oversized, true)));
        }
    }
}
