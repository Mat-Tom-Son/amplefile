//! Disk thumbnails are shared by the windows using the same preview profile.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Write,
    os::unix::fs::MetadataExt,
    sync::Mutex,
};

const CACHE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const IMAGE_LIMIT: usize = 128 * 1024;

#[derive(Default)]
struct CacheIndex {
    bytes: u64,
    by_path: HashMap<PathBuf, SystemTime>,
    by_use: BTreeMap<(SystemTime, PathBuf), u64>,
}

impl CacheIndex {
    fn read(directory: &Path) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let mut index = Self::default();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name();
            if name
                .to_str()
                .and_then(|name| name.strip_suffix(".png"))
                .is_some_and(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
                && entry.file_type()?.is_file()
            {
                match entry.metadata() {
                    Ok(meta) => index.record(entry.path(), meta.len(), meta.modified()?),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(index)
    }

    fn forget(&mut self, path: &Path) {
        if let Some(used) = self.by_path.remove(path)
            && let Some(bytes) = self.by_use.remove(&(used, path.to_owned()))
        {
            self.bytes -= bytes;
        }
    }

    fn record(&mut self, path: PathBuf, bytes: u64, used: SystemTime) {
        self.forget(&path);
        self.by_path.insert(path.clone(), used);
        self.by_use.insert((used, path), bytes);
        self.bytes += bytes;
    }

    fn trim(&mut self, budget: u64, now: SystemTime) -> io::Result<()> {
        while let Some(((used, path), _)) = self.by_use.first_key_value() {
            if self.bytes <= budget && now.duration_since(*used).unwrap_or_default() < MAX_AGE {
                break;
            }
            let path = path.clone();
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            self.forget(&path);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Cache(Mutex<Option<CacheIndex>>);

impl Cache {
    fn with_index<T>(
        &self,
        path: &Path,
        update: impl FnOnce(&mut CacheIndex) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut cache = self
            .0
            .lock()
            .map_err(|_| io::Error::other("Thumbnail cache lock failed"))?;
        if cache.is_none() {
            let dir = path
                .parent()
                .ok_or_else(|| io::Error::other("Missing thumbnail cache directory"))?;
            *cache = Some(CacheIndex::read(dir)?);
        }
        update(
            cache
                .as_mut()
                .ok_or_else(|| io::Error::other("Missing thumbnail index"))?,
        )
    }

    fn hit(&self, path: &Path) -> io::Result<Option<Arc<Image>>> {
        self.with_index(path, |index| {
            let now = SystemTime::now();
            index.trim(CACHE_BYTES, now)?;
            let file = match File::open(path) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    index.forget(path);
                    return Ok(None);
                }
                Err(error) => return Err(error),
            };
            let mut bytes = Vec::new();
            (&file)
                .take((IMAGE_LIMIT + 1) as u64)
                .read_to_end(&mut bytes)?;
            if bytes.len() > IMAGE_LIMIT || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Ok(None);
            }
            // Keep recency across launches without rewriting the image.
            let _ = file.set_times(fs::FileTimes::new().set_modified(now));
            index.record(path.to_owned(), bytes.len() as u64, now);
            Ok(Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes))))
        })
    }

    fn store(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.with_index(path, |index| {
            let dir = path
                .parent()
                .ok_or_else(|| io::Error::other("Missing thumbnail cache directory"))?;
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            file.write_all(bytes)?;
            file.persist(path)?;
            let now = SystemTime::now();
            index.record(path.to_owned(), bytes.len() as u64, now);
            index.trim(CACHE_BYTES, now)
        })
    }
}

fn cache_for(profile: &Path) -> Option<Arc<Cache>> {
    static CACHES: Mutex<BTreeMap<PathBuf, Arc<Cache>>> = Mutex::new(BTreeMap::new());
    Some(
        CACHES
            .lock()
            .ok()?
            .entry(profile.into())
            .or_default()
            .clone(),
    )
}

pub(super) fn thumbnail(profile: &Path, key: &Fingerprint) -> io::Result<Arc<Image>> {
    let source = open_file(key)?;
    let metadata = source.metadata()?;
    let path = cached_path(profile, &key.path, &metadata);
    let cache = cache_for(profile);
    if let Some(image) = cache
        .as_ref()
        .and_then(|cache| cache.hit(&path).ok().flatten())
    {
        return Ok(image);
    }
    let image = picture_file(source, key, 160)?;
    if image.bytes.len() <= IMAGE_LIMIT
        && let Some(cache) = cache
    {
        let _ = cache.store(&path, &image.bytes);
    }
    Ok(image)
}

fn cached_path(profile: &Path, source: &Path, metadata: &fs::Metadata) -> PathBuf {
    let mut id = Sha256::new();
    id.update(b"amplefile-thumbnail-160-v1\0");
    if ext(source) == "pdf" {
        id.update(b"hayro-0.9\0");
    }
    id.update(source.as_os_str().as_encoded_bytes());
    for value in [
        metadata.dev(),
        metadata.ino(),
        metadata.size(),
        metadata.mtime() as u64,
        metadata.mtime_nsec() as u64,
        metadata.ctime() as u64,
        metadata.ctime_nsec() as u64,
    ] {
        id.update(value.to_le_bytes());
    }
    profile
        .join("native-window/thumbnails")
        .join(format!("{:x}.png", id.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recent_hit_survives_byte_eviction_across_reopen_and_old_images_expire() -> io::Result<()> {
        let profile = tempfile::tempdir()?;
        let dir = profile.path();
        let paths = [1, 2, 3].map(|id| dir.join(format!("{id:064x}.png")));
        let bytes = b"\x89PNG\r\n\x1a\n";
        let now = SystemTime::now();
        for (i, path) in paths.iter().enumerate() {
            fs::write(path, bytes)?;
            let used = if i == 0 {
                now - MAX_AGE
            } else {
                now - Duration::from_secs((4 - i) as u64)
            };
            fs::OpenOptions::new()
                .write(true)
                .open(path)?
                .set_times(fs::FileTimes::new().set_modified(used))?;
        }
        let cache = Cache::default();
        assert!(cache.hit(&paths[1])?.is_some());
        assert!(!paths[0].exists());
        let mut reopened = CacheIndex::read(dir)?;
        reopened.trim(bytes.len() as u64, SystemTime::now())?;
        assert!(paths[1].exists());
        assert!(!paths[2].exists());
        assert_eq!(reopened.bytes, bytes.len() as u64);
        Ok(())
    }

    #[test]
    fn a_real_thumbnail_is_read_back_from_a_new_index() -> io::Result<()> {
        let profile = tempfile::tempdir()?;
        let path = profile.path().join("picture.png");
        image::RgbImage::from_pixel(700, 430, image::Rgb([90, 20, 126]))
            .save(&path)
            .map_err(invalid)?;
        let metadata = fs::metadata(&path)?;
        let key = Fingerprint {
            path: path.clone(),
            size: Some(metadata.len()),
            modified: metadata.modified().ok(),
        };
        let wanted = thumbnail(profile.path(), &key)?;
        let cached = cached_path(profile.path(), &path, &metadata);
        let image = Cache::default().hit(&cached)?.expect("cached image");
        assert_eq!(image.bytes, wanted.bytes);
        Ok(())
    }
}
