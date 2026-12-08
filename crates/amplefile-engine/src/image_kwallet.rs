//! Electron's Linux v11 provider can read KWallet on KDE. Use that same
//! read-only D-Bus contract for the two known AmpleFile safe-storage entries.
use std::{io, time::Duration};
use zbus::blocking::{Proxy, connection::Builder};
use zeroize::Zeroizing;

const APPLICATION: &str = "AmpleFile";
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
    let connection = Builder::session()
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
            .and_then(|wallet| visit_wallet(&wallet, &mut decode));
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
    decode: &mut impl FnMut(&str) -> Option<T>,
) -> zbus::Result<Option<T>> {
    if !wallet.call::<_, _, bool>("isEnabled", &())? {
        return Ok(None);
    }
    let name: String = wallet.call("networkWallet", &())?;
    if name.is_empty() {
        return Ok(None);
    }
    let handle: i32 = wallet.call("open", &(&name, 0_i64, APPLICATION))?;
    if handle < 0 {
        return Ok(None);
    }
    let result = (|| {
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
    })();
    // Release our handle without forcing the wallet closed for other apps.
    let _: zbus::Result<i32> = wallet.call("close", &(handle, false, APPLICATION));
    result
}

#[cfg(test)]
pub(super) fn private_test_bus() -> zbus::Address {
    use std::{env, fs, os::unix::fs::{FileTypeExt, MetadataExt}, path::PathBuf};
    use zbus::address::transport::{Transport, UnixSocket};

    let scratch = PathBuf::from(env::var_os("AMPLEFILE_KEYRING_TEST_DIR").expect("Set the private test directory."));
    let scratch = scratch.canonicalize().expect("Open the private test directory.");
    let meta = fs::metadata(&scratch).expect("Inspect the private test directory.");
    assert!(scratch.file_name().is_some_and(|name| name.to_string_lossy().starts_with("amplefile-image-keyring-"))
        && meta.is_dir() && meta.uid() == rustix::process::geteuid().as_raw()
        && meta.mode() & 0o077 == 0, "Expected the keyring driver's private temporary directory.");
    let home = PathBuf::from(env::var_os("HOME").expect("Set the fixture HOME."));
    assert_eq!(home.canonicalize().expect("Open fixture HOME."), scratch.join("home"));
    let address: zbus::Address = env::var("DBUS_SESSION_BUS_ADDRESS").expect("Start the private test bus.")
        .parse().expect("Parse the private test bus address.");
    let Transport::Unix(unix) = address.transport() else {
        panic!("Expected the keyring driver's private Unix socket.");
    };
    let UnixSocket::File(socket) = unix.path() else {
        panic!("Expected a filesystem socket in the keyring driver's directory.");
    };
    assert_eq!(socket, &scratch.join("session"));
    assert!(fs::symlink_metadata(socket).is_ok_and(|meta| meta.file_type().is_socket()), "The keyring driver's socket must exist.");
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
    use std::{
        fs,
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    struct FixtureWallet {
        closed: Arc<AtomicUsize>,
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
            assert_eq!((name, window, application), ("test-wallet", 0, "AmpleFile"));
            42
        }

        #[zbus(name = "hasEntry")]
        fn has_entry(&self, handle: i32, folder: &str, key: &str, application: &str) -> bool {
            assert_eq!((handle, application), (42, "AmpleFile"));
            matches!(
                (folder, key),
                ("AmpleFile Keys", "AmpleFile Safe Storage")
                    | ("Chromium Keys", "Chromium Safe Storage")
            )
        }

        #[zbus(name = "readPassword")]
        fn read_password(&self, handle: i32, folder: &str, key: &str, application: &str) -> String {
            assert!(self.has_entry(handle, folder, key, application));
            if folder == "AmpleFile Keys" {
                "different-fixture-password".to_owned()
            } else {
                "matched-fixture-password".to_owned()
            }
        }

        #[zbus(name = "close")]
        fn close(&self, handle: i32, force: bool, application: &str) -> i32 {
            assert_eq!((handle, force, application), (42, false, "AmpleFile"));
            self.closed.fetch_add(1, Ordering::SeqCst);
            0
        }
    }

    #[test]
    fn kwallet_dbus_uses_the_documented_contract_for_all_versions() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        // Only the fixture below can claim a wallet name on this bus.
        let config = scratch.path().join("session.conf");
        fs::write(
            &config,
            r#"<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>"#,
        )?;
        let result = Command::new("dbus-run-session")
            .arg(format!("--config-file={}", config.display()))
            .arg("--")
            .arg(std::env::current_exe()?)
            .args([
                "--exact",
                "image_keyring::kwallet::tests::private_wallet_bus",
                "--ignored",
            ])
            .env("HOME", scratch.path())
            .env("XDG_CONFIG_HOME", scratch.path().join("config"))
            .env("XDG_DATA_HOME", scratch.path().join("data"))
            .env("AMPLEFILE_PRIVATE_KWALLET_TEST", "disposable")
            .output()?;
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(())
    }

    #[test]
    #[ignore = "started by kwallet_dbus_uses_the_documented_contract_for_all_versions"]
    fn private_wallet_bus() {
        assert_eq!(
            std::env::var("AMPLEFILE_PRIVATE_KWALLET_TEST").as_deref(),
            Ok("disposable")
        );
        for (name, path) in WALLETS {
            let closed = Arc::new(AtomicUsize::new(0));
            let service = Builder::session()
                .unwrap()
                .name(name)
                .unwrap()
                .serve_at(
                    path,
                    FixtureWallet {
                        closed: closed.clone(),
                    },
                )
                .unwrap()
                .build()
                .unwrap();
            let mut tried = 0;
            let recovered = with_passwords(|password| {
                tried += 1;
                (password == "matched-fixture-password").then_some("decoded")
            })
            .unwrap();
            assert_eq!(recovered, Some("decoded"), "{name}");
            assert_eq!(tried, 2, "{name}");
            assert_eq!(closed.load(Ordering::SeqCst), 1, "{name}");
            service.release_name(name).unwrap();
        }
    }
}
