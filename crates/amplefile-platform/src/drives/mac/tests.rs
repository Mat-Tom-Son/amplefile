use super::*;
use MacVolumeMatch::*;
use std::os::unix::fs::symlink;

const OLD: &str = "/Volumes/Old";
const NEW: &str = "/Volumes/New";
const ID: &str = "1FB52DFC-251D-4BBB-9F56-D57000BABBC7";
const OTHER: &str = "8345D98C-2BE3-49A8-97A7-517A5402D370";

fn table(path: &str, uuid: &str, device: &str) -> MacMounts {
    let mut mounts = MacMounts {
        ready: true,
        ..Default::default()
    };
    mounts.observe(Path::new(path), Some((uuid, device)));
    mounts
}

fn resolve(mounts: &MacMounts, binding: &MacVolumeBinding, path: &str) -> MacVolumeMatch {
    mounts.resolve_with(binding, Path::new(path), |_, _| Ok(true))
}

#[test]
fn a_live_rename_and_a_saved_tab_have_different_device_requirements() {
    let rows = table(OLD, ID, "disk87s1");
    let binding = rows.binding(Path::new(OLD)).unwrap();
    let next = table(NEW, &ID.to_lowercase(), "disk87s1");
    assert_eq!(resolve(&rows, &binding, OLD), Here);
    assert_eq!(rows.at_original_root(&binding), Some(true));
    assert_eq!(next.at_original_root(&binding), Some(false));
    assert_eq!(
        rows.resolve_with(&binding, Path::new(OLD), |_, _| Err(
            io::ErrorKind::PermissionDenied
        )),
        Unavailable(io::ErrorKind::PermissionDenied)
    );
    assert_eq!(
        rows.resolve_with(&binding, Path::new(OLD), |_, _| Ok(false)),
        Unknown,
        "a watcher can arrive before the rename has reached the snapshot"
    );
    assert_eq!(resolve(&next, &binding, OLD), Moved(NEW.into()));
    assert_eq!(
        resolve(&next, &binding, "/Volumes/Old/写真/1"),
        Moved("/Volumes/New/写真/1".into())
    );
    assert_eq!(resolve(&next, &binding, "/Volumes/Older"), Gone);
    assert_eq!(resolve(&next, &binding, "/Volumes/Old/../New"), Gone);
    assert!(rows.binding(Path::new("/Volumes/Old/../New")).is_none());
    let remounted = table(NEW, ID, "disk88s1");
    assert_eq!(resolve(&remounted, &binding, OLD), Gone);
    let encoded = serde_json::to_string(&binding).unwrap();
    assert!(!encoded.contains(ID) && !encoded.contains("disk87s1"));
    let restored = serde_json::from_str(&encoded).unwrap();
    assert_eq!(resolve(&remounted, &restored, OLD), Moved(NEW.into()));
    let again = table(OLD, ID, "disk88s1").binding(Path::new(OLD)).unwrap();
    assert!(!binding.still_at(&again));
    assert!(restored.still_at(&again));
    assert!(!restored.still_at(&remounted.binding(Path::new(NEW)).unwrap()));
    assert!(
        !restored.still_at(
            &table(OLD, OTHER, "disk87s1")
                .binding(Path::new(OLD))
                .unwrap()
        )
    );
    assert_eq!(
        resolve(&table(OLD, OTHER, "disk87s1"), &restored, OLD),
        Gone
    );
    assert_eq!(
        next.resolve_with(&restored, Path::new(OLD), |_, _| Ok(false)),
        Gone
    );
}

#[test]
fn incomplete_or_duplicate_inventory_cannot_redirect_a_tab() {
    let rows = table(OLD, ID, "disk87s1");
    let binding = rows.binding(Path::new(OLD)).unwrap();
    let mut next = MacMounts::default();
    assert_eq!(next.resolve(&binding, Path::new(OLD)), Unknown);
    next.ready = true;
    assert_eq!(next.resolve(&binding, Path::new(OLD)), Gone);
    for uuid in ["", "00000000-0000-0000-0000-000000000000", "invalid"] {
        let incomplete = table(OLD, uuid, "disk87s1");
        assert_eq!(incomplete.at_original_root(&binding), None);
        assert!(incomplete.binding(Path::new(OLD)).is_none());
        assert_eq!(incomplete.resolve(&binding, Path::new(OLD)), Unknown);
    }
    next.observe(Path::new(OLD), None);
    next.observe(Path::new(NEW), Some((ID, "disk87s1")));
    assert_eq!(next.resolve(&binding, Path::new(OLD)), Unknown);
    next.observe(Path::new(OLD), Some((ID, "disk88s1")));
    assert!(next.binding(Path::new(NEW)).is_none());
    assert_eq!(next.resolve(&binding, Path::new(OLD)), Unknown);
}

#[test]
fn folders_must_be_real_descendants_of_the_verified_mount() -> crate::PlatformResult<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path();
    std::fs::create_dir_all(path.join("photos/child"))?;
    std::fs::write(path.join("photos/text"), b"file")?;
    symlink("photos", path.join("alias"))?;
    symlink("missing", path.join("broken"))?;
    let check =
        |relative: &str| real_descendant(crate::directory(path).unwrap(), Path::new(relative));
    assert_eq!(check(""), Ok(true));
    assert_eq!(check("photos/child"), Ok(true));
    assert_eq!(check("photos/deleted"), Err(io::ErrorKind::NotFound));
    assert_eq!(check("photos/text"), Err(io::ErrorKind::NotADirectory));
    for path in [
        "alias",
        "alias/child",
        "broken",
        "photos/text",
        "photos/..",
        "/",
    ] {
        assert_ne!(check(path), Ok(true), "{path}");
    }
    Ok(())
}

#[test]
fn an_attached_fixture_matches_the_open_mount_identity() -> crate::PlatformResult<()> {
    let Some(path) = std::env::var_os("AMPLEFILE_TEST_SECOND_VOLUME") else {
        return Ok(());
    };
    let path = PathBuf::from(path);
    // The Mac verification lane uses a private mount under /private/tmp.
    // Exercise the same file-descriptor identity check as a real tab, even
    // though this disk deliberately does not appear in the sidebar.
    let root = path.parent().expect("fixture folder on a second volume");
    let args = ["info", "-plist", root.to_str().unwrap()];
    let bytes = run("/usr/sbin/diskutil", &args)?;
    let info = plist::Value::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let field = |key: &str| info.as_dictionary().unwrap()[key].as_string().unwrap();
    assert_eq!(root, Path::new(field("MountPoint")));
    let mut binding = MacVolumeBinding {
        root: root.to_owned(),
        volume: fingerprint(field("VolumeUUID")).expect("fixture volume UUID"),
        device: Some(field("DeviceIdentifier").to_owned()),
    };
    let relative = path.strip_prefix(root).unwrap();
    assert_eq!(verify(&binding, relative), Ok(true));
    binding.volume[0] ^= 1;
    assert_eq!(verify(&binding, relative), Ok(false));

    if path.starts_with("/Volumes") {
        let (_, mounts) = mac_drives()?;
        let binding = mounts
            .binding(&path)
            .expect("fixture in the drive inventory");
        assert_eq!(mounts.resolve(&binding, &path), Here);
    }
    Ok(())
}
