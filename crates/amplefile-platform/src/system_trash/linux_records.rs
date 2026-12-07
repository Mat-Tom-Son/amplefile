//! freedesktop.org Trash metadata is editable by other file managers. Read it
//! through pinned directories and never use an invalid origin for Put Back.
use super::*;
use chrono::{Local, NaiveDateTime, TimeZone};
use rustix::{
    fd::OwnedFd,
    fs::{self as unix, AtFlags, Mode, OFlags},
};
use std::{collections::HashSet, ffi::OsStr, io::Read, os::unix::ffi::OsStrExt};

const MAX_INFO: u64 = 65536;
const MAX_ITEMS: usize = 10_000;
struct Bin {
    path: PathBuf,
    base: PathBuf,
    files: OwnedFd,
    info: OwnedFd,
}
fn subdir(root: &OwnedFd, name: &str) -> io::Result<OwnedFd> {
    Ok(unix::openat(
        root,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}
impl Bin {
    fn open(path: &Path, home: &Path) -> io::Result<Self> {
        let root = crate::directory(path)?;
        let uid = rustix::process::getuid().as_raw();
        let base = if path == home {
            home.parent().ok_or_else(conflict)?
        } else {
            if unix::fstat(&root)?.st_uid != uid {
                return Err(conflict());
            }
            let parent = path.parent().ok_or_else(conflict)?;
            if path.file_name() == Some(OsStr::new(&format!(".Trash-{uid}"))) {
                parent
            } else if path.file_name() == Some(OsStr::new(&uid.to_string()))
                && parent.file_name() == Some(OsStr::new(".Trash"))
            {
                let shared = fs::symlink_metadata(parent)?;
                if !shared.is_dir() || shared.mode() & 0o1000 == 0 {
                    return Err(conflict());
                }
                parent.parent().ok_or_else(conflict)?
            } else {
                return Err(conflict());
            }
        };
        Ok(Self {
            path: path.into(),
            base: base.into(),
            files: subdir(&root, "files")?,
            info: subdir(&root, "info")?,
        })
    }
    fn record(&self, name: &OsStr) -> io::Result<Record> {
        let path = self.path.join("files").join(name);
        let payload = metadata(&self.files, name)?;
        let mut info_name = name.to_owned();
        info_name.push(".trashinfo");
        let info_path = self.path.join("info").join(&info_name);
        let data_key = identifier(&path, &payload);
        let opened = unix::openat(
            &self.info,
            &info_name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        );
        let (info, id, original, deleted_at) = match opened {
            Ok(fd) => {
                let file = fs::File::from(fd);
                let m = file.metadata()?;
                if !m.is_file() {
                    (None, data_key, None, None)
                } else {
                    let saved_id = identifier(&info_path, &m);
                    let mut data = Vec::new();
                    let (original, date) = if m.len() <= MAX_INFO
                        && file.take(MAX_INFO + 1).read_to_end(&mut data).is_ok()
                        && data.len() <= MAX_INFO as usize
                    {
                        std::str::from_utf8(&data)
                            .ok()
                            .map(|s| parse(s, &self.base))
                            .unwrap_or_default()
                    } else {
                        (None, None)
                    };
                    (
                        Some(info_path),
                        format!("{saved_id}.{data_key}"),
                        original,
                        date,
                    )
                }
            }
            Err(_) => (None, data_key, None, None),
        };
        let display = original
            .as_ref()
            .and_then(|p| p.file_name())
            .unwrap_or(name)
            .to_string_lossy()
            .into_owned();
        Ok(Record {
            path,
            info,
            row: TrashItem {
                id,
                name: display,
                original_path: original,
                deleted_at,
                size_bytes: payload.is_file().then_some(payload.len()),
                directory: payload.is_dir(),
            },
        })
    }
    fn entries(&self, out: &mut Vec<Record>) -> io::Result<()> {
        for entry in unix::Dir::read_from(&self.files)? {
            if out.len() == MAX_ITEMS {
                break;
            }
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if crate::checked_name(name).is_err() {
                continue;
            }
            if let Ok(record) = self.record(name) {
                out.push(record);
            }
        }
        Ok(())
    }
}
// Linux O_PATH + O_NOFOLLOW opens the link itself and never opens the payload
// for reading, even when the payload is a FIFO, a socket, or a broken link.
fn metadata(parent: &OwnedFd, name: &OsStr) -> io::Result<fs::Metadata> {
    let fd = unix::openat(
        parent,
        name,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    fs::File::from(fd).metadata()
}
fn original(raw: &str, base: &Path) -> Option<PathBuf> {
    let b = raw.as_bytes();
    for (i, &byte) in b.iter().enumerate() {
        if byte == b'%'
            && !b
                .get(i + 1..i + 3)
                .is_some_and(|v| v.iter().all(u8::is_ascii_hexdigit))
        {
            return None;
        }
    }
    let text = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    if text.is_empty()
        || text.len() > 4096
        || text.chars().any(|c| c < ' ' || c == '\u{7f}')
        || text.split('/').any(|v| v == "." || v == "..")
    {
        return None;
    }
    let candidate = if text.starts_with('/') {
        PathBuf::from("/")
    } else {
        base.to_owned()
    };
    let components = text
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    if components.is_empty() {
        return None;
    }
    Some(components.into_iter().fold(candidate, |p, n| p.join(n)))
}
fn parse(text: &str, base: &Path) -> (Option<PathBuf>, Option<i64>) {
    let mut lines = text
        .lines()
        .filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with('#'));
    if lines.next() != Some("[Trash Info]") {
        return (None, None);
    }
    let mut p = None;
    let mut d = None;
    let mut duplicate = false;
    for line in lines.take_while(|s| !s.starts_with('[')) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "Path" => duplicate |= p.replace(value).is_some(),
            "DeletionDate" => duplicate |= d.replace(value).is_some(),
            _ => {}
        }
    }
    let date = d
        .and_then(|s| {
            ["%Y-%m-%dT%H:%M:%S", "%Y%m%dT%H:%M:%S"]
                .iter()
                .find_map(|f| NaiveDateTime::parse_from_str(s.trim(), f).ok())
        })
        .and_then(|t| Local.from_local_datetime(&t).earliest())
        .map(|t| t.timestamp());
    (
        (!duplicate)
            .then(|| p.and_then(|v| original(v, base)))
            .flatten(),
        date,
    )
}
fn bins() -> io::Result<Vec<Bin>> {
    let home = super::linux::data_home()?.join("Trash");
    // A new profile can have no Trash folder anywhere. Reading that state
    // neither creates the directory nor reports a failed Trash listing.
    let mut paths = trash::os_limited::trash_folders()
        .unwrap_or_default()
        .into_iter()
        .collect::<Vec<_>>();
    paths.sort();
    paths.insert(0, home.clone());
    let mut seen = HashSet::new();
    let mut bins = vec![];
    for path in paths {
        if let Ok(bin) = Bin::open(&path, &home) {
            let stat = unix::fstat(&bin.files)?;
            if seen.insert((stat.st_dev, stat.st_ino)) {
                bins.push(bin);
            }
        }
    }
    Ok(bins)
}
pub(super) fn records() -> io::Result<Vec<Record>> {
    let mut out = vec![];
    for bin in bins()? {
        bin.entries(&mut out)?;
        if out.len() == MAX_ITEMS {
            break;
        }
    }
    Ok(out)
}
pub fn put_back(id: &str, check: impl Fn(&Path) -> io::Result<()>) -> io::Result<PathBuf> {
    let row = records()?
        .into_iter()
        .find(|s| s.row.id == id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Item no longer found in Trash."))?;
    let bin_path = row
        .path
        .parent()
        .and_then(Path::parent)
        .ok_or_else(conflict)?;
    let home = super::linux::data_home()?.join("Trash");
    let bin = Bin::open(bin_path, &home)?;
    put_back_record(&bin, row, id, check)
}
fn put_back_record(
    bin: &Bin,
    row: Record,
    id: &str,
    check: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let original = row.row.original_path.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "The Trash record does not contain a usable original location.",
        )
    })?;
    let name = row.path.file_name().ok_or_else(conflict)?;
    let entry = Entry::open(&row.path)?;
    let destination = original.parent().ok_or_else(conflict)?;
    let parent = destination.canonicalize()?;
    let leaf = original.file_name().ok_or_else(conflict)?;
    check(&original)?;
    check(&parent.join(leaf))?;
    if bin.record(name)?.row.id != id {
        return Err(conflict());
    }
    let pinned = crate::directory(&parent)?;
    entry.check()?;
    let live = unix::fstat(&pinned)?;
    let resolved = fs::metadata(destination)?;
    if (live.st_dev, live.st_ino) != (resolved.dev(), resolved.ino()) {
        return Err(conflict());
    }
    unix::renameat_with(
        &bin.files,
        name,
        &pinned,
        leaf,
        unix::RenameFlags::NOREPLACE,
    )?;
    unix::fsync(&pinned)?;
    unix::fsync(&bin.files)?;
    if let Some(info) = row.info {
        let info_name = info.file_name().ok_or_else(conflict)?;
        if let Ok(m) = metadata(&bin.info, info_name)
            && id.starts_with(&format!("{}.", identifier(&info, &m)))
        {
            unix::unlinkat(&bin.info, info_name, AtFlags::empty())?;
            unix::fsync(&bin.info)?;
        }
    }
    Ok(parent.join(leaf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn freedesktop_group_is_strict_and_accepts_other_file_managers() {
        let root = Path::new("/volume");
        let (path, date) = parse(
            "# old host\r\n[Trash Info]\r\nPath=dir/A%20%25%20B.txt\r\nDeletionDate=20261201T12:30:45\r\n[Other]\r\nPath=else",
            root,
        );
        assert_eq!(path.as_deref(), Some(Path::new("/volume/dir/A % B.txt")));
        assert!(date.is_some());
        assert_eq!(
            parse("[Trash Info]\nPath=/trailing space ", root)
                .0
                .as_deref(),
            Some(Path::new("/trailing space "))
        );
        for damaged in [
            "[Other]\nPath=/file",
            "[Trash Info]\nPath=/a\nPath=/b",
            "[Trash Info]\nPath=/a\nDeletionDate=a\nDeletionDate=b",
            "[Trash Info]\nPath=%FF",
            "[Trash Info]\nPath=/a/%2e%2e/file",
            "[Trash Info]\nPath=/",
            "[Trash Info]\nPath=%00",
            "[Trash Info]\nPath=bad%",
        ] {
            assert_eq!(parse(damaged, root).0, None, "{damaged}");
        }
    }
    #[test]
    fn reads_only_regular_info_and_puts_back_the_pinned_pair_without_overwriting() -> io::Result<()>
    {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("Trash");
        let files = path.join("files");
        let info = path.join("info");
        fs::create_dir_all(&files)?;
        fs::create_dir(&info)?;
        let bin = Bin::open(&path, &path)?;
        let item = OsStr::new("freedesktop.2");
        let target = tmp.path().join("Original.txt");
        fs::write(files.join(item), b"original bytes")?;
        let i = info.join("freedesktop.2.trashinfo");
        let manifest = format!(
            "[Trash Info]\nPath={}\nDeletionDate=2026-12-03T11:12:13\n",
            target.display()
        );
        fs::write(&i, &manifest)?;
        let listed = bin.record(item)?;
        assert_eq!(listed.row.name, "Original.txt");
        assert_eq!(listed.row.original_path.as_deref(), Some(target.as_path()));
        fs::write(&target, b"different occupant")?;
        let id = listed.row.id.clone();
        assert_eq!(
            put_back_record(&bin, listed, &id, |_| Ok(()))
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target)?, b"different occupant");
        assert_eq!(fs::read(files.join(item))?, b"original bytes");
        fs::remove_file(&target)?;
        let old = bin.record(item)?;
        fs::rename(&i, tmp.path().join("old-info"))?;
        fs::write(&i, &manifest)?;
        assert!(put_back_record(&bin, old, &id, |_| Ok(())).is_err());
        let current = bin.record(item)?;
        let current_id = current.row.id.clone();
        assert_eq!(
            put_back_record(&bin, current, &current_id, |_| Ok(()))?,
            target
        );
        assert_eq!(fs::read(&target)?, b"original bytes");
        assert!(!i.exists());
        fs::write(files.join(item), b"another item")?;
        symlink(tmp.path().join("old-info"), &i)?;
        assert!(bin.record(item)?.row.original_path.is_none());
        fs::remove_file(&i)?;
        let f = fs::File::create(&i)?;
        f.set_len(MAX_INFO + 1)?;
        assert!(bin.record(item)?.row.original_path.is_none());
        fs::remove_file(&i)?;
        unix::mknodat(
            unix::CWD,
            &i,
            unix::FileType::Fifo,
            Mode::RUSR | Mode::WUSR,
            0,
        )?;
        assert!(bin.record(item)?.row.original_path.is_none());
        fs::rename(&info, tmp.path().join("old-group"))?;
        symlink(tmp.path().join("old-group"), &info)?;
        assert!(Bin::open(&path, &path).is_err());
        Ok(())
    }
}
