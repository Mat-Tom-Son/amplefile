//! Each journal retains a live and a rotated generation. Status polling uses
//! its own pair so frequent reads cannot displace action receipts.
use super::ledger::Entry;
use chrono::{DateTime, Utc};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

pub(super) struct Journal {
    path: PathBuf,
    older: PathBuf,
    file: File,
    first: Option<DateTime<Utc>>,
    pub since: Option<String>,
}

pub(super) fn open_file(path: &Path, write: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .create(write)
        .append(write)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .mode(0o600)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid receipt journal.",
        ));
    }
    Ok(file)
}
fn scan(
    file: &mut File,
    repair: bool,
    visit: &mut impl FnMut(Entry),
) -> io::Result<Option<String>> {
    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(0))?;
    let mut good = 0;
    let mut first = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = reader.read_until(b'\n', &mut line)?;
        if size == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            if repair {
                reader.get_ref().set_len(good)?;
                reader.get_ref().sync_all()?;
            }
            break;
        }
        let entry: Entry = serde_json::from_slice(&line)?;
        if first.is_none() {
            first = Some(entry.at.clone());
        }
        visit(entry);
        good += size as u64;
    }
    Ok(first)
}
impl Journal {
    pub fn open(dir: &Path, name: &str, mut visit: impl FnMut(Entry)) -> io::Result<Self> {
        let path = dir.join(format!("{name}.jsonl"));
        let older = dir.join(format!("{name}.1.jsonl"));
        let since = match open_file(&older, false) {
            Ok(mut f) => scan(&mut f, false, &mut visit)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let mut file = open_file(&path, true)?;
        let first = scan(&mut file, true, &mut visit)?
            .map(|s| s.parse())
            .transpose()
            .map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "Invalid receipt timestamp.")
            })?;
        Ok(Self {
            path,
            older,
            file,
            first,
            since,
        })
    }
    pub fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.file.sync_data()?;
        self.first.get_or_insert_with(Utc::now);
        Ok(())
    }
    pub fn rotate_if_due(&self) -> io::Result<bool> {
        if self.file.metadata()?.len() <= 8 * 1024 * 1024
            || self
                .first
                .is_none_or(|at| Utc::now() - at < chrono::Duration::minutes(5))
        {
            return Ok(false);
        }
        fs::rename(&self.path, &self.older)?;
        File::open(self.path.parent().unwrap())?.sync_all()?;
        Ok(true)
    }
}

pub(super) fn background_read(name: &str) -> bool {
    matches!(
        name,
        "chat.status"
            | "chat.children"
            | "chats.list"
            | "agent.status"
            | "agent.list"
            | "agent.overview"
            | "connected-folders.worker.show"
            | "connected-folders.role.show"
            | "automations.list"
            | "automations.models"
            | "automations.show"
            | "automations.status"
            | "automations.receipts"
            | "recently-deleted.list"
            | "requests.list"
            | "requests.show"
            | "jobs.list"
            | "jobs.show"
            | "receipts.show"
            | "trash.list"
            | "command-line.status"
            | "automations.templates"
    )
}
