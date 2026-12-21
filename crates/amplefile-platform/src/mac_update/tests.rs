use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn config() -> Value {
    json!({
        "owner":"Test-Org","repo":"TestRepo","releaseType":"release","provider":"github",
        "updaterCacheDirName":"test-cache"
    })
}

fn feed(root: &std::path::Path) -> Feed {
    Feed::read(config().to_string().as_bytes(), root.to_path_buf()).unwrap()
}

fn manifest(data: &[u8]) -> Value {
    json!({
        "productName":PRODUCT, "version":"0.10.0", "platform":"darwin", "arch":"arm64",
        "runtime":"rust", "minimumSystemVersion":"14.0", "unsignedSmokeBuild":false,
        "feed":{"owner":"Test-Org", "repo":"TestRepo"},
        "artifacts":[
            {"name":format!("{PRODUCT}-0.10.0-mac-arm64.zip"),"bytes":data.len(),"sha256":format!("{:x}",Sha256::digest(data))},
            {"name":"installer.dmg","bytes":12,"sha256":"a".repeat(64)}
        ]
    })
}

fn choose(feed: &Feed, data: &[u8]) -> Release {
    let result = feed
        .select(manifest(data).to_string().as_bytes(), "0.9.20", "14.0.1")
        .unwrap();
    let Availability::Available(update) = result else {
        panic!("Missing offer")
    };
    update
}

#[test]
fn development_never_checks_or_contacts_the_release_server() {
    assert!(!enrolled());
    assert!(check().is_err());
}

#[test]
fn update_eligibility_uses_the_mount_even_if_the_app_is_not_writable() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let executable = root.path().join(PRODUCT);
    fs::write(&executable, b"fixture")?;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o555))?;
    assert!(!on_read_only_volume(&executable)?);
    fs::remove_file(&executable)?;
    assert!(on_read_only_volume(&executable).is_err());
    Ok(())
}

#[test]
#[ignore = "requires AMPLEFILE_TEST_READ_ONLY_VOLUME on a read-only mounted disk image"]
fn updater_detects_a_read_only_disk_image() -> io::Result<()> {
    let path = PathBuf::from(env::var_os("AMPLEFILE_TEST_READ_ONLY_VOLUME").unwrap());
    assert!(path.is_absolute());
    assert!(on_read_only_volume(&path)?);
    Ok(())
}

#[test]
fn rejects_redirectable_or_unsafe_config() {
    let home = tempfile::tempdir().unwrap();
    for (field, value) in [
        ("repo", ".."),
        ("owner", "user@example.org"),
        ("repo", "other/repository"),
        ("repo", "x?y"),
        ("updaterCacheDirName", "../other"),
        ("releaseType", "prerelease"),
        ("provider", "generic"),
        ("url", "https://example.org/"),
    ] {
        let mut conf = config();
        conf[field] = json!(value);
        assert!(Feed::read(conf.to_string().as_bytes(), home.path().to_owned()).is_err());
    }
}

#[test]
fn only_a_higher_stable_native_version_for_this_mac_is_offered() {
    let home = tempfile::tempdir().unwrap();
    let feed = feed(home.path());
    let data = manifest(&[99]).to_string();
    for version in ["0.10.0", "0.10.1", "1.0.0"] {
        assert_eq!(
            feed.select(data.as_bytes(), version, "14.0").unwrap(),
            Availability::Current
        );
    }
    assert_eq!(
        feed.select(data.as_bytes(), "0.9.0", "13.6.9").unwrap(),
        Availability::RequiresMac {
            version: "0.10.0".into(),
            minimum: "14.0".into()
        }
    );
    let offer = choose(&feed, &[99]);
    assert_eq!(offer.version(), "0.10.0");
    assert_eq!(
        offer.url,
        format!(
            "https://github.com/Test-Org/TestRepo/releases/download/v0.10.0/{PRODUCT}-0.10.0-mac-arm64.zip"
        )
    );
    let mut old = manifest(&[99]);
    old.as_object_mut().unwrap().remove("minimumSystemVersion");
    old.as_object_mut().unwrap().remove("runtime");
    assert_eq!(
        feed.select(old.to_string().as_bytes(), "0.10.0", "14.0")
            .unwrap(),
        Availability::Current
    );
    assert!(
        feed.select(old.to_string().as_bytes(), "0.9.0", "14.0")
            .is_err()
    );
}

