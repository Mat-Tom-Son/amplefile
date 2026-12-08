//! Machine-local combined stdout and stderr in the release's two-segment format.
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
const SEGMENT: u64 = crate::limits::OUTPUT_SEGMENT_BYTES;
const BYTES: usize = crate::limits::JOB_READ_BYTES;
const LINES: usize = crate::limits::JOB_READ_LINES;
pub(super) struct Writer {
    path: PathBuf,
    file: File,
    kept: u64,
    kept_lines: u64,
    previous: (u64, u64),
    bytes: u64,
    nl: u64,
    last_newline: bool,
    dropped: (u64, u64),
}
impl Writer {
    pub fn new(dir: &Path) -> io::Result<Self> {
        let path = dir.join("output.log");
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Self {
            path,
            file,
            kept: 0,
            kept_lines: 0,
            previous: (0, 0),
            bytes: 0,
            nl: 0,
            last_newline: true,
            dropped: (0, 0),
        })
    }
    pub fn write(&mut self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            if self.kept == SEGMENT {
                self.dropped.0 += self.previous.0;
                self.dropped.1 += self.previous.1;
                fs::rename(&self.path, self.path.with_file_name("output.1.log"))?;
                self.file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&self.path)?;
                self.previous = (self.kept, self.kept_lines);
                self.kept = 0;
                self.kept_lines = 0;
            }
            let take = buf.len().min((SEGMENT - self.kept) as usize);
            let chunk = &buf[..take];
            self.file.write_all(chunk)?;
            let lines = chunk.iter().filter(|&&b| b == b'\n').count() as u64;
            self.kept += take as u64;
            self.kept_lines += lines;
            self.bytes += take as u64;
            self.nl += lines;
            self.last_newline = chunk.last() == Some(&b'\n');
            buf = &buf[take..];
        }
        Ok(())
    }
    pub fn counters(&self) -> Value {
        json!({
            "bytes": self.bytes,
            "lines": self.nl+u64::from(!self.last_newline),
            "droppedBytes": self.dropped.0,
            "droppedLines": self.dropped.1
        })
    }
}
fn clean(bytes: &[u8]) -> String {
    let mut s = String::new();
    let mut state = 0;
    for c in String::from_utf8_lossy(bytes).chars() {
        if state == 0 {
            if c == '\u{1b}' {
                state = 1;
            } else if c == '\t' || !c.is_control() {
                s.push(c);
            }
        } else if state == 1 {
            state = match c {
                '[' => 2,
                ']' => 3,
                _ => 0,
            };
        } else if (state == 2 && ('@'..='~').contains(&c))
            || (state == 3 && c == '\u{7}')
            || (state == 4 && c == '\\')
        {
            state = 0;
        } else if state == 3 && c == '\u{1b}' {
            state = 4;
        }
    }
    s
}
pub(super) fn read(
    dir: &Path,
    counters: &Value,
    offset: Option<u64>,
    limit: Option<u64>,
) -> io::Result<Value> {
    let first = counters["droppedLines"].as_u64().unwrap_or(0) + 1;
    let total = counters["lines"].as_u64().unwrap_or(0);
    let max_lines = limit.unwrap_or(LINES as u64).clamp(1, LINES as u64) as usize;
    let mut parts = vec![];
    for name in ["output.1.log", "output.log"] {
        match File::open(dir.join(name)) {
            Ok(f) => parts.push(f),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    let (lines, start, end, cut) = if let Some(offset) = offset {
        let wanted = offset.max(first);
        let mut n = first;
        let mut bytes = Vec::new();
        let mut out = Vec::new();
        let mut size = 0;
        let mut cut = false;
        let mut pending = false;
        'files: for file in parts {
            let mut reader = BufReader::new(file);
            loop {
                let b = reader.fill_buf()?;
                if b.is_empty() {
                    break;
                }
                let end = b.iter().position(|v| *v == b'\n');
                let len = end.unwrap_or(b.len());
                pending = true;
                if n >= wanted {
                    let take = len.min(BYTES.saturating_sub(size + bytes.len()));
                    bytes.extend_from_slice(&b[..take]);
                    cut |= take < len;
                }
                reader.consume(len + usize::from(end.is_some()));
                if end.is_some() {
                    if n >= wanted {
                        size += bytes.len() + 1;
                        out.push(clean(&bytes));
                        bytes.clear();
                        if out.len() == max_lines || size >= BYTES {
                            break 'files;
                        }
                    }
                    n += 1;
                    pending = false;
                }
            }
        }
        if pending && n >= wanted && out.len() < max_lines && size < BYTES {
            out.push(clean(&bytes));
        }
        let start = if out.is_empty() { 0 } else { wanted };
        let end = if out.is_empty() {
            0
        } else {
            start + out.len() as u64 - 1
        };
        (out, start, end, cut)
    } else {
        // A tail poll reads at most 50 KiB and one boundary byte across both
        // segments, regardless of how much output the process produced.
        let mut chunks = Vec::new();
        let mut remain = BYTES + 1;
        let mut dropped = false;
        for mut file in parts.into_iter().rev() {
            let len = file.metadata()?.len();
            let take = len.min(remain as u64);
            dropped |= take < len;
            if take == 0 {
                continue;
            }
            file.seek(SeekFrom::Start(len - take))?;
            let mut buf = Vec::with_capacity(take as usize);
            file.take(take).read_to_end(&mut buf)?;
            remain -= buf.len();
            chunks.push(buf);
        }
        let tail = chunks.into_iter().rev().flatten().collect::<Vec<_>>();
        let cut = dropped || tail.len() > BYTES;
        let mut slice = &tail[tail.len().saturating_sub(BYTES)..];
        if cut
            && let Some(n) = slice.iter().position(|c| *c == b'\n')
            && n + 1 < slice.len()
        {
            slice = &slice[n + 1..];
        }
        let mut lines = slice
            .split_inclusive(|c| *c == b'\n')
            .rev()
            .take(max_lines)
            .map(|b| clean(b.strip_suffix(b"\n").unwrap_or(b)))
            .collect::<Vec<_>>();
        lines.reverse();
        let end = if lines.is_empty() {
            0
        } else {
            total.max(lines.len() as u64)
        };
        let start = if end == 0 {
            0
        } else {
            end + 1 - lines.len() as u64
        };
        (lines, start, end, cut)
    };
    Ok(
        json!({
            "content": lines.join("\n"),
            "fromLine": start,
            "toLine": end,
            "totalLines": total,
            "totalBytes": counters["bytes"],
            "droppedLines": first-1,
            "droppedBytes": counters["droppedBytes"],
            "truncated": cut||start>first||end<total,
            "nextOffset": if end==0{total+1}else{end+1}
        }),
    )
}
