//! KWallet stores native preview credentials in their own folder. The
//! released safe-storage entries are read only when importing old data.
use std::{io, time::Duration};
use zbus::blocking::{Proxy, connection::Builder};
use zeroize::Zeroizing;

const APPLICATION: &str = "AmpleFile";
const PREVIEW: &str = "AmpleFile Native Preview";
const PREVIEW_FOLDER: &str = "AmpleFile Native Preview Image Providers";
const INTERFACE: &str = "org.kde.KWallet";
const WALLETS: [(&str, &str); 3] = [
    ("org.kde.kwalletd6", "/modules/kwalletd6"),
    ("org.kde.kwalletd5", "/modules/kwalletd5"),
    ("org.kde.kwalletd", "/modules/kwalletd"),
];
const ENTRIES: [(&str, &str); 2] = [
    ("AmpleFile Keys", "AmpleFile Safe Storage"),
    ("Chromium Keys", "Chromium Safe Storage"),
];

pub(super) fn with_passwords<T>(
    mut decode: impl FnMut(&str) -> Option<T>,
) -> io::Result<Option<T>> {
    with_wallet(APPLICATION, |wallet, handle| {
        for (folder, key) in ENTRIES {
            let arguments = (handle, folder, key, APPLICATION);
            if wallet.call::<_, _, bool>("hasEntry", &arguments)? {
                let password =
                    Zeroizing::new(wallet.call::<_, _, String>("readPassword", &arguments)?);
                if !password.is_empty()
                    && let Some(result) = decode(&password)
                {
                    return Ok(Some(result));
                }
            }
        }
        Ok(None)
    })
}

pub(super) fn read(account: &str) -> io::Result<Option<Zeroizing<String>>> {
    with_wallet(PREVIEW, |wallet, handle| {
        let args = (handle, PREVIEW_FOLDER, account, PREVIEW);
        if wallet.call::<_, _, bool>("hasEntry", &args)? {
            wallet
                .call::<_, _, String>("readPassword", &args)
                .map(|key| Some(Some(Zeroizing::new(key))))
        } else {
            Ok(Some(None))
        }
    })?
    .ok_or_else(unavailable)
}

pub(super) fn write(account: &str, value: Option<&str>) -> io::Result<()> {
    let stored = with_wallet(PREVIEW, |wallet, handle| {
        let folder = (handle, PREVIEW_FOLDER, PREVIEW);
        let entry = (handle, PREVIEW_FOLDER, account, PREVIEW);
        if let Some(value) = value {
            if !wallet.call::<_, _, bool>("hasFolder", &folder)?
                && !wallet.call::<_, _, bool>("createFolder", &folder)?
                && !wallet.call::<_, _, bool>("hasFolder", &folder)?
            {
                return Ok(Some(false));
            }
            wallet
                .call::<_, _, i32>(
                    "writePassword",
                    &(handle, PREVIEW_FOLDER, account, value, PREVIEW),
                )
                .map(|status| Some(status == 0))
        } else if wallet.call::<_, _, bool>("hasEntry", &entry)? {
            wallet
                .call::<_, _, i32>("removeEntry", &entry)
                .map(|status| Some(status == 0))
        } else {
            Ok(Some(true))
        }
    })?;
    if stored == Some(true) {
        Ok(())
    } else {
        Err(unavailable())
    }
}

