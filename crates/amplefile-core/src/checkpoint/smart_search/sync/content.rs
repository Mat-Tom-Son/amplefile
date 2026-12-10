//! Content chunking, deduplication and incremental storage for lexical and semantic Search.

use super::super::*;

pub(super) const MAX_CHUNKS: usize = 2000;
pub(super) struct Chunk {
    body: String,
    pub(super) location: Value,
}
pub(super) fn chunks(text: &str, kind: &str) -> (Vec<Chunk>, bool) {
    let mut result = Vec::new();
    let mut chunk = String::new();
    let mut start = 1;
    let mut count = 0;
    let mut last = 1;
    let mut headings = Vec::new();
    let mut fence = None;
    let flush = |out: &mut Vec<Chunk>, body: &mut String, start, end, headings: &[String]| {
        if !body.is_empty() && out.len() < MAX_CHUNKS {
            let mut location = if kind == "chat" {
                json!({"part":out.len()+1})
            } else {
                json!({"lines":{"start":start,"end":end}})
            };
            if headings.iter().any(|heading| !heading.is_empty()) {
                location["headings"] = json!(
                    headings
                        .iter()
                        .filter(|heading| !heading.is_empty())
                        .collect::<Vec<_>>()
                );
            }
            out.push(Chunk {
                body: std::mem::take(body),
                location,
            });
        }
    };
    for (i, line) in text.lines().enumerate() {
        let num = i + 1;
        if kind == "markdown"
            && let Some((level, title)) = markdown_heading(line, &mut fence)
        {
            flush(&mut result, &mut chunk, start, last, &headings);
            count = 0;
            headings.resize(level - 1, String::new());
            headings.push(title.chars().take(512).collect());
        } else if line.trim().is_empty() && count >= 300 {
            flush(&mut result, &mut chunk, start, last, &headings);
            count = 0
        }
        for word in line.split_whitespace() {
            for (offset, c) in word.chars().enumerate() {
                if result.len() >= MAX_CHUNKS {
                    return (result, true);
                }
                if chunk.len() + c.len_utf8() + 1 > 8000 || (offset == 0 && count >= 400) {
                    flush(&mut result, &mut chunk, start, last, &headings);
                    count = 0
                }
                if chunk.is_empty() {
                    start = num
                }
                if offset == 0 {
                    count += 1;
                    if !chunk.is_empty() {
                        chunk.push(if last == num { ' ' } else { '\n' })
                    }
                }
                chunk.push(c);
                last = num;
            }
        }
    }
    flush(&mut result, &mut chunk, start, last, &headings);
    (result, false)
}

fn markdown_heading<'a>(line: &'a str, fence: &mut Option<u8>) -> Option<(usize, &'a str)> {
    let body = line.trim_start_matches(' ');
    if line.len() - body.len() > 3 {
        return None;
    }
    if let Some(mark) = body
        .as_bytes()
        .first()
        .copied()
        .filter(|b| matches!(b, b'`' | b'~'))
        && body
            .as_bytes()
            .iter()
            .take(3)
            .filter(|&&b| b == mark)
            .count()
            == 3
    {
        if *fence == Some(mark) {
            *fence = None;
        } else if fence.is_none() {
            *fence = Some(mark);
        }
        return None;
    }
    let level = body.bytes().take_while(|&b| b == b'#').count();
    let title = &body[level..];
    if fence.is_none() && (1..=6).contains(&level) && title.starts_with(char::is_whitespace) {
        Some((level, title.trim().trim_end_matches('#').trim_end()))
    } else {
        None
    }
}

pub(super) fn put_content(
    db: &Connection,
    sha: &str,
    kind: &str,
    text: &str,
    now: &str,
) -> crate::CoreResult<()> {
    let (pieces, truncated) = chunks(text, kind);
    put_pieces(db, sha, kind, &pieces, truncated, now)
}
fn put_pieces(
    db: &Connection,
    sha: &str,
    kind: &str,
    pieces: &[Chunk],
    truncated: bool,
    now: &str,
) -> crate::CoreResult<()> {
    if db
        .query_row("SELECT 1 FROM contents WHERE sha256=?", [sha], |_| Ok(()))
        .optional()
        .map_err(sql)?
        .is_some()
    {
        return Ok(());
    }
    clear_chunks(db, sha)?;
    insert_chunks(db, sha, 0, pieces)?;
    finish_content(db, sha, kind, pieces.len(), truncated, now)
}

pub(super) fn clear_chunks(db: &Connection, sha: &str) -> crate::CoreResult<()> {
    // On a legacy interrupted write these chunks have no completed contents record.
    for table in [
        "chunk_text WHERE rowid",
        "vectors WHERE chunk_id",
        "embedding_tries WHERE chunk_id",
    ] {
        db.execute(
            &format!("DELETE FROM {table} IN (SELECT id FROM chunks WHERE sha256=?)"),
            [sha],
        )
        .map_err(sql)?;
    }
    db.execute("DELETE FROM chunks WHERE sha256=?", [sha])
        .map_err(sql)?;
    Ok(())
}

pub(super) fn insert_chunks(
    db: &Connection,
    sha: &str,
    offset: usize,
    pieces: &[Chunk],
) -> crate::CoreResult<()> {
    for (i, piece) in pieces.iter().enumerate() {
        let mut zip = DeflateEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(piece.body.as_bytes())?;
        db.execute(
            "INSERT INTO chunks(sha256,ordinal,location,body) VALUES(?,?,?,?)",
            params![
                sha,
                (offset + i) as i64,
                piece.location.to_string(),
                zip.finish()?
            ],
        )
        .map_err(sql)?;
        db.execute(
            "INSERT INTO chunk_text(rowid,text) VALUES(?,?)",
            params![db.last_insert_rowid(), piece.body],
        )
        .map_err(sql)?;
    }
    Ok(())
}

pub(super) fn finish_content(
    db: &Connection,
    sha: &str,
    kind: &str,
    count: usize,
    truncated: bool,
    now: &str,
) -> crate::CoreResult<()> {
    db.execute(
        "INSERT INTO contents VALUES(?,?,?,?,?)",
        params![sha, kind, count as i64, truncated, now],
    )
    .map_err(sql)?;
    Ok(())
}
