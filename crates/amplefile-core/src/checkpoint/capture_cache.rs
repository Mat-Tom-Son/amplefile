//! Full captures can reuse content hashes on volumes with precise, kernel-kept
//! change times. Restore and destructive operations always verify the bytes.
use super::*;
use std::collections::BTreeMap;

const NAME: &str = "native-capture-cache.json";
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
const RACY_WINDOW_NS: i128 = 1_000_000_000;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct FileIdentity {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<&Metadata> for FileIdentity {
    fn from(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

impl FileIdentity {
    fn old_enough(self, started: i128) -> bool {
        [self.modified, self.changed]
            .into_iter()
            .all(|(seconds, nanoseconds)| {
                i128::from(seconds) * 1_000_000_000 + i128::from(nanoseconds)
                    < started - RACY_WINDOW_NS
            })
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct CacheEntry {
    source: FileIdentity,
    blob: FileIdentity,
    sha256: String,
}

#[derive(Default, Deserialize, Eq, PartialEq, Serialize)]
struct CacheFile {
    version: u8,
    files: BTreeMap<String, CacheEntry>,
}

pub(super) struct Cache {
    previous: CacheFile,
    captured: CacheFile,
    started: i128,
    real_root: PathBuf,
}

impl Cache {
    pub(super) fn open(scope: &Scope, history: &OwnedFd, started: SystemTime) -> Option<Self> {
        if !trusted_volume(&scope.root) || !trusted_volume(history) {
            return None;
        }
        let real_root = scope.path.canonicalize().ok()?;
        if file_provider_path(&real_root) {
            return None;
        }
        let started = i128::try_from(
            started
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()?
                .as_nanos(),
        )
        .ok()?;
        let previous = json_at::<CacheFile>(history, NAME, MAX_CACHE_BYTES)
            .ok()
            .filter(|cache| cache.version == 1)
            .unwrap_or_default();
        Some(Self {
            previous,
            captured: CacheFile {
                version: 1,
                files: BTreeMap::new(),
            },
            started,
            real_root,
        })
    }

    pub(super) fn capture(
        &mut self,
        scope: &Scope,
        history: &OwnedFd,
        dir: &OwnedFd,
        name: &str,
        path: &str,
    ) -> crate::CoreResult<RecordedFile> {
        let source = file_at(dir, name)?;
        let metadata = source.metadata()?;
        let identity = FileIdentity::from(&metadata);
        let trusted = identity.old_enough(self.started)
            && !file_provider_path(&self.real_root.join(path))
            && crate::portable::same_mount(&scope.root, &source).unwrap_or(false);
        if let Some(entry) = trusted.then(|| self.previous.files.get(path)).flatten()
            && identity == entry.source
            && object(history, &entry.sha256)
                .and_then(|blob| blob.metadata().map_err(Into::into))
                .is_ok_and(|blob| entry.blob == FileIdentity::from(&blob))
            && same(&metadata, &file_at(dir, name)?.metadata()?)
        {
            self.captured.files.insert(path.to_owned(), entry.clone());
            return Ok(RecordedFile {
                path: path.into(),
                hash_sha256: entry.sha256.clone(),
                size_bytes: identity.size,
                modified_at: date(metadata.modified()?),
            });
        }

        let (record, _) = capture_open_file(history, dir, name, path, source, metadata)?;
        if trusted
            && let Ok(blob) = object(history, &record.hash_sha256)
                .and_then(|blob| blob.metadata().map_err(Into::into))
        {
            self.captured.files.insert(
                path.to_owned(),
                CacheEntry {
                    source: identity,
                    blob: FileIdentity::from(&blob),
                    sha256: record.hash_sha256.clone(),
                },
            );
        }
        Ok(record)
    }

    pub(super) fn save(self, history: &OwnedFd) {
        if self.previous != self.captured
            && (!self.previous.files.is_empty() || !self.captured.files.is_empty())
        {
            let _ = atomic_json(history, NAME, &self.captured, true);
        }
    }
}

fn file_provider_path(path: &Path) -> bool {
    let mut library = false;
    for part in path.components() {
        let name = part.as_os_str();
        if library && matches!(name.to_str(), Some("CloudStorage" | "Mobile Documents")) {
            return true;
        }
        library = name == "Library";
    }
    false
}

fn trusted_volume(dir: &OwnedFd) -> bool {
    let Ok(volume) = fs::fstatfs(dir) else {
        return false;
    };
    #[cfg(target_os = "linux")]
    {
        // Linux UAPI magic numbers for ext4, Btrfs, XFS, and tmpfs.
        matches!(
            volume.f_type as u32,
            0xef53 | 0x9123_683e | 0x5846_5342 | 0x0102_1994
        )
    }
    #[cfg(target_os = "macos")]
    {
        volume
            .f_fstypename
            .iter()
            .copied()
            .take_while(|byte| *byte != 0)
            .map(|byte| byte as u8)
            .eq(b"apfs".iter().copied())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use rustix::fs::inotify::{self, CreateFlags, WatchFlags};

    #[test]
    fn second_full_capture_reads_no_bytes_and_changed_objects_are_verified() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("Project");
        let state = temp.path().join("profile");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        let source = root.join("note.txt");
        std::fs::write(&source, b"original bytes")?;
        std::thread::sleep(std::time::Duration::from_millis(1100));

        let watch = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        let source_watch = inotify::add_watch(&watch, &source, WatchFlags::ACCESS)?;
        let mut events = [std::mem::MaybeUninit::uninit(); 512];
        let mut reader = inotify::Reader::new(&watch, &mut events);
        save_checkpoint(&state, &folder, Some("First"))?;
        assert_eq!(reader.next()?.wd(), source_watch);
        while reader.next().is_ok() {}

        let version = list_file_versions(&state, &folder, Path::new("note.txt"))?.remove(0);
        let hash = &version.hash_sha256;
        let blob = state
            .join("state/connected-folders")
            .join(state_key(&folder.root))
            .join("history/objects")
            .join(&hash[..2])
            .join(&hash[2..]);
        inotify::add_watch(&watch, &blob, WatchFlags::ACCESS)?;
        save_checkpoint(&state, &folder, Some("Second"))?;
        assert!(matches!(reader.next(), Err(rustix::io::Errno::WOULDBLOCK)));

        std::fs::write(&blob, b"damaged object")?;
        assert!(read_file_version(&state, &folder, Path::new("note.txt"), hash).is_err());
        while reader.next().is_ok() {}
        save_checkpoint(&state, &folder, Some("Repair"))?;
        assert_eq!(reader.next()?.wd(), source_watch);
        let mut restored = read_file_version(&state, &folder, Path::new("note.txt"), hash)?;
        let mut bytes = Vec::new();
        restored.read_to_end(&mut bytes)?;
        assert_eq!(bytes, b"original bytes");

        let modified = std::fs::metadata(&source)?.modified()?;
        std::fs::write(&source, b"rewritten note")?;
        File::open(&source)?.set_modified(modified)?;
        save_checkpoint(&state, &folder, Some("Rewrite"))?;
        assert_eq!(
            list_file_versions(&state, &folder, Path::new("note.txt"))?.len(),
            2
        );
        Ok(())
    }
}
