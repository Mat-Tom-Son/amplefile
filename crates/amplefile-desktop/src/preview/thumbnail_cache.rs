//! The preview profile keeps successful thumbnails across tabs and launches.
use super::*;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, os::unix::fs::MetadataExt, sync::Mutex};

const LIMIT: usize = 512;
const IMAGE_LIMIT: usize = 128 * 1024;
static WRITING: Mutex<()> = Mutex::new(());

pub(super) fn thumbnail(profile: &Path, key: &Fingerprint) -> io::Result<Arc<Image>> {
    let source = open_file(key)?;
    let metadata = source.metadata()?;
    let path = cached_path(profile, &key.path, &metadata);
    if let Ok(disk) = File::open(&path) {
        let mut bytes = Vec::new();
        if disk
            .take((IMAGE_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() <= IMAGE_LIMIT
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return Ok(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
        }
    }
    let image = picture_file(source, key, 1, 160)?;
    if image.bytes.len() <= IMAGE_LIMIT {
        let _ = store(&path, &image.bytes);
    }
    Ok(image)
}

fn cached_path(profile: &Path, source: &Path, metadata: &fs::Metadata) -> PathBuf {
    let mut id = Sha256::new();
    id.update(b"amplefile-thumbnail-160-v1\0");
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

fn store(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _guard = WRITING
        .lock()
        .map_err(|_| io::Error::other("Thumbnail cache lock failed"))?;
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing thumbnail cache directory"))?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.persist(path)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().extension().is_some_and(|ext| ext == "png") && entry.file_type()?.is_file()
        {
            let old = entry.path();
            entries.push((old == path, entry.metadata()?.modified()?, old));
        }
    }
    let excess = entries.len().saturating_sub(LIMIT);
    if excess > 0 {
        entries.sort_unstable();
        for (_, _, old) in entries.into_iter().take(excess) {
            fs::remove_file(old)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_reuses_small_thumbnails_across_reads_and_bounds_eviction() -> io::Result<()> {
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
        assert_eq!(fs::read(&cached)?, wanted.bytes);
        for index in 0..LIMIT {
            fs::write(cached.with_file_name(format!("test-{index}.png")), b"old")?;
        }
        let old = cached.with_file_name("test-0.png");
        File::options()
            .write(true)
            .open(&old)?
            .set_times(fs::FileTimes::new().set_modified(SystemTime::UNIX_EPOCH))?;
        store(&cached, &wanted.bytes)?;
        assert_eq!(
            fs::read_dir(cached.parent().expect("cache directory"))?.count(),
            LIMIT
        );
        assert!(!old.exists());
        assert_eq!(thumbnail(profile.path(), &key)?.bytes, wanted.bytes);
        Ok(())
    }
}