#[test]
fn rejects_invalid_or_ambiguous_update_identity() {
    let home = tempfile::tempdir().unwrap();
    let feed = feed(home.path());
    for (key, value) in [
        ("/productName", json!("Other")),
        ("/version", json!("0.10.0-rc")),
        ("/feed/owner", json!("Unexpected")),
        ("/feed/repo", json!("Other")),
        ("/arch", json!("x64")),
        ("/platform", json!("linux")),
        ("/runtime", json!("unknown")),
        ("/unsignedSmokeBuild", json!(true)),
        ("/minimumSystemVersion", json!("14.a")),
        ("/artifacts/0/name", json!("../../untrusted.zip")),
        ("/artifacts/0/bytes", json!(0)),
        ("/artifacts/0/sha256", json!("bad")),
        ("/artifacts/1/name", json!("second.zip")),
    ] {
        let mut data = manifest(&[99]);
        *data.pointer_mut(key).unwrap() = value;
        assert!(
            feed.select(data.to_string().as_bytes(), "0.9.0", "14.0")
                .is_err(),
            "{key}"
        );
    }
    for v in [
        "0.3",
        "v1.2.3",
        "01.1.1",
        "1.2.3+build",
        "1.2.3.4",
        "-1.1.1",
        "1.2.+3",
        "0.0.0/../",
    ] {
        assert!(version_parts(v, false).is_err());
    }
}

fn payload(channel: &str, build: &str, path: &str, target: &str) -> Vec<u8> {
    let zip = Cursor::new(vec![]);
    let mut zip = ZipWriter::new(zip);
    let options = SimpleFileOptions::default();
    zip.start_file(format!("{PRODUCT}.app/Contents/Info.plist"), options)
        .unwrap();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
      <key>CFBundleIdentifier</key><string>{}</string>
      <key>CFBundleExecutable</key><string>{PRODUCT}</string>
      <key>CFBundleVersion</key><string>{build}</string>
      <key>CFBundleShortVersionString</key><string>0.10.0</string>
      <key>LSMinimumSystemVersion</key><string>14.0</string>
      <key>AmpleFileBuildChannel</key><string>{channel}</string>
      </dict></plist>"#,
        identity::PRODUCTION_APP_ID
    );
    zip.write_all(plist.as_bytes()).unwrap();
    zip.start_file(format!("{PRODUCT}.app/Contents/MacOS/{PRODUCT}"), options)
        .unwrap();
    zip.write_all(b"fixture only").unwrap();
    zip.add_symlink(path, target, options).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn checked_archive_is_private_and_is_not_installed_by_downloading() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let feed = feed(&home.path().join("A #B – 測試"));
    let bytes = payload(
        "distribution",
        "0.10.0",
        "AmpleFile.app/Contents/bin/amplefile",
        "../MacOS/amplefile-cli",
    );
    let mut progress = 0;
    let download = choose(&feed, &bytes)
        .receive(&bytes[..], |received| progress = received)
        .unwrap();
    assert_eq!(bytes.len() as u64, progress);
    assert_eq!("0.10.0", download.version());
    for current in ["0.10.0", "0.10.1", "1.0.0", "invalid"] {
        assert!(download.prepare_request(current).is_err());
    }
    let request = download.prepare_request("0.9.0").unwrap();
    assert!(download.prepare_request("0.9.0").is_err());
    let file = serde_json::from_slice::<Value>(&fs::read(&request).unwrap()).unwrap();
    let path = url::Url::parse(file["url"].as_str().unwrap())
        .unwrap()
        .to_file_path()
        .unwrap();
    assert_eq!(path.parent(), request.parent());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    archive::reclaim_interrupted(&feed.cache);
    assert!(request.is_file() && path.is_file());
    assert_eq!(
        fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o077,
        0
    );
    assert!(Installation::prepare(download).is_none());
    assert!(!request.exists() && !path.exists());
}

