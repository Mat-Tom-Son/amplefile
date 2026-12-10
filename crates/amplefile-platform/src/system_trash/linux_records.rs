//! freedesktop.org Trash metadata is editable by other file managers. Read it
//! through pinned directories and never use an invalid origin for Put Back.
use super::*;
use chrono::{Local, NaiveDateTime, TimeZone};
use rustix::{
    fd::OwnedFd,
    fs::{self as unix, AtFlags, Mode, OFlags},
};
use std::{
    collections::{BTreeSet, HashSet},
    ffi::{OsStr, OsString},
    io::Read,
    os::unix::ffi::{OsStrExt, OsStringExt},
};

const MAX_INFO: u64 = 65536;

struct Bin {
    path: PathBuf,
    base: PathBuf,
    source: TrashSource,
    files: OwnedFd,
    info: OwnedFd,
}
fn subdir(root: &OwnedFd, name: &str) -> crate::PlatformResult<OwnedFd> {
    Ok(unix::openat(
        root,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}
impl Bin {
    fn open(path: &Path, home: &Path) -> crate::PlatformResult<Self> {
        let root = crate::directory(path)?;
        let uid = rustix::process::getuid().as_raw();
        let base = if path == home {
            home.parent().ok_or_else(conflict)?
        } else {
            if unix::fstat(&root)?.st_uid != uid {
                return Err(conflict().into());
            }
            let parent = path.parent().ok_or_else(conflict)?;
            if path.file_name() == Some(OsStr::new(&format!(".Trash-{uid}"))) {
                parent
            } else if path.file_name() == Some(OsStr::new(&uid.to_string()))
                && parent.file_name() == Some(OsStr::new(".Trash"))
            {
                let shared = fs::symlink_metadata(parent)?;
                if !shared.is_dir() || shared.mode() & 0o1000 == 0 {
                    return Err(conflict().into());
                }
                parent.parent().ok_or_else(conflict)?
            } else {
                return Err(conflict().into());
            }
        };
        Ok(Self {
            path: path.into(),
            base: base.into(),
            source: if path == home {
                TrashSource::Home
            } else {
                TrashSource::Volume
            },
            files: subdir(&root, "files")?,
            info: subdir(&root, "info")?,
        })
    }
    fn record(&self, name: &OsStr) -> crate::PlatformResult<Record> {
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
        let unreadable = || (None, None, Some("Its Trash record can’t be read."));
        let (info, id, (original, deleted_at, mut problem)) = match opened {
            Ok(fd) => {
                let file = fs::File::from(fd);
                let m = file.metadata()?;
                if !m.is_file() {
                    (None, data_key, unreadable())
                } else {
                    let saved_id = identifier(&info_path, &m);
                    let mut data = Vec::new();
                    let parsed = if m.len() <= MAX_INFO
                        && file.take(MAX_INFO + 1).read_to_end(&mut data).is_ok()
                        && data.len() <= MAX_INFO as usize
                    {
                        std::str::from_utf8(&data)
                            .ok()
                            .map(|s| parse(s, &self.base))
                            .unwrap_or_else(unreadable)
                    } else {
                        unreadable()
                    };
                    (Some(info_path), format!("{saved_id}.{data_key}"), parsed)
                }
            }
            Err(_) => (None, data_key, unreadable()),
        };
        if self.source == TrashSource::Volume
            && original
                .as_ref()
                .is_some_and(|path| !path.starts_with(&self.base))
        {
            problem = Some("Its Trash record names a place outside the drive it was trashed on.");
        }
        let display = original
            .as_ref()
            .and_then(|p| p.file_name())
            .unwrap_or(name)
            .to_string_lossy()
            .into_owned();
        Ok(Record {
            path,
            info,
            details: TrashItemDetails {
                item: TrashItem {
                    id,
                    name: display,
                    original_path: original,
                    deleted_at,
                    size_bytes: (payload.is_file() || payload.is_symlink())
                        .then_some(payload.len()),
                    directory: payload.is_dir(),
                },
                kind: TrashKind::from(&payload),
                trash: self.source,
                volume_path: (self.source == TrashSource::Volume).then(|| self.base.clone()),
                can_put_back: problem.is_none(),
                put_back_note: problem.map(str::to_owned),
                deleted_at_iso: deleted_at
                    .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
                    .map(|date| date.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
            },
        })
    }
    fn entries(&self, out: &mut Vec<Record>) -> crate::PlatformResult<()> {
        for entry in unix::Dir::read_from(&self.files)? {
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
fn metadata(parent: &OwnedFd, name: &OsStr) -> crate::PlatformResult<fs::Metadata> {
    let fd = unix::openat(
        parent,
        name,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    fs::File::from(fd).metadata().map_err(Into::into)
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
fn parse(text: &str, base: &Path) -> (Option<PathBuf>, Option<i64>, Option<&'static str>) {
    const DAMAGED: &str = "Its Trash record is damaged.";
    let mut lines = text
        .lines()
        .filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with('#'));
    if lines.next().map(str::trim) != Some("[Trash Info]") {
        return (None, None, Some(DAMAGED));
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
    if duplicate {
        return (None, date, Some(DAMAGED));
    }
    let Some(path) = p else {
        return (
            None,
            date,
            Some("Its Trash record doesn’t say where it came from."),
        );
    };
    match original(path, base) {
        Some(path) => (Some(path), date, None),
        None => (
            None,
            date,
            Some("Its Trash record names a location AmpleFile can’t use."),
        ),
    }
}
#[derive(Default)]
struct Bins {
    readable: Vec<Bin>,
    unchecked: BTreeSet<PathBuf>,
}

fn volume_for_bin(path: &Path) -> Option<&Path> {
    let parent = path.parent()?;
    if parent.file_name() == Some(OsStr::new(".Trash")) {
        parent.parent()
    } else {
        Some(parent)
    }
}

fn bins() -> crate::PlatformResult<Bins> {
    let home = super::linux::data_home()?.join("Trash");
    let mut mountinfo = Vec::new();
    fs::File::open("/proc/self/mountinfo")?
        .take(4 * 1024 * 1024)
        .read_to_end(&mut mountinfo)?;
    discover_bins(&home, volume_tops(&mountinfo))
}

fn volume_tops(mountinfo: &[u8]) -> impl Iterator<Item = PathBuf> + '_ {
    mountinfo.split(|&byte| byte == b'\n').filter_map(|line| {
        let mut fields = line.split(|&byte| byte == b' ');
        let path = fields.nth(4)?;
        let filesystem = fields.skip_while(|field| *field != b"-").nth(1)?;
        if matches!(
            filesystem,
            b"autofs"
                | b"binfmt_misc"
                | b"bpf"
                | b"cgroup"
                | b"cgroup2"
                | b"configfs"
                | b"debugfs"
                | b"devpts"
                | b"devtmpfs"
                | b"efivarfs"
                | b"fusectl"
                | b"fuse.gvfsd-fuse"
                | b"fuse.lxcfs"
                | b"fuse.portal"
                | b"fuse.snapfuse"
                | b"hugetlbfs"
                | b"mqueue"
                | b"nsfs"
                | b"overlay"
                | b"proc"
                | b"pstore"
                | b"rpc_pipefs"
                | b"securityfs"
                | b"selinuxfs"
                | b"squashfs"
                | b"sysfs"
                | b"tracefs"
        ) {
            return None;
        }
        let mut decoded = Vec::with_capacity(path.len());
        let mut rest = path;
        while let Some((&first, tail)) = rest.split_first() {
            let (byte, remainder) = match rest {
                [b'\\', b'0', b'4', b'0', remainder @ ..] => (b' ', remainder),
                [b'\\', b'0', b'1', b'1', remainder @ ..] => (b'\t', remainder),
                [b'\\', b'0', b'1', b'2', remainder @ ..] => (b'\n', remainder),
                [b'\\', b'1', b'3', b'4', remainder @ ..] => (b'\\', remainder),
                _ => (first, tail),
            };
            decoded.push(byte);
            rest = remainder;
        }
        let mount = PathBuf::from(OsString::from_vec(decoded));
        (mount.is_absolute()
            // Boot and firmware partitions are system mounts, not user drives.
            && !["/boot", "/efi", "/dev", "/proc", "/sys"]
                .iter()
                .any(|p| mount.starts_with(p))
            && (!mount.starts_with("/run") || mount.starts_with("/run/media")))
        .then_some(mount)
    })
}

fn discover_bins(
    home: &Path,
    volumes: impl IntoIterator<Item = PathBuf>,
) -> crate::PlatformResult<Bins> {
    let uid = rustix::process::getuid().as_raw();
    let personal_name = format!(".Trash-{uid}");
    let shared_name = uid.to_string();
    let mut paths = vec![home.to_owned()];
    let mut unchecked = BTreeSet::new();
    let mut seen = HashSet::new();
    for top in volumes
        .into_iter()
        .filter(|top| seen.insert(top.clone()))
        .take(512)
    {
        let shared = top.join(".Trash");
        let mut check = |path: PathBuf, shared: bool| match fs::symlink_metadata(&path) {
            Ok(meta) if shared && meta.is_dir() && meta.mode() & 0o1000 != 0 => {
                match fs::symlink_metadata(path.join(&shared_name)) {
                    Ok(_) => paths.push(path.join(&shared_name)),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => {
                        unchecked.insert(top.clone());
                    }
                }
            }
            Ok(_) if !shared => paths.push(path),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                unchecked.insert(top.clone());
            }
        };
        check(shared, true);
        check(top.join(&personal_name), false);
    }
    let mut bins = open_bins(home, paths)?;
    bins.unchecked.extend(unchecked);
    Ok(bins)
}

#[cfg(test)]
mod coverage_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn one_unreadable_root_does_not_lose_readable_trash_and_retry_recovers_it() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let home = fixture.path().join("home/Trash");
        let cedar = fixture.path().join("Cedar Drive");
        let oak = fixture.path().join("Oak Drive");
        let empty = fixture.path().join("Empty Drive");
        let shared = cedar.join(".Trash");
        let uid = rustix::process::getuid().as_raw();
        let cedar_bin = shared.join(uid.to_string());
        let oak_bin = oak.join(format!(".Trash-{uid}"));
        for root in [&home, &cedar_bin, &oak_bin] {
            fs::create_dir_all(root.join("files"))?;
            fs::create_dir_all(root.join("info"))?;
        }
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777))?;
        fs::create_dir(&empty)?;
        fs::write(home.join("files/Home.txt"), "home")?;
        fs::write(cedar_bin.join("files/Cedar.txt"), "cedar")?;
        fs::write(oak_bin.join("files/Oak.txt"), "oak")?;
        fs::rename(cedar_bin.join("info"), cedar_bin.join("info-recovery"))?;
        fs::write(cedar_bin.join("info"), "not a directory")?;

        let scan = || {
            read_bins(discover_bins(
                &home,
                [&cedar, &oak, &empty].map(PathBuf::from),
            )?)
        };
        let names = |result: &Inventory| {
            result
                .items
                .iter()
                .map(|r| r.details.item.name.clone())
                .collect::<BTreeSet<_>>()
        };
        let partial = scan()?;
        assert_eq!(partial.unavailable_volumes, ["Cedar Drive"]);
        assert_eq!(
            names(&partial),
            BTreeSet::from(["Home.txt".into(), "Oak.txt".into()])
        );

        fs::remove_file(cedar_bin.join("info"))?;
        fs::rename(cedar_bin.join("info-recovery"), cedar_bin.join("info"))?;
        let complete = scan()?;
        assert!(complete.unavailable_volumes.is_empty());
        assert_eq!(
            names(&complete),
            BTreeSet::from(["Cedar.txt".into(), "Home.txt".into(), "Oak.txt".into(),])
        );
        Ok(())
    }

    #[test]
    fn mount_points_decode_spaces_and_exclude_virtual_mounts() {
        let mountinfo = b"31 20 8:2 / /media/Cedar\\040Drive rw - ext4 /dev/sdb1 rw\n\
                         32 20 0:33 / /mnt/Network rw - nfs4 server:/share rw\n\
                         33 20 0:34 / /sys rw - sysfs sysfs rw\n\
                         34 20 8:3 / /boot/efi rw - vfat /dev/sda1 rw\n";
        assert_eq!(
            volume_tops(mountinfo).collect::<Vec<_>>(),
            [
                PathBuf::from("/media/Cedar Drive"),
                PathBuf::from("/mnt/Network")
            ]
        );
    }
}

fn open_bins(home: &Path, paths: impl IntoIterator<Item = PathBuf>) -> crate::PlatformResult<Bins> {
    let mut seen = HashSet::new();
    let mut bins = Bins::default();
    for path in paths {
        let opened = Bin::open(&path, home).and_then(|bin| {
            let stat = unix::fstat(&bin.files)?;
            Ok((bin, (stat.st_dev, stat.st_ino)))
        });
        match opened {
            Ok((bin, identity)) => {
                if seen.insert(identity) {
                    bins.readable.push(bin);
                }
            }
            Err(error) if path == home => {
                if error.kind() != io::ErrorKind::NotFound {
                    return Err(error);
                }
            }
            Err(_) => {
                if let Some(volume) = volume_for_bin(&path) {
                    bins.unchecked.insert(volume.into());
                }
            }
        }
    }
    Ok(bins)
}

pub(super) fn inventory() -> crate::PlatformResult<Inventory> {
    read_bins(bins()?)
}

fn read_bins(bins: Bins) -> crate::PlatformResult<Inventory> {
    let mut out = Inventory::default();
    let mut unchecked = bins.unchecked;
    for bin in bins.readable {
        let mut records = Vec::new();
        let result = bin.entries(&mut records).and_then(|()| bin.strays());
        match result {
            Ok(strays) => {
                out.items.extend(records);
                out.strays.extend(strays);
            }
            Err(error) if bin.source == TrashSource::Home => return Err(error),
            Err(_) => {
                unchecked.insert(bin.base);
            }
        }
    }
    out.unavailable_volumes = unchecked
        .into_iter()
        .map(|top| {
            top.file_name()
                .unwrap_or(top.as_os_str())
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    Ok(out)
}

pub(super) fn records() -> crate::PlatformResult<Vec<Record>> {
    let mut out = vec![];
    for bin in bins()?.readable {
        bin.entries(&mut out)?;
    }
    Ok(out)
}
pub(super) fn measure_visible(rows: &mut [Record]) {
    use std::collections::HashMap;
    let mut cache = HashMap::new();
    let mut budget = 50_000usize;
    for record in rows.iter_mut().filter(|s| s.details.item.directory) {
        let Some(bin_path) = record.path.parent().and_then(Path::parent) else {
            continue;
        };
        let entries = cache
            .entry(bin_path.to_owned())
            .or_insert_with(|| directory_sizes(bin_path).unwrap_or_default());
        let Some(name) = record.path.file_name() else {
            continue;
        };
        if let Some(&(bytes, time)) = name.to_str().and_then(|n| entries.get(n))
            && record
                .info
                .as_ref()
                .and_then(|p| fs::symlink_metadata(p).ok())
                .is_some_and(|m| m.is_file() && m.mtime() == time)
        {
            record.details.item.size_bytes = Some(bytes);
            continue;
        }
        if budget > 0
            && let Ok(fd) = crate::directory(&record.path)
        {
            record.details.item.size_bytes = folder_bytes(&fd, &mut budget, 0).ok();
        }
    }
}
fn directory_sizes(
    root: &Path,
) -> crate::PlatformResult<std::collections::HashMap<String, (u64, i64)>> {
    let root = crate::directory(root)?;
    let fd = unix::openat(
        &root,
        "directorysizes",
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let file = fs::File::from(fd);
    let mut out = std::collections::HashMap::new();
    if !file.metadata()?.is_file() {
        return Ok(out);
    }
    let mut data = String::new();
    file.take(2 * 1024 * 1024).read_to_string(&mut data)?;
    for line in data.lines() {
        let mut fields = line.split(' ');
        let (Some(size), Some(time), Some(name), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if size.len() > 18
            || time.len() > 14
            || !size.bytes().all(|b| b.is_ascii_digit())
            || !time.bytes().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        if let (Ok(size), Ok(time), Ok(name)) = (
            size.parse(),
            time.parse(),
            percent_encoding::percent_decode_str(name).decode_utf8(),
        ) && !name.contains('/')
        {
            out.insert(name.into_owned(), (size, time));
        }
    }
    Ok(out)
}
fn folder_bytes(dir: &OwnedFd, budget: &mut usize, depth: usize) -> crate::PlatformResult<u64> {
    if depth > 256 {
        return Err(conflict().into());
    }
    let mount = unix::statx(dir, "", AtFlags::EMPTY_PATH, unix::StatxFlags::MNT_ID)?.stx_mnt_id;
    let mut total = 0u64;
    for item in unix::Dir::read_from(dir)? {
        let item = item?;
        let name = OsStr::from_bytes(item.file_name().to_bytes());
        if crate::checked_name(name).is_err() {
            continue;
        }
        *budget = budget.checked_sub(1).ok_or_else(conflict)?;
        let stat = unix::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let kind = unix::FileType::from_raw_mode(stat.st_mode);
        if kind == unix::FileType::RegularFile {
            total = total.saturating_add(stat.st_size.max(0) as u64);
        }
        if kind == unix::FileType::Directory {
            let child = unix::openat(
                dir,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            let child_mount =
                unix::statx(&child, "", AtFlags::EMPTY_PATH, unix::StatxFlags::MNT_ID)?.stx_mnt_id;
            if child_mount != mount {
                return Err(conflict().into());
            }
            total = total.saturating_add(folder_bytes(&child, budget, depth + 1)?);
        }
    }
    Ok(total)
}
impl Bin {
    fn strays(&self) -> crate::PlatformResult<Vec<(PathBuf, String)>> {
        let mut out = vec![];
        for entry in unix::Dir::read_from(&self.info)? {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            let Some(stem) = name.as_bytes().strip_suffix(b".trashinfo") else {
                continue;
            };
            let data = OsStr::from_bytes(stem);
            if crate::checked_name(data).is_err()
                || !matches!(metadata(&self.files,data),Err(e) if e.kind()==io::ErrorKind::NotFound)
            {
                continue;
            }
            let m = metadata(&self.info, name)?;
            if m.is_dir() {
                continue;
            }
            let path = self.path.join("info").join(name);
            out.push((path.clone(), identifier(&path, &m)));
        }
        Ok(out)
    }
}
pub(super) fn strays() -> crate::PlatformResult<Vec<(PathBuf, String)>> {
    let mut out = vec![];
    for bin in bins()?.readable {
        out.extend(bin.strays()?);
    }
    Ok(out)
}
pub(super) fn clear_empty_size_cache(path: &Path, id: &str) -> crate::PlatformResult<()> {
    let Some(root_path) = path.parent() else {
        return Err(conflict().into());
    };
    let root = crate::directory(root_path)?;
    let files = subdir(&root, "files")?;
    for entry in unix::Dir::read_from(&files)? {
        if crate::checked_name(OsStr::from_bytes(entry?.file_name().to_bytes())).is_ok() {
            return Ok(());
        }
    }
    let name = OsStr::new("directorysizes");
    match metadata(&root, name) {
        Ok(meta) if meta.is_file() && identifier(path, &meta) == id => {
            unix::unlinkat(&root, name, AtFlags::empty())?;
            unix::fsync(&root)?;
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    Ok(())
}
pub(super) fn remove_stray(path: &Path, id: &str) -> crate::PlatformResult<()> {
    let root = path.parent().and_then(Path::parent).ok_or_else(conflict)?;
    let bin = Bin::open(root, &super::linux::data_home()?.join("Trash"))?;
    let leaf = path.file_name().ok_or_else(conflict)?;
    let name = OsStr::from_bytes(
        leaf.as_bytes()
            .strip_suffix(b".trashinfo")
            .ok_or_else(conflict)?,
    );
    if crate::checked_name(name).is_err()
        || !matches!(metadata(&bin.files,name), Err(e) if e.kind()==io::ErrorKind::NotFound)
        || identifier(path, &metadata(&bin.info, leaf)?) != id
    {
        return Err(conflict().into());
    }
    unix::unlinkat(&bin.info, leaf, AtFlags::empty())?;
    unix::fsync(&bin.info)?;
    Ok(())
}
pub struct PutBackPlan {
    row: Record,
    bin: Bin,
    base_dir: OwnedFd,
    base: PathBuf,
    missing: Vec<PathBuf>,
    pub original: PathBuf,
    pub destination: PathBuf,
    pub first_written: PathBuf,
}
pub struct PutBackFiles<'a> {
    pub source: &'a OwnedFd,
    pub name: &'a std::ffi::CStr,
    pub target: &'a OwnedFd,
    pub target_name: &'a std::ffi::CStr,
    pub verify: &'a dyn Fn() -> io::Result<()>,
    pub locations: &'a dyn Fn() -> io::Result<()>,
}
#[derive(Default)]
struct Parents(Vec<(OwnedFd, std::ffi::OsString, (u64, u64))>);
impl Drop for Parents {
    fn drop(&mut self) {
        for (dir, name, identity) in self.0.iter().rev() {
            if metadata(dir, name).is_ok_and(|m| (m.dev(), m.ino()) == *identity) {
                let _ = unix::unlinkat(dir, name, AtFlags::REMOVEDIR);
            }
        }
    }
}
pub fn prepare_put_back(id: &str, roots: &[PathBuf]) -> crate::PlatformResult<PutBackPlan> {
    let row = records()?
        .into_iter()
        .find(|s| s.details.item.id == id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Item no longer found in Trash."))?;
    let bin_path = row
        .path
        .parent()
        .and_then(Path::parent)
        .ok_or_else(conflict)?;
    let home_bin = super::linux::data_home()?.join("Trash");
    let bin = Bin::open(bin_path, &home_bin)?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(conflict)?;
    prepare_record(bin, row, roots, &home, &home_bin)
}
fn prepare_record(
    bin: Bin,
    row: Record,
    roots: &[PathBuf],
    home: &Path,
    home_bin: &Path,
) -> crate::PlatformResult<PutBackPlan> {
    let original = row.details.item.original_path.clone().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "The Trash record does not contain a usable original location.",
        )
    })?;
    let parent = original.parent().ok_or_else(conflict)?;
    let name = original.file_name().ok_or_else(conflict)?;
    let mut base = PathBuf::from("/");
    let mut missing = vec![];
    let mut next = base.clone();
    for part in parent.components() {
        let std::path::Component::Normal(part) = part else {
            continue;
        };
        next.push(part);
        if !missing.is_empty() {
            missing.push(next.clone());
            continue;
        }
        match fs::symlink_metadata(&next) {
            Ok(m) if m.is_dir() => base = next.clone(),
            Ok(m) if m.is_symlink() && m.uid() == 0 => {
                next = next.canonicalize()?;
                base = next.clone();
                crate::directory(&base)?;
            }
            Ok(_) => {
                return Err(crate::PlatformError::with_kind(
                    io::ErrorKind::InvalidInput,
                    "Its original folder is no longer an ordinary directory.",
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => missing.push(next.clone()),
            Err(e) => return Err(e.into()),
        }
    }
    let volume = (bin.path != home_bin)
        .then(|| bin.base.canonicalize())
        .transpose()?;
    if volume
        .as_ref()
        .is_some_and(|top| !original.starts_with(top) || !next.starts_with(top))
    {
        return Err(crate::PlatformError::with_kind(
            io::ErrorKind::InvalidData,
            "Its Trash record names a location outside the original drive.",
        ));
    }
    let inside = volume.as_ref().is_some_and(|v| base.starts_with(v))
        || home.canonicalize().is_ok_and(|v| base.starts_with(v))
        || roots.iter().any(|v| base.starts_with(v));
    if !missing.is_empty() && (missing.len() > 16 || !inside) {
        return Err(crate::PlatformError::with_kind(
            io::ErrorKind::InvalidInput,
            "The original parent cannot be recreated here.",
        ));
    }
    let dir = crate::directory(&base)?;
    let stem = Path::new(name).file_stem().unwrap_or(name).as_bytes();
    let ext = &name.as_bytes()[stem.len()..];
    let mut target = name.to_owned();
    if missing.is_empty() {
        for n in 0..10_000 {
            match metadata(&dir, &target) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(e),
                Ok(_) => {}
            }
            if n == 9999 {
                return Err(conflict().into());
            }
            let mut bytes = stem.to_owned();
            bytes.extend(if n == 0 {
                b" copy".to_vec()
            } else {
                format!(" copy {}", n + 1).into_bytes()
            });
            bytes.extend(ext);
            target = OsStr::from_bytes(&bytes).to_owned();
        }
    }
    let destination = next.join(target);
    let first = missing.first().unwrap_or(&destination).clone();
    Ok(PutBackPlan {
        row,
        bin,
        base_dir: dir,
        base,
        missing,
        original,
        destination,
        first_written: first,
    })
}
impl PutBackPlan {
    pub fn apply<T>(
        self,
        check: impl Fn(&Path) -> io::Result<()>,
        place: impl FnOnce(PutBackFiles<'_>) -> io::Result<(T, bool)>,
    ) -> crate::PlatformResult<(T, Vec<PathBuf>)> {
        let mut guard = Parents::default();
        let mut parent = rustix::io::dup(&self.base_dir)?;
        let verify_dir = |dir: &OwnedFd, path: &Path| -> io::Result<()> {
            let st = unix::fstat(dir)?;
            let named = fs::metadata(path)?;
            if (st.st_dev, st.st_ino) != (named.dev(), named.ino()) || path.canonicalize()? != path
            {
                return Err(conflict());
            }
            Ok(())
        };
        verify_dir(&parent, &self.base)?;
        let name = self.row.path.file_name().ok_or_else(conflict)?;
        if self.bin.record(name)?.details.item.id != self.row.details.item.id {
            return Err(conflict().into());
        }
        for path in &self.missing {
            check(path)?;
            verify_dir(&parent, path.parent().ok_or_else(conflict)?)?;
            let part = path.file_name().ok_or_else(conflict)?;
            unix::mkdirat(&parent, part, Mode::from_raw_mode(0o777))?;
            let opened = unix::openat(
                &parent,
                part,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            let st = unix::fstat(&opened)?;
            guard
                .0
                .push((parent, part.to_owned(), (st.st_dev, st.st_ino)));
            parent = opened;
        }
        let target = self.destination.file_name().ok_or_else(conflict)?;
        let locations = || {
            verify_dir(&parent, self.destination.parent().ok_or_else(conflict)?)?;
            if self
                .original
                .parent()
                .ok_or_else(conflict)?
                .canonicalize()?
                != self.destination.parent().ok_or_else(conflict)?
            {
                return Err(conflict());
            }
            check(&self.destination)?;
            verify_dir(&self.bin.files, &self.bin.path.join("files"))?;
            verify_dir(&self.bin.info, &self.bin.path.join("info"))
        };
        let verify = || {
            locations()?;
            if self.bin.record(name)?.details.item.id != self.row.details.item.id {
                return Err(conflict());
            }
            Ok(())
        };
        verify()?;
        let n = std::ffi::CString::new(name.as_bytes()).map_err(io::Error::other)?;
        let d = std::ffi::CString::new(target.as_bytes()).map_err(io::Error::other)?;
        let (result, removed) = place(PutBackFiles {
            source: &self.bin.files,
            name: &n,
            target: &parent,
            target_name: &d,
            verify: &verify,
            locations: &locations,
        })?;
        if removed && let Some(info) = &self.row.info {
            let name = info.file_name().ok_or_else(conflict)?;
            if let Ok(m) = metadata(&self.bin.info, name)
                && self
                    .row
                    .details
                    .item
                    .id
                    .starts_with(&format!("{}.", identifier(info, &m)))
            {
                // The content has landed; a leftover record is a stray and can
                // be removed by Empty Trash, even after a power interruption.
                let _ = unix::unlinkat(&self.bin.info, name, AtFlags::empty());
                let _ = unix::fsync(&self.bin.info);
            }
        }
        Ok((result, self.missing))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    fn place(plan: PutBackPlan) -> io::Result<PathBuf> {
        let target = plan.destination.clone();
        plan.apply(
            |_| Ok(()),
            |f| {
                (f.verify)()?;
                unix::renameat_with(
                    f.source,
                    f.name,
                    f.target,
                    f.target_name,
                    unix::RenameFlags::NOREPLACE,
                )?;
                Ok(((), true))
            },
        )?;
        Ok(target)
    }
    #[test]
    fn freedesktop_group_is_strict_and_accepts_other_file_managers() {
        let root = Path::new("/volume");
        let (path, date, problem) = parse(
            "# old host\r\n[Trash Info]\r\nPath=dir/A%20%25%20B.txt\r\nDeletionDate=20261201T12:30:45\r\n[Other]\r\nPath=else",
            root,
        );
        assert_eq!(problem, None);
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
    fn empty_trash_includes_payloads_and_stray_records_added_after_listing() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture
            .path()
            .join(format!(".Trash-{}", rustix::process::getuid().as_raw()));
        let files = path.join("files");
        let info = path.join("info");
        fs::create_dir_all(&files)?;
        fs::create_dir(&info)?;
        let bin = Bin::open(&path, &fixture.path().join("unrelated-home/Trash"))?;
        let mut listed = Vec::new();
        bin.entries(&mut listed)?;
        assert!(listed.is_empty());

        let new_file = files.join("trashed by another app");
        let cache = path.join("directorysizes");
        let stray = info.join("stray.trashinfo");
        fs::write(&new_file, b"disposable fixture")?;
        fs::write(&cache, b"new cache")?;
        fs::write(&stray, b"[Trash Info]\nPath=/orphan\n")?;
        let mut current = Vec::new();
        bin.entries(&mut current)?;
        let id = identifier(&stray, &fs::symlink_metadata(&stray)?);
        let result = purge_records(
            PurgeSelection::Empty,
            current,
            || Ok(vec![(stray.clone(), id)]),
            |_, _, _| true,
        )?;
        assert!(result.failed.is_empty(), "{:?}", result.failed);
        assert_eq!(result.removed.len(), 1);
        assert_eq!(result.stray_records_removed, 1);
        assert!(!new_file.exists() && !stray.exists() && !cache.exists());
        Ok(())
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
        assert_eq!(listed.details.item.name, "Original.txt");
        assert_eq!(listed.details.kind, TrashKind::File);
        assert_eq!(listed.details.trash, TrashSource::Home);
        assert!(listed.details.can_put_back);
        assert!(listed.details.deleted_at_iso.is_some());
        assert_eq!(
            listed.details.item.original_path.as_deref(),
            Some(target.as_path())
        );
        let plan = |r| prepare_record(Bin::open(&path, &path)?, r, &[], tmp.path(), &path);
        let initially_free = plan(listed)?;
        fs::write(&target, b"different occupant")?;
        assert_eq!(
            place(initially_free).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target)?, b"different occupant");
        assert_eq!(fs::read(files.join(item))?, b"original bytes");
        assert_eq!(
            plan(bin.record(item)?)?.destination,
            tmp.path().join("Original copy.txt")
        );
        fs::remove_file(&target)?;
        let old = plan(bin.record(item)?)?;
        fs::rename(&i, tmp.path().join("old-info"))?;
        fs::write(&i, &manifest)?;
        assert!(place(old).is_err());
        assert_eq!(place(plan(bin.record(item)?)?)?, target);
        assert_eq!(fs::read(&target)?, b"original bytes");
        assert!(!i.exists());
        fs::write(files.join(item), b"another item")?;
        fs::write(&i, "damaged record")?;
        let damaged = bin.record(item)?.details;
        assert!(!damaged.can_put_back);
        assert_eq!(
            damaged.put_back_note.as_deref(),
            Some("Its Trash record is damaged.")
        );
        assert_eq!(damaged.item.original_path, None);
        fs::remove_file(&i)?;
        symlink(tmp.path().join("old-info"), &i)?;
        assert!(bin.record(item)?.details.item.original_path.is_none());
        fs::remove_file(&i)?;
        let f = fs::File::create(&i)?;
        f.set_len(MAX_INFO + 1)?;
        assert!(bin.record(item)?.details.item.original_path.is_none());
        fs::remove_file(&i)?;
        unix::mknodat(
            unix::CWD,
            &i,
            unix::FileType::Fifo,
            Mode::RUSR | Mode::WUSR,
            0,
        )?;
        assert!(bin.record(item)?.details.item.original_path.is_none());
        fs::rename(&info, tmp.path().join("old-group"))?;
        symlink(tmp.path().join("old-group"), &info)?;
        assert!(Bin::open(&path, &path).is_err());
        Ok(())
    }
    #[test]
    fn trash_directory_bytes_use_cache_only_for_current_record_and_bound_real_files()
    -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("Trash");
        let tree = root.join("files/Project");
        fs::create_dir_all(tree.join("sub"))?;
        fs::create_dir(root.join("info"))?;
        fs::write(tree.join("sub/text"), b"12345")?;
        let info = root.join("info/Project.trashinfo");
        fs::write(&info, "[Trash Info]\nPath=/user/Project\n")?;
        symlink(&tree, tree.join("link"))?;
        let bin = Bin::open(&root, &root)?;
        let mut rows = vec![bin.record(OsStr::new("Project"))?];
        let time = fs::metadata(&info)?.mtime();
        fs::write(
            root.join("directorysizes"),
            format!("1234 {time} Project\n"),
        )?;
        measure_visible(&mut rows);
        assert_eq!(rows[0].details.item.size_bytes, Some(1234));
        fs::write(
            root.join("directorysizes"),
            format!("1234 {} Project\n", time - 1),
        )?;
        measure_visible(&mut rows);
        assert_eq!(rows[0].details.item.size_bytes, Some(5));
        assert!(folder_bytes(&crate::directory(&tree)?, &mut 1, 0).is_err());
        Ok(())
    }
}
