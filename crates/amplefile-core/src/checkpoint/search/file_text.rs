//! Detect file encoding and scan text in resumable, bounded pages.
use super::*;
use std::os::unix::fs::FileExt;

#[derive(Serialize, Deserialize)]
pub(super) struct Position {
    pub(super) path: String,
    pub(super) version: String,
    offset: u64,
    line: u64,
    matched: bool,
    tail: String,
    pub(super) undecoded: Vec<u8>,
    #[serde(default)]
    encoding: Option<Encoding>,
    #[serde(default)]
    sample: Sample,
    #[serde(default)]
    log_check: Option<LogCheck>,
}

fn file_start(path: &str, m: &Metadata) -> Position {
    Position {
        path: path.into(),
        version: version(m),
        offset: 0,
        line: 1,
        matched: false,
        tail: String::new(),
        undecoded: vec![],
        encoding: None,
        sample: Sample::default(),
        log_check: None,
    }
}

#[derive(Serialize, Deserialize, Copy, Clone)]
enum Encoding {
    Utf8,
    Le,
    Be,
}
#[derive(Default, Serialize, Deserialize)]
struct Sample {
    n: usize,
    prefix: Vec<u8>,
    control: usize,
    nuls: usize,
    le: usize,
    be: usize,
    previous: u8,
}
impl Sample {
    fn count(&mut self, data: &[u8]) {
        fn ascii(b: u8) -> bool {
            b.is_ascii_graphic() || matches!(b, b' ' | b'\t' | b'\r' | b'\n')
        }
        for &b in data {
            if self.prefix.len() < 4 {
                self.prefix.push(b)
            }
            self.control += usize::from(b < 9 || (b > 13 && b < 32));
            self.nuls += usize::from(b == 0);
            if self.n % 2 == 1 {
                self.le += usize::from(ascii(self.previous) && b == 0);
                self.be += usize::from(self.previous == 0 && ascii(b));
            }
            self.previous = b;
            self.n += 1;
        }
    }
    fn encoding(&self, log: bool) -> Option<Encoding> {
        let p = self.prefix.as_slice();
        if p == [255, 254, 0, 0] || p == [0, 0, 254, 255] {
            return None;
        }
        if p.starts_with(&[255, 254]) {
            return Some(Encoding::Le);
        }
        if p.starts_with(&[254, 255]) {
            return Some(Encoding::Be);
        }
        let bom = usize::from(p.starts_with(&[239, 187, 191])) * 3;
        if self.nuls == 0 && self.control * 10 <= self.n - bom {
            return Some(Encoding::Utf8);
        }
        let pairs = self.n / 2;
        if bom == 0 && pairs >= 4 && self.le * 100 >= 65 * pairs && self.be * 100 <= 5 * pairs {
            return Some(Encoding::Le);
        }
        if bom == 0 && pairs >= 4 && self.be * 100 >= 65 * pairs && self.le * 100 <= 5 * pairs {
            return Some(Encoding::Be);
        }
        (log && self.nuls > 0).then_some(Encoding::Utf8)
    }
}

fn is_log(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
}

#[derive(Default, Serialize, Deserialize)]
struct LogCheck {
    characters: u64,
    nulls: u64,
    newline: bool,
    controls: bool,
}
impl LogCheck {
    fn count(&mut self, text: &str) {
        self.characters += text.encode_utf16().count() as u64;
        self.nulls += text.bytes().filter(|&b| b == 0).count() as u64;
        self.newline |= text.contains('\n');
        self.controls |= text.bytes().any(|b| matches!(b, 1..=8 | 14..=26 | 28..=31));
    }

    fn readable(&self, remaining: u64) -> bool {
        let characters = self.characters.saturating_add(remaining);
        self.nulls == 0
            || (!self.controls
                && (self.newline || remaining > 0)
                && characters >= 32
                && self.nulls <= (characters / 1024).max(1))
    }
}