#[test]
fn restart_refuses_a_changed_file_or_an_existing_install_request() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let home = tempfile::tempdir().unwrap();
    let feed = feed(home.path());
    let payload = payload(
        "distribution",
        "0.10.0",
        "AmpleFile.app/Contents/bin/amplefile",
        "../MacOS/amplefile-cli",
    );
    for change in ["replace", "edit", "link", "request"] {
        let release = choose(&feed, &payload);
        let filename = release.archive.name.clone();
        let ready = release.receive(&payload[..], |_| {}).unwrap();
        let folder = fs::read_dir(&feed.cache)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let archive = folder.join(filename);
        let request = folder.join("update.json");
        assert!(!request.exists());
        match change {
            "replace" => {
                let other = folder.join("other.zip");
                fs::write(&other, &payload).unwrap();
                fs::set_permissions(&other, fs::Permissions::from_mode(0o400)).unwrap();
                fs::rename(other, &archive).unwrap();
            }
            "edit" => {
                fs::set_permissions(&archive, fs::Permissions::from_mode(0o600)).unwrap();
                fs::write(&archive, vec![0; payload.len()]).unwrap();
                fs::set_permissions(&archive, fs::Permissions::from_mode(0o400)).unwrap();
            }
            "link" => {
                let other = folder.join("other.zip");
                fs::rename(&archive, &other).unwrap();
                symlink(other, &archive).unwrap();
            }
            "request" => fs::write(&request, "keep").unwrap(),
            _ => unreachable!(),
        }
        assert!(ready.prepare_request("0.9.9").is_err(), "{change}");
        if change == "request" {
            assert_eq!(fs::read_to_string(request).unwrap(), "keep");
        } else {
            assert!(!request.exists());
        }
        drop(ready);
        assert!(!folder.exists());
    }
}

#[test]
fn interrupted_download_cleanup_leaves_other_caches_and_unrecognized_data_alone() {
    let cache = tempfile::tempdir().unwrap();
    for (name, extra, reclaim) in [
        ("native-download-dead", None, true),
        ("native-download-foreign", Some("keep"), false),
        ("pending", None, false),
    ] {
        let path = cache.path().join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join(".amplefile-download-v1"), b"").unwrap();
        fs::write(
            path.join(format!("{PRODUCT}-1.2.3-mac-arm64.zip")),
            b"partial",
        )
        .unwrap();
        if let Some(extra) = extra {
            fs::write(path.join(extra), b"keep").unwrap();
        }
        archive::reclaim_interrupted(cache.path());
        assert_eq!(!path.exists(), reclaim);
    }
}

#[test]
fn rejects_truncation_substitution_oversize_and_malformed_layouts_and_cleans_up() {
    let home = tempfile::tempdir().unwrap();
    let feed = feed(home.path());
    let cli = "AmpleFile.app/Contents/bin/amplefile";
    let good = payload("distribution", "0.10.0", cli, "../MacOS/amplefile-cli");
    let mut bad = good.clone();
    bad[0] ^= 1;
    for data in [&good[..good.len() - 1], &bad[..]] {
        assert!(choose(&feed, &good).receive(data, |_| {}).is_err());
    }
    assert!(
        choose(&feed, &good[..good.len() - 1])
            .receive(&good[..], |_| {})
            .is_err()
    );
    for bytes in [
        vec![99],
        payload("smoke", "0.10.0", cli, "../MacOS/amplefile-cli"),
        payload("distribution", "0.9.0", cli, "../MacOS/amplefile-cli"),
        payload(
            "distribution",
            "0.10.0",
            "Another.app/Contents/bin/alias",
            "binary",
        ),
        payload("distribution", "0.10.0", cli, "../../../../outside"),
        payload("distribution", "0.10.0", cli, "/tmp/other"),
        payload("distribution", "0.10.0", cli, "../MacOS/amplefile-engine"),
        payload(
            "distribution",
            "0.10.0",
            "AmpleFile.app/Contents/Other",
            "../MacOS/amplefile-cli",
        ),
        payload(
            "distribution",
            "0.10.0",
            "AmpleFile.app/Contents/Frameworks/Squirrel.framework/Versions/Current",
            "B",
        ),
    ] {
        assert!(choose(&feed, &bytes).receive(&bytes[..], |_| {}).is_err());
    }
    assert_eq!(fs::read_dir(&feed.cache).unwrap().count(), 0);
}

#[test]
#[ignore = "explicit public Mac feed check with a packager-generated config"]
fn public_mac_feed() {
    let config = fs::read(env::var_os("AMPLEFILE_TEST_MAC_CONFIG").unwrap()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let feed = Feed::read(&config, home.path().to_owned()).unwrap();
    let package: Value = serde_json::from_str(include_str!("../../../../package.json")).unwrap();
    assert_eq!(
        feed.check(package["version"].as_str().unwrap(), "14.0")
            .unwrap(),
        Availability::Current
    );
}
