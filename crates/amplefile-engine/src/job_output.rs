//! Machine-local combined stdout and stderr in the release's two-segment format.
use crate::requests::{Field, JobOutput};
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
    pub fn new(dir: &Path) -> crate::EngineResult<Self> {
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
    pub fn write(&mut self, mut buf: &[u8]) -> crate::EngineResult<()> {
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
    pub fn counters(&self) -> JobOutput {
        JobOutput::new(
            self.bytes,
            self.nl + u64::from(!self.last_newline),
            self.dropped.0,
            self.dropped.1,
        )
    }
}
fn clean(bytes: &[u8]) -> crate::EngineResult<String> {
    static ESCAPES: std::sync::LazyLock<Result<regex::Regex, regex::Error>> =
        std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]",
            )
        });
    let input = String::from_utf8_lossy(bytes);
    let text = ESCAPES
        .as_ref()
        .map_err(io::Error::other)?
        .replace_all(&input, "");
    Ok(text.rsplit('\r').find(|part| !part.is_empty()).unwrap_or("")
        .chars()
        .filter(|ch| !matches!(ch, '\x00'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\x7f' | '\u{fff9}'..='\u{fffb}'))
        .collect())
}

pub(super) fn segments(dir: &Path) -> crate::EngineResult<Vec<File>> {
    let mut parts = Vec::new();
    for name in ["output.1.log", "output.log"] {
        match File::open(dir.join(name)) {
            Ok(file) => parts.push(file),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(parts)
}

#[derive(Default)]
pub(super) struct Scan {
    bytes: u64,
    line: u64,
    pending: Vec<u8>,
    oversize: bool,
}

impl Scan {
    pub(super) fn find(
        &mut self,
        parts: Vec<File>,
        output: &JobOutput,
        offset: Option<u64>,
        pattern: &super::job_pattern::Pattern,
        cancelled: impl Fn() -> bool,
    ) -> crate::EngineResult<Option<(u64, String)>> {
        let dropped = output.dropped_bytes.as_ref().copied().unwrap_or(0);
        let total = output.bytes.as_ref().copied().unwrap_or(0);
        if self.line == 0 || self.bytes < dropped {
            self.bytes = dropped;
            self.line = output.dropped_lines.as_ref().copied().unwrap_or(0) + 1;
            self.pending.clear();
            self.oversize = false;
        }
        let mut skip = self.bytes - dropped;
        for mut file in parts {
            let len = file.metadata()?.len();
            if skip >= len {
                skip -= len;
                continue;
            }
            file.seek(SeekFrom::Start(skip))?;
            skip = 0;
            let mut reader = BufReader::new(file.take(total.saturating_sub(self.bytes)));
            loop {
                if cancelled() {
                    return Ok(None);
                }
                let chunk = reader.fill_buf()?;
                if chunk.is_empty() {
                    break;
                }
                let newline = chunk.iter().position(|byte| *byte == b'\n');
                let len = newline.unwrap_or(chunk.len());
                if self.line >= offset.unwrap_or(1) && !self.oversize {
                    if self.pending.len() + len <= 4 * BYTES {
                        self.pending.extend_from_slice(&chunk[..len]);
                    } else {
                        self.pending.clear();
                        self.oversize = true;
                    }
                }
                let consumed = len + usize::from(newline.is_some());
                reader.consume(consumed);
                self.bytes += consumed as u64;
                if newline.is_some() {
                    if self.line >= offset.unwrap_or(1) && !self.oversize {
                        let line = clean(&self.pending)?;
                        if pattern.is_match(&line) {
                            return Ok(Some((self.line, line)));
                        }
                    }
                    self.line += 1;
                    self.pending.clear();
                    self.oversize = false;
                }
            }
        }
        if !self.pending.is_empty() && !self.oversize {
            let line = clean(&self.pending)?;
            if pattern.is_match(&line) {
                return Ok(Some((self.line, line)));
            }
        }
        Ok(None)
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutputPage<'a> {
    pub(super) content: String,
    from_line: u64,
    to_line: u64,
    total_lines: u64,
    total_bytes: &'a Field<u64>,
    dropped_lines: u64,
    dropped_bytes: &'a Field<u64>,
    truncated: bool,
    next_offset: u64,
}

pub(super) fn read<'a>(
    dir: &Path,
    counters: &'a JobOutput,
    offset: Option<u64>,
    limit: Option<u64>,
) -> crate::EngineResult<OutputPage<'a>> {
    let first = counters.dropped_lines.as_ref().copied().unwrap_or(0) + 1;
    let total = counters.lines.as_ref().copied().unwrap_or(0);
    let max_lines = limit.unwrap_or(LINES as u64).clamp(1, LINES as u64) as usize;
    let parts = segments(dir)?;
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
                        out.push(clean(&bytes)?);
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
            out.push(clean(&bytes)?);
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
            .collect::<crate::EngineResult<Vec<_>>>()?;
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
    Ok(OutputPage {
        content: lines.join("\n"),
        from_line: start,
        to_line: end,
        total_lines: total,
        total_bytes: &counters.bytes,
        dropped_lines: first - 1,
        dropped_bytes: &counters.dropped_bytes,
        truncated: cut || start > first || end < total,
        next_offset: if end == 0 { total + 1 } else { end + 1 },
    })
}

#[cfg(test)]
mod wait_tests {
    use super::*;

    #[test]
    fn scans_retained_output_before_the_model_tail_and_resumes_a_partial_line() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let mut writer = Writer::new(fixture.path())?;
        writer.write(b"old\r\x1b]0;job title\x07\x1b[32mready\x1b[0m\n")?;
        for n in 1..=3000 {
            writer.write(format!("{n}\n").as_bytes())?;
        }
        writer.write(b"bui")?;
        let output = writer.counters();
        let tail = read(fixture.path(), &output, None, None)?;
        assert_eq!(serde_json::to_value(tail)?["fromLine"], 1003);
        let mut scan = Scan::default();
        let pattern = crate::job_pattern::output_pattern(Some("^ready$"))?.unwrap();
        assert_eq!(
            scan.find(segments(fixture.path())?, &output, None, &pattern, || false)?,
            Some((1, "ready".into()))
        );

        let pattern = crate::job_pattern::output_pattern(Some("^built$"))?.unwrap();
        let mut scan = Scan::default();
        assert_eq!(
            scan.find(
                segments(fixture.path())?,
                &output,
                Some(3002),
                &pattern,
                || false
            )?,
            None
        );
        writer.write(b"lt")?;
        assert_eq!(
            scan.find(
                segments(fixture.path())?,
                &writer.counters(),
                Some(3002),
                &pattern,
                || false
            )?,
            Some((3002, "built".into()))
        );
        Ok(())
    }
}