fn decode(data: &[u8], encoding: Encoding, end: bool) -> Option<(String, usize)> {
    match encoding {
        Encoding::Utf8 => {
            let n = match std::str::from_utf8(data) {
                Ok(_) => data.len(),
                Err(e) if !end && e.error_len().is_none() => e.valid_up_to(),
                _ => return None,
            };
            Some((std::str::from_utf8(&data[..n]).ok()?.to_owned(), n))
        }
        Encoding::Le | Encoding::Be => {
            let unit = |pair: &[u8]| {
                if matches!(encoding, Encoding::Le) {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            };
            if end && !data.len().is_multiple_of(2) {
                return None;
            }
            let mut n = data.len() & !1;
            if n >= 2 && !end && (0xd800..=0xdbff).contains(&unit(&data[n - 2..n])) {
                n -= 2
            }
            let units = data[..n].as_chunks::<2>().0.iter().map(|p| unit(p));
            let text = char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .ok()?;
            if text
                .chars()
                .any(|c| matches!(c as u32,1..=8|14..=31|127..=159))
            {
                return None;
            }
            Some((text, n))
        }
    }
}

pub(super) fn scan(
    file: &File,
    pos: &mut Position,
    full_size: u64,
    needle: &str,
    max_bytes: usize,
    max_matches: usize,
    page: &mut SearchPage,
) -> crate::CoreResult<bool> {
    let mut buf = [0u8; 65536];
    let log = is_log(Path::new(&pos.path));
    let result_start = page.files.len();
    if pos.encoding.is_none() {
        let target = (full_size.min(8192)) as usize;
        if pos.sample.n < target {
            let n = (target - pos.sample.n).min(max_bytes - page.coverage.scanned_bytes);
            let read = file.read_at(&mut buf[..n], pos.sample.n as u64)?;
            pos.sample.count(&buf[..read]);
            page.coverage.scanned_bytes += read;
            if read < n {
                page.coverage.changed += 1;
                return Ok(true);
            }
            if pos.sample.n < target {
                return Ok(false);
            }
        }
        pos.encoding = pos.sample.encoding(log);
        pos.log_check = log.then(LogCheck::default);
        pos.sample = Sample::default();
    }
    let Some(encoding) = pos.encoding else {
        page.coverage.binary += 1;
        return Ok(true);
    };
    while pos.offset < full_size
        && page.coverage.scanned_bytes < max_bytes
        && page.files.len() + page.names.len() < max_matches
    {
        let n = (max_bytes - page.coverage.scanned_bytes)
            .min(buf.len())
            .min((full_size - pos.offset) as usize);
        let read = file.read_at(&mut buf[..n], pos.offset)?;
        if read == 0 {
            page.coverage.changed += 1;
            return Ok(true);
        }
        page.coverage.scanned_bytes += read;
        let carry = pos.undecoded.len();
        if carry as u64 > pos.offset {
            return Err(invalid("Invalid search cursor.").into());
        }
        let base = pos.offset - carry as u64;
        pos.undecoded.extend_from_slice(&buf[..read]);
        let Some((mut text, decoded)) = decode(
            &pos.undecoded,
            encoding,
            pos.offset + read as u64 >= full_size,
        ) else {
            page.files.truncate(result_start);
            page.coverage.binary += 1;
            return Ok(true);
        };
        if !log && text.contains('\0') {
            page.files.truncate(result_start);
            page.coverage.binary += 1;
            return Ok(true);
        }
        if let Some(check) = &mut pos.log_check {
            let next = pos.offset + read as u64;
            let remaining = full_size - next + (pos.undecoded.len() - decoded) as u64;
            check.count(&text);
            if !check.readable(remaining) {
                page.coverage.binary += 1;
                return Ok(true);
            }
            if remaining > 0 {
                pos.undecoded.drain(..decoded);
                pos.offset = next;
                continue;
            }
            pos.log_check = None;
            if base > 0 {
                // The whole log has now passed its text check. Reuse the
                // first chunk when possible, otherwise start the match pass.
                pos.undecoded.clear();
                pos.offset = 0;
                continue;
            }
        }
        if log && text.contains('\0') {
            text = text.replace('\0', " ");
        }
        let mut consumed = 0;
        for line in text.split_inclusive('\n') {
            let bytes = if matches!(encoding, Encoding::Utf8) {
                line.len()
            } else {
                line.encode_utf16().count() * 2
            };
            consumed += bytes;
            let content = if base == 0 && consumed == bytes {
                line.trim_start_matches('\u{feff}')
            } else {
                line
            };
            pos.tail.push_str(content.trim_end_matches(['\r', '\n']));
            if !pos.matched
                && let Some(preview) = matching_preview(&pos.tail, needle)
            {
                page.files.push(TextMatch {
                    path: pos.path.clone(),
                    line: pos.line,
                    preview,
                    size_bytes: page.coverage.standard.then_some(full_size),
                    updated_at: if page.coverage.standard {
                        Some(date(file.metadata()?.modified()?))
                    } else {
                        None
                    },
                });
                if page.coverage.standard {
                    return Ok(true);
                }
                pos.matched = true;
            }
            if line.ends_with('\n') {
                pos.line = pos.line.saturating_add(1);
                pos.tail.clear();
                pos.matched = false;
            } else {
                // A composed query may span more source characters at a
                // page boundary. Keep the original text for the next pass.
                let keep = if needle.is_ascii() {
                    needle.len()
                } else {
                    icu_normalizer::DecomposingNormalizer::new_nfd()
                        .normalize_iter(needle.chars())
                        .count()
                } + 80;
                if let Some((i, c)) = pos.tail.char_indices().rev().nth(keep) {
                    pos.tail.drain(..i + c.len_utf8());
                }
            }
            if page.names.len() + page.files.len() >= max_matches {
                break;
            }
        }
        if consumed < decoded {
            pos.offset = base + consumed as u64;
            pos.undecoded.clear();
            break;
        }
        pos.undecoded.drain(..decoded);
        pos.offset += read as u64;
    }
    Ok(pos.offset >= full_size)
}

pub(super) fn scan_candidate(
    page: &mut SearchPage,
    path: &str,
    meta: &Metadata,
) -> Option<Position> {
    if page.coverage.standard {
        let extension = Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(
            extension.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "heic"
                | "heif"
                | "tif"
                | "tiff"
                | "bmp"
                | "ico"
                | "icns"
                | "raw"
                | "cr2"
                | "nef"
                | "dng"
                | "psd"
                | "mp3"
                | "m4a"
                | "aac"
                | "wav"
                | "flac"
                | "ogg"
                | "opus"
                | "aiff"
                | "mp4"
                | "m4v"
                | "mov"
                | "avi"
                | "mkv"
                | "webm"
                | "wmv"
                | "zip"
                | "gz"
                | "tgz"
                | "bz2"
                | "xz"
                | "zst"
                | "7z"
                | "rar"
                | "tar"
                | "dmg"
                | "iso"
                | "pkg"
                | "deb"
                | "rpm"
                | "appimage"
                | "pdf"
                | "docx"
                | "xlsx"
                | "pptx"
                | "doc"
                | "xls"
                | "ppt"
                | "odt"
                | "ods"
                | "odp"
                | "pages"
                | "numbers"
                | "key"
                | "epub"
                | "exe"
                | "dll"
                | "so"
                | "dylib"
                | "o"
                | "a"
                | "class"
                | "jar"
                | "wasm"
                | "pyc"
                | "node"
                | "sqlite"
                | "db"
                | "woff"
                | "woff2"
                | "ttf"
                | "otf"
        ) {
            page.coverage.binary += 1;
            return None;
        }
        if meta.len() > 8 * 1024 * 1024 {
            page.coverage.oversized += 1;
            return None;
        }
    }
    Some(file_start(path, meta))
}

pub(in super::super) fn decode_text(bytes: &[u8], path: &Path) -> Option<String> {
    let log = is_log(path);
    let mut sample = Sample::default();
    sample.count(&bytes[..bytes.len().min(8192)]);
    let (mut text, _) = decode(bytes, sample.encoding(log)?, true)?;
    if text.contains('\0') {
        let mut check = LogCheck::default();
        check.count(&text);
        if !log || !check.readable(0) {
            return None;
        }
        text = text.replace('\0', " ");
    }
    Some(text.trim_start_matches('\u{feff}').to_owned())
}
