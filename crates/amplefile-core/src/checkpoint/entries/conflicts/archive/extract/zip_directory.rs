//! ZIP readers commonly index files by name. For the rare archive containing
//! duplicate central entries, expose just the first of each to the same decoder.
//! The payload stays in its original file; only the directory is held in RAM.
use super::*;

pub(super) trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}
struct DirectoryView {
    file: File,
    data: u64,
    directory: Vec<u8>,
    pos: u64,
}
impl Read for DirectoryView {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos < self.data {
            let size = (self.data - self.pos).min(out.len() as u64) as usize;
            let n = self.file.read(&mut out[..size])?;
            self.pos += n as u64;
            Ok(n)
        } else {
            let at = usize::try_from(self.pos - self.data).unwrap_or(usize::MAX);
            let bytes = self.directory.get(at..).unwrap_or_default();
            let n = bytes.len().min(out.len());
            out[..n].copy_from_slice(&bytes[..n]);
            self.pos += n as u64;
            Ok(n)
        }
    }
}
impl Seek for DirectoryView {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let edge = self
            .data
            .checked_add(self.directory.len() as u64)
            .ok_or_else(corrupted)?;
        self.pos = match from {
            SeekFrom::Start(v) => Some(v),
            SeekFrom::Current(v) => self.pos.checked_add_signed(v),
            SeekFrom::End(v) => edge.checked_add_signed(v),
        }
        .ok_or_else(corrupted)?;
        if self.pos < self.data {
            self.file.seek(SeekFrom::Start(self.pos))?;
        }
        Ok(self.pos)
    }
}
pub(super) fn first_entries(
    mut file: File,
    start: u64,
    base: u64,
    length: u64,
    count: u64,
    op: &FileOperation,
) -> crate::CoreResult<OpenZip> {
    file.seek(SeekFrom::Start(start))?;
    let mut input = (&mut file).take(length);
    let mut seen = BTreeSet::new();
    let mut kept = Vec::new();
    let mut repeats = Vec::new();
    for _ in 0..count {
        op.update(|_| {})?;
        let mut h = [0; 46];
        input.read_exact(&mut h)?;
        if !h.starts_with(b"PK\x01\x02") {
            return Err(corrupted().into());
        }
        let n = le16(&h[28..]) as usize;
        let mut rest = vec![0; n + le16(&h[30..]) as usize + le16(&h[32..]) as usize];
        input.read_exact(&mut rest)?;
        if seen.insert(rest[..n].to_vec()) {
            kept.extend_from_slice(&h);
            kept.extend_from_slice(&rest)
        } else {
            repeats.push(String::from_utf8_lossy(&rest[..n]).into_owned())
        }
    }
    let total = seen.len() as u64;
    let size = kept.len() as u64;
    let offset = start.checked_sub(base).ok_or_else(corrupted)?;
    let wide = total >= u16::MAX as u64 || size >= u32::MAX as u64 || offset >= u32::MAX as u64;
    if wide {
        let trailer = offset.checked_add(size).ok_or_else(corrupted)?;
        kept.extend_from_slice(b"PK\x06\x06");
        kept.extend_from_slice(&44u64.to_le_bytes());
        kept.extend_from_slice(&45u16.to_le_bytes());
        kept.extend_from_slice(&45u16.to_le_bytes());
        kept.extend_from_slice(&[0; 8]);
        for v in [total, total, size, offset] {
            kept.extend_from_slice(&v.to_le_bytes());
        }
        kept.extend_from_slice(b"PK\x06\x07");
        kept.extend_from_slice(&[0; 4]);
        kept.extend_from_slice(&trailer.to_le_bytes());
        kept.extend_from_slice(&1u32.to_le_bytes());
    }
    kept.extend_from_slice(b"PK\x05\x06");
    kept.extend_from_slice(&[0; 4]);
    let n = if wide { u16::MAX } else { total as u16 };
    kept.extend_from_slice(&n.to_le_bytes());
    kept.extend_from_slice(&n.to_le_bytes());
    for v in [size, offset] {
        kept.extend_from_slice(&(if wide { u32::MAX } else { v as u32 }).to_le_bytes());
    }
    kept.extend_from_slice(&[0; 2]);
    file.rewind()?;
    let reader: Box<dyn ReadSeek> = Box::new(DirectoryView {
        file,
        data: start,
        directory: kept,
        pos: 0,
    });
    let archive = ZipArchive::new(reader)?;
    if archive.has_duplicate_names() || archive.len() != seen.len() {
        return Err(corrupted().into());
    }
    Ok((archive, repeats))
}
