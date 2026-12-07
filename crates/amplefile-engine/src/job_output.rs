//! Machine-local combined stdout and stderr in the release's two-segment format.
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
const SEGMENT: u64 = 512 * 1024 * 1024;
const BYTES: usize = 50 * 1024;
const LINES: usize = 2000;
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
        json!({"bytes":self.bytes,"lines":self.nl+u64::from(!self.last_newline),"droppedBytes":self.dropped.0,"droppedLines":self.dropped.1})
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
    let mut line_no = first;
    let mut ring = VecDeque::<(u64, Vec<u8>)>::new();
    let mut line = VecDeque::new();
    let mut bytes = 0usize;
    let mut truncated = false;
    let max_lines = limit.unwrap_or(LINES as u64).clamp(1, LINES as u64) as usize;
    let mut take_line = |n: u64, chunk: &mut VecDeque<u8>| {
        if offset.is_none_or(|o| n >= o.max(1)) && (offset.is_none() || ring.len() < max_lines) {
            let mut v = chunk.drain(..).collect::<Vec<_>>();
            if offset.is_some() {
                v.truncate(BYTES.saturating_sub(bytes));
            }
            bytes += v.len() + 1;
            ring.push_back((n, v));
            if offset.is_none() {
                while ring.len() > max_lines || (bytes > BYTES && ring.len() > 1) {
                    let (_, v) = ring.pop_front().unwrap();
                    bytes -= v.len() + 1;
                }
            }
        }
        chunk.clear();
    };
    for name in ["output.1.log", "output.log"] {
        let mut r = match File::open(dir.join(name)) {
            Ok(f) => BufReader::new(f),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        loop {
            let buf = r.fill_buf()?;
            if buf.is_empty() {
                break;
            }
            let n = buf.len();
            for &b in buf {
                if b == b'\n' {
                    take_line(line_no, &mut line);
                    line_no += 1;
                } else {
                    if line.len() >= BYTES {
                        line.pop_front();
                        truncated = true;
                    }
                    line.push_back(b);
                }
            }
            r.consume(n);
        }
    }
    if !line.is_empty() {
        take_line(line_no, &mut line);
        line_no += 1;
    }
    let start = ring.front().map_or(0, |v| v.0);
    let end = ring.back().map_or(0, |v| v.0);
    let content = ring
        .into_iter()
        .map(|(_, v)| clean(&v))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(
        json!({"content":content,"fromLine":start,"toLine":end,"totalLines":line_no-1,"totalBytes":counters["bytes"],"droppedLines":first-1,"droppedBytes":counters["droppedBytes"],"truncated":truncated||start>first||end+1<line_no,"nextOffset":if end==0{line_no}else{end+1}}),
    )
}