fn with_wallet<T>(
    application: &str,
    mut operation: impl FnMut(&Proxy<'_>, i32) -> zbus::Result<Option<T>>,
) -> io::Result<Option<T>> {
    #[cfg(test)]
    let builder = match std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR") {
        Some(_) => Builder::address(private_test_bus()),
        None => Builder::session(),
    };
    #[cfg(not(test))]
    let builder = Builder::session();
    let connection = builder
        .and_then(|builder| builder.method_timeout(Duration::from_secs(30)).build())
        .map_err(|_| unavailable())?;
    let bus = Proxy::new(
        &connection,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .map_err(|_| unavailable())?;
    let active: Vec<String> = bus.call("ListNames", &()).map_err(|_| unavailable())?;
    let activatable: Vec<String> = bus
        .call("ListActivatableNames", &())
        .map_err(|_| unavailable())?;
    let mut wallets = WALLETS;
    if let Some(preferred) = match std::env::var("KDE_SESSION_VERSION").as_deref() {
        Ok("6") => Some(0),
        Ok("5") => Some(1),
        Ok("3" | "4") => Some(2),
        _ => None,
    } {
        wallets.swap(0, preferred);
    }
    let mut failed = false;
    for (destination, path) in wallets {
        if !active
            .iter()
            .chain(&activatable)
            .any(|name| name == destination)
        {
            continue;
        }
        let result = Proxy::new(&connection, destination, path, INTERFACE)
            .and_then(|wallet| visit_wallet(&wallet, application, &mut operation));
        match result {
            Ok(Some(result)) => return Ok(Some(result)),
            Ok(None) => {}
            Err(_) => failed = true,
        }
    }
    if failed { Err(unavailable()) } else { Ok(None) }
}

fn unavailable() -> io::Error {
    io::Error::other("Unlock AmpleFile’s desktop wallet and try again.")
}

fn visit_wallet<T>(
    wallet: &Proxy<'_>,
    application: &str,
    operation: &mut impl FnMut(&Proxy<'_>, i32) -> zbus::Result<Option<T>>,
) -> zbus::Result<Option<T>> {
    if !wallet.call::<_, _, bool>("isEnabled", &())? {
        return Ok(None);
    }
    let name: String = wallet.call("networkWallet", &())?;
    if name.is_empty() {
        return Ok(None);
    }
    let handle: i32 = wallet.call("open", &(&name, 0_i64, application))?;
    if handle < 0 {
        return Ok(None);
    }
    let result = operation(wallet, handle);
    let _: zbus::Result<i32> = wallet.call("close", &(handle, false, application));
    result
}

#[cfg(test)]
pub(super) fn private_test_bus() -> zbus::Address {
    use std::{
        env, fs,
        os::unix::fs::{FileTypeExt, MetadataExt},
        path::PathBuf,
    };
    use zbus::address::transport::{Transport, UnixSocket};

    let scratch = PathBuf::from(
        env::var_os("AMPLEFILE_KEYRING_TEST_DIR").expect("Set the private test directory."),
    );
    let scratch = scratch
        .canonicalize()
        .expect("Open the private test directory.");
    let meta = fs::metadata(&scratch).expect("Inspect the private test directory.");
    assert!(
        scratch.file_name().is_some_and(|name| name
            .to_string_lossy()
            .starts_with("amplefile-image-keyring-"))
            && meta.is_dir()
            && meta.uid() == rustix::process::geteuid().as_raw()
            && meta.mode() & 0o077 == 0,
        "Expected the keyring driver's private temporary directory."
    );
    let home = PathBuf::from(env::var_os("HOME").expect("Set the fixture HOME."));
    assert_eq!(
        home.canonicalize().expect("Open fixture HOME."),
        scratch.join("home")
    );
    let address: zbus::Address = env::var("DBUS_SESSION_BUS_ADDRESS")
        .expect("Start the private test bus.")
        .parse()
        .expect("Parse the private test bus address.");
    let Transport::Unix(unix) = address.transport() else {
        panic!("Expected the keyring driver's private Unix socket.");
    };
    let UnixSocket::File(socket) = unix.path() else {
        panic!("Expected a filesystem socket in the keyring driver's directory.");
    };
    let socket = std::path::absolute(socket).expect("Resolve the fixture socket.");
    assert_eq!(socket, scratch.join("session"));
    assert!(
        fs::symlink_metadata(&socket).is_ok_and(|meta| meta.file_type().is_socket()),
        "The keyring driver's socket must exist."
    );
    address
}

#[cfg(test)]
pub(super) fn seed_test_wallet() -> zbus::Result<()> {
    assert_eq!(
        std::env::var("AMPLEFILE_PRIVATE_KEYRING_TEST").as_deref(),
        Ok("disposable-test")
    );
    assert_eq!(
        std::env::var("AMPLEFILE_TEST_RELEASED_KWALLET").as_deref(),
        Ok("kwallet6")
    );
    let connection = Builder::address(private_test_bus())?
        .method_timeout(Duration::from_secs(5))
        .build()?;
    let wallet = Proxy::new(
        &connection,
        "org.kde.kwalletd6",
        "/modules/kwalletd6",
        INTERFACE,
    )?;
    let name: String = wallet.call("networkWallet", &())?;
    let handle: i32 = wallet.call("open", &(&name, 0_i64, APPLICATION))?;
    assert!(handle >= 0, "Failed to open the private KWallet.");
    let result = (|| {
        let created: bool =
            wallet.call("createFolder", &(handle, "AmpleFile Keys", APPLICATION))?;
        assert!(created);
        let wrote: i32 = wallet.call(
            "writePassword",
            &(
                handle,
                "AmpleFile Keys",
                "AmpleFile Safe Storage",
                "AAECAwQFBgcICQoLDA0ODw==",
                APPLICATION,
            ),
        )?;
        assert_eq!(wrote, 0);
        Ok(())
    })();
    let _: zbus::Result<i32> = wallet.call("close", &(handle, false, APPLICATION));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        process::Command,
        sync::{Arc, Mutex, mpsc},
    };

    type ReadGate = (mpsc::Sender<()>, mpsc::Receiver<()>);

    struct FixtureWallet {
        chromium_entry: bool,
        preview: Option<std::collections::HashMap<String, String>>,
        read_gate: Arc<Mutex<Option<ReadGate>>>,
    }

    #[zbus::interface(name = "org.kde.KWallet")]
    impl FixtureWallet {
        #[zbus(name = "isEnabled")]
        fn is_enabled(&self) -> bool {
            true
        }

        #[zbus(name = "networkWallet")]
        fn network_wallet(&self) -> &str {
            "test-wallet"
        }

        #[zbus(name = "open")]
        fn open(&self, name: &str, window: i64, application: &str) -> i32 {
            if name == "test-wallet" && window == 0 && matches!(application, APPLICATION | PREVIEW)
            {
                42
            } else {
                -1
            }
        }

        #[zbus(name = "hasEntry")]
        fn has_entry(&self, handle: i32, folder: &str, key: &str, application: &str) -> bool {
            (handle, application) == (42, APPLICATION) && ENTRIES.contains(&(folder, key))
                || self.has_folder(handle, folder, application)
                    && self
                        .preview
                        .as_ref()
                        .is_some_and(|entries| entries.contains_key(key))
        }

        #[zbus(name = "readPassword")]
        fn read_password(&self, handle: i32, folder: &str, key: &str, application: &str) -> String {
            if !self.has_entry(handle, folder, key, application) {
                return String::new();
            }
            if application == PREVIEW {
                if let Some((entered, resume)) = self.read_gate.lock().unwrap().take() {
                    entered.send(()).unwrap();
                    resume.recv_timeout(Duration::from_secs(10)).unwrap();
                }
                return self
                    .preview
                    .as_ref()
                    .and_then(|entries| entries.get(key))
                    .cloned()
                    .unwrap_or_default();
            }
            if (folder == "Chromium Keys") == self.chromium_entry {
                "AAECAwQFBgcICQoLDA0ODw==".to_owned()
            } else {
                "different-fixture-password".to_owned()
            }
        }

        #[zbus(name = "hasFolder")]
        fn has_folder(&self, handle: i32, folder: &str, application: &str) -> bool {
            (handle, folder, application) == (42, PREVIEW_FOLDER, PREVIEW) && self.preview.is_some()
        }

        #[zbus(name = "createFolder")]
        fn create_folder(&mut self, handle: i32, folder: &str, application: &str) -> bool {
            assert_eq!((handle, folder, application), (42, PREVIEW_FOLDER, PREVIEW));
            self.preview = Some(Default::default());
            true
        }

        #[zbus(name = "writePassword")]
        fn write_password(
            &mut self,
            handle: i32,
            folder: &str,
            key: &str,
            value: &str,
            application: &str,
        ) -> i32 {
            assert!(self.has_folder(handle, folder, application));
            self.preview
                .as_mut()
                .unwrap()
                .insert(key.into(), value.into());
            0
        }

        #[zbus(name = "removeEntry")]
        fn remove_entry(&mut self, handle: i32, folder: &str, key: &str, application: &str) -> i32 {
            assert!(self.has_folder(handle, folder, application));
            self.preview.as_mut().unwrap().remove(key);
            0
        }

        #[zbus(name = "close")]
        fn close(&self, _handle: i32, _force: bool, _application: &str) -> i32 {
            0
        }
    }

    #[test]
    fn kwallet_dbus_uses_the_documented_contract_for_all_versions() -> io::Result<()> {
        let scratch = tempfile::Builder::new()
            .prefix("amplefile-image-keyring-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let home = scratch.path().join("home");
        fs::create_dir(&home)?;
        // Only the fixture below can claim a wallet name on this bus.
        let config = scratch.path().join("session.conf");
        let socket = scratch.path().join("session");
        fs::write(
            &config,
            format!(
                r#"<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>"#,
                socket.display()
            ),
        )?;
        for (index, _) in WALLETS.iter().enumerate() {
            let state = scratch.path().join(format!("copy-{index}"));
            fs::create_dir(&state)?;
            let result = Command::new("dbus-run-session")
                .current_dir(scratch.path())
                .arg(format!("--config-file={}", config.display()))
                .arg("--")
                .arg(std::env::current_exe()?)
                .args([
                    "--exact",
                    "image_keyring::kwallet::tests::private_wallet_bus",
                    "--ignored",
                ])
                .env("HOME", &home)
                .env("XDG_CONFIG_HOME", scratch.path().join("config"))
                .env("XDG_DATA_HOME", scratch.path().join("data"))
                .env("AMPLEFILE_KEYRING_TEST_DIR", scratch.path())
                .env("AMPLEFILE_TEST_MISSING_LIBSECRET", "1")
                .env("AMPLEFILE_IMPORT_RELEASED_IMAGE_KEYS", &state)
                .env("AMPLEFILE_TEST_KWALLET_INDEX", index.to_string())
                .output()?;
            assert!(
                result.status.success(),
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
        }
        Ok(())
    }

    #[test]
    #[ignore = "started by kwallet_dbus_uses_the_documented_contract_for_all_versions"]
    fn private_wallet_bus() {
        let address = private_test_bus();
        let scratch = PathBuf::from(std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR").unwrap());
        let index: usize = std::env::var("AMPLEFILE_TEST_KWALLET_INDEX")
            .unwrap()
            .parse()
            .unwrap();
        let (name, path) = WALLETS[index];
        let state = scratch.join(format!("copy-{index}"));
        let secure = state.join("secure-settings");
        fs::create_dir_all(&secure).unwrap();
        let mut record = b"v11".to_vec();
        record.extend(
            STANDARD
                .decode("qrII1QUL1KBY/ZFVIcD14CbCyujzHJW9WEF9J+17MZg=")
                .unwrap(),
        );
        fs::write(secure.join("google.bin"), record).unwrap();
        let read_gate = Arc::new(Mutex::new(None));
        let service = Builder::address(address)
            .unwrap()
            .name(name)
            .unwrap()
            .serve_at(
                path,
                FixtureWallet {
                    chromium_entry: index != 0,
                    preview: None,
                    read_gate: read_gate.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let engine =
            crate::Engine::open_with_programs(&state, std::collections::HashMap::new()).unwrap();
        let recovered = engine.key_for_picture("google").unwrap().unwrap();
        assert_eq!(recovered.as_str(), "af-synthetic-release-key", "{name}");
        let mut corrupt = b"v11".to_vec();
        corrupt.extend_from_slice(&[0; 16]);
        let corrupted_record = secure.join("openai.bin");
        fs::write(&corrupted_record, corrupt).unwrap();
        let settings = engine.image_settings().unwrap();
        assert_eq!(settings["providers"][1]["id"], "openai");
        assert_eq!(settings["providers"][1]["requiresReentry"], true, "{name}");
        assert!(!corrupted_record.exists(), "{name}");
        assert_eq!(
            super::super::native::read("missing-library-fixture")
                .unwrap_err()
                .to_string(),
            "Install the desktop Secret Service library to save provider keys."
        );
        assert!(matches!(
            super::super::slot(&state, "google").unwrap(),
            Some(super::super::Slot::KWallet)
        ));
        engine
            .set_image_provider_key("openai", Some("preview-only-fixture-key"))
            .unwrap();
        engine.shutdown();
        drop(engine);

        // Reopen the same state with no Secret Service or in-memory credentials.
        let engine =
            crate::Engine::open_with_programs(&state, std::collections::HashMap::new()).unwrap();
        let (entered, reading) = mpsc::channel();
        let (resume, blocked) = mpsc::channel();
        *read_gate.lock().unwrap() = Some((entered, blocked));
        let key_engine = engine.clone();
        let key_read = std::thread::spawn(move || key_engine.key_for_picture("openai"));
        reading.recv_timeout(Duration::from_secs(5)).unwrap();
        let settings_engine = engine.clone();
        let (status, completed) = mpsc::channel();
        let settings = std::thread::spawn(move || status.send(settings_engine.image_settings()));
        let while_reading = completed.recv_timeout(Duration::from_secs(3));
        resume.send(()).unwrap();
        let key = key_read.join().unwrap().unwrap().unwrap();
        crate::image_provider::tests::picture_with_wallet_key(&key, "preview-only-fixture-key");
        settings.join().unwrap().ok();
        let while_reading = while_reading
            .expect("a wallet read blocked image settings")
            .unwrap();
        assert!(
            while_reading["providers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| { row["id"] == "openai" && row["configured"] == true })
        );
        assert_eq!(
            engine.key_for_picture("google").unwrap().unwrap().as_str(),
            "af-synthetic-release-key"
        );
        let revision = while_reading["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "openai")
            .unwrap()["revision"]
            .as_str()
            .unwrap();
        assert!(
            engine
                .change_image_provider_key("openai", Some("updated-fixture-key"), Some(revision),)
                .unwrap()
        );
        assert!(
            !engine
                .change_image_provider_key("openai", None, Some(revision))
                .unwrap()
        );
        assert_eq!(
            engine.key_for_picture("openai").unwrap().unwrap().as_str(),
            "updated-fixture-key"
        );
        engine.set_image_provider_key("google", None).unwrap();
        assert!(engine.key_for_picture("google").unwrap().is_none());
        assert_eq!(
            read(
                &super::super::record(&state, "google")
                    .unwrap()
                    .unwrap()
                    .account
            )
            .unwrap(),
            None
        );
        assert!(
            with_passwords(|key| (key == "AAECAwQFBgcICQoLDA0ODw==").then_some(()))
                .unwrap()
                .is_some()
        );
        assert!(
            !engine
                .image_settings()
                .unwrap()
                .to_string()
                .contains("updated-fixture-key")
        );
        engine.shutdown();
        service.release_name(name).unwrap();
    }
}
