//! Each journal retains a live and a rotated generation. Status polling uses
//! its own pair so frequent reads cannot displace action receipts.
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

pub(super) struct Journal {
    path: PathBuf,
    older: PathBuf,
    file: File,
    first: Option<DateTime<Utc>>,
    pub since: Option<(DateTime<Utc>, String)>,
    pub damaged_until: Option<DateTime<Utc>>,
    rollback_to: Option<u64>,
    #[cfg(test)]
    pub fail_next_append: bool,
}

pub(super) fn open_file(path: &Path, write: bool) -> crate::HostResult<File> {
    let file = OpenOptions::new()
        .read(true)
        .create(write)
        .append(write)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .mode(0o600)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(crate::HostError::with_kind(
            io::ErrorKind::InvalidData,
            "Invalid receipt journal.",
        ));
    }
    Ok(file)
}
const REPLAY_HORIZON: chrono::Duration = chrono::Duration::minutes(6);

#[derive(Default)]
pub(super) struct Scan {
    pub first: Option<(DateTime<Utc>, String)>,
    pub damaged_until: Option<DateTime<Utc>>,
}

fn scan(file: &mut File, repair: bool, visit: &mut impl FnMut(Value)) -> crate::HostResult<Scan> {
    let modified = DateTime::<Utc>::from(file.metadata()?.modified()?);
    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(0))?;
    let mut complete = 0;
    let mut scan = Scan::default();
    let mut pending_damage = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = reader.read_until(b'\n', &mut line)?;
        if size == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            if repair {
                reader.get_ref().set_len(complete)?;
                reader.get_ref().sync_data()?;
            }
            break;
        }
        complete += size as u64;
        if line == b"\n" {
            continue;
        }
        let Ok(record) = serde_json::from_slice::<serde_json::Value>(&line) else {
            pending_damage = true;
            continue;
        };
        if let Some(raw) = record["at"].as_str()
            && let Ok(at) = raw.parse::<DateTime<Utc>>()
        {
            scan.first.get_or_insert_with(|| (at, raw.to_owned()));
            if pending_damage {
                scan.damaged_until = scan.damaged_until.max(Some(at + REPLAY_HORIZON));
                pending_damage = false;
            }
        }
        visit(record);
    }
    if pending_damage {
        scan.damaged_until = scan.damaged_until.max(Some(modified + REPLAY_HORIZON));
    }
    Ok(scan)
}

pub(super) fn scan_retired(path: &Path, visit: &mut impl FnMut(Value)) -> crate::HostResult<Scan> {
    match open_file(path, false) {
        Ok(mut file) => scan(&mut file, false, visit),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Scan::default()),
        Err(error) => Err(error),
    }
}

impl Journal {
    pub fn open(dir: &Path, name: &str, mut visit: impl FnMut(Value)) -> crate::HostResult<Self> {
        let path = dir.join(format!("{name}.jsonl"));
        let older = dir.join(format!("{name}.1.jsonl"));
        let prior = scan_retired(&older, &mut visit)?;
        let mut file = open_file(&path, true)?;
        let live = scan(&mut file, true, &mut visit)?;
        Ok(Self {
            path,
            older,
            file,
            first: live.first.map(|(at, _)| at),
            since: prior.first,
            damaged_until: prior.damaged_until.max(live.damaged_until),
            rollback_to: None,
            #[cfg(test)]
            fail_next_append: false,
        })
    }

    fn recover_append(&mut self) -> crate::HostResult<()> {
        if let Some(offset) = self.rollback_to {
            self.file.set_len(offset)?;
            self.file.sync_data()?;
            self.rollback_to = None;
        }
        Ok(())
    }

    pub fn append(&mut self, bytes: &[u8]) -> crate::HostResult<()> {
        self.recover_append()?;
        let offset = self.file.metadata()?.len();
        let result = self.write_line(bytes);
        if result.is_err() {
            self.rollback_to = Some(offset);
            let _ = self.recover_append();
        } else {
            self.first.get_or_insert_with(Utc::now);
        }
        result
    }

    fn write_line(&mut self, bytes: &[u8]) -> crate::HostResult<()> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_append) {
            self.file.write_all(&bytes[..bytes.len() / 2])?;
            return Err(crate::HostError::failure("injected receipt append failure"));
        }
        self.file.write_all(bytes)?;
        self.file.sync_data().map_err(Into::into)
    }

    pub fn rotate_if_due(&mut self) -> crate::HostResult<bool> {
        self.recover_append()?;
        if self.file.metadata()?.len() <= 8 * 1024 * 1024
            || self
                .first
                .is_none_or(|at| Utc::now() - at < chrono::Duration::minutes(5))
        {
            return Ok(false);
        }
        amplefile_core::rotate_journal(
            &self.path,
            &self.older,
            amplefile_core::JournalRotation::Move,
        )?;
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
