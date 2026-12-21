//! Provider passwords never enter the profile, transcripts, command arguments,
//! logs or receipts. The native service and profile-specific account
//! keep its keys separate from Electron's Safe Storage entry.
use sha2::{Digest, Sha256};
use std::{io, path::Path};
use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
#[path = "image_kwallet.rs"]
mod kwallet;

fn legacy_account(state: &Path, provider: &str) -> String {
    format!(
        "{}-{provider}",
        format_args!("{:x}", Sha256::digest(state.as_os_str().as_encoded_bytes()))
    )
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use libloading::Library;
    use std::{
        ffi::{CStr, CString, c_char, c_int, c_void},
        ptr,
    };
    type P = *mut c_void;
    type S = *const c_char;
    type New = unsafe extern "C" fn(S, c_int, ...) -> P;
    type Store = unsafe extern "C" fn(P, S, S, S, P, *mut P, ...) -> c_int;
    type Lookup = unsafe extern "C" fn(P, P, *mut P, ...) -> *mut c_char;
    type Clear = unsafe extern "C" fn(P, P, *mut P, ...) -> c_int;
    type DropPointer = unsafe extern "C" fn(P);
    // GObject registers libsecret's types for the process lifetime.
    static LIB: std::sync::OnceLock<Result<Library, &'static str>> = std::sync::OnceLock::new();

    fn load_library() -> Result<Library, &'static str> {
        let path = std::path::PathBuf::from("libsecret-1.so.0");
        #[cfg(test)]
        let path = if std::env::var_os("AMPLEFILE_TEST_MISSING_LIBSECRET").is_some() {
            crate::image_keyring::assert_private_test_bus();
            match std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR") {
                Some(dir) => std::path::PathBuf::from(dir).join("missing/libsecret-1.so.0"),
                None => path,
            }
        } else {
            path
        };
        // SAFETY: load the system libsecret ABI and keep it loaded for its GObject registrations.
        unsafe { Library::new(path) }
            .map_err(|_| "Install the desktop Secret Service library to save provider keys.")
    }
    struct Service {
        lib: &'static Library,
        schema: P,
        release: DropPointer,
        free_error: DropPointer,
    }
    impl Service {
        fn open(name: &CStr, attribute: &CStr, flags: c_int) -> crate::EngineResult<Self> {
            // SAFETY: each symbol is from libsecret's stable v1 ABI and uses its
            // C signature. All calls below are synchronous, on this stack only.
            unsafe {
                let lib = LIB
                    .get_or_init(load_library)
                    .as_ref()
                    .map_err(|&message| io::Error::other(message))?;
                let new = *lib
                    .get::<New>(b"secret_schema_new\0")
                    .map_err(io::Error::other)?;
                let release = *lib
                    .get::<DropPointer>(b"secret_schema_unref\0")
                    .map_err(io::Error::other)?;
                let free_error = *lib
                    .get::<DropPointer>(b"g_error_free\0")
                    .map_err(io::Error::other)?;
                let schema = new(
                    name.as_ptr(),
                    flags,
                    attribute.as_ptr(),
                    0 as c_int,
                    ptr::null::<c_char>(),
                );
                if schema.is_null() {
                    return Err(crate::EngineError::failure(
                        "Could not prepare secure storage.",
                    ));
                }
                Ok(Self {
                    lib,
                    schema,
                    release,
                    free_error,
                })
            }
        }
        fn check(&self, error: P) -> crate::EngineResult<()> {
            if error.is_null() {
                Ok(())
            } else {
                // SAFETY: libsecret returned this non-null GError and transfers it to the caller.
                unsafe { (self.free_error)(error) };
                Err(crate::EngineError::failure(
                    "Unlock the desktop keyring and try again.",
                ))
            }
        }
    }
    impl Drop for Service {
        fn drop(&mut self) {
            // SAFETY: the Service owns one reference from secret_schema_new.
            unsafe { (self.release)(self.schema) }
        }
    }
    pub(super) fn read(account: &str) -> crate::EngineResult<Option<String>> {
        let service = Service::open(c"com.amplefile.ImageProvider", c"account", 0)?;
        let name = CString::new(account)?;
        lookup(&service, c"account", &name)
    }
    /// Check availability without requesting a keyring unlock dialog.
    fn unlocked(attributes: &[(&str, &str)]) -> crate::EngineResult<bool> {
        use zbus::{
            blocking::{Proxy, connection::Builder},
            zvariant::OwnedObjectPath,
        };
        let connection = Builder::session()
            .and_then(|builder| {
                builder
                    .method_timeout(std::time::Duration::from_secs(3))
                    .build()
            })
            .map_err(io::Error::other)?;
        let proxy = Proxy::new(
            &connection,
            "org.freedesktop.secrets",
            "/org/freedesktop/secrets",
            "org.freedesktop.Secret.Service",
        )
        .map_err(io::Error::other)?;
        let attributes = attributes
            .iter()
            .copied()
            .collect::<std::collections::HashMap<_, _>>();
        match proxy.call::<_, _, (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)>(
            "SearchItems",
            &(attributes,),
        ) {
            Ok((ready, locked)) if ready.is_empty() && !locked.is_empty() => Err(
                crate::EngineError::failure("Unlock the desktop keyring and try again."),
            ),
            Ok((ready, _)) => Ok(!ready.is_empty()),
            Err(zbus::Error::MethodError(name, _, _))
                if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown" =>
            {
                Ok(false)
            }
            Err(error) => Err(crate::EngineError::failure(error)),
        }
    }
    pub(super) fn available(account: &str) -> bool {
        unlocked(&[
            ("xdg:schema", "com.amplefile.ImageProvider"),
            ("account", account),
        ])
        .unwrap_or(false)
    }
    pub(super) fn released() -> crate::EngineResult<Option<String>> {
        // Chromium's v11 lookup matches the application attribute independently
        // of the schema label. Native credentials still require their own schema.
        const SECRET_SCHEMA_DONT_MATCH_NAME: c_int = 1 << 1;
        let service = Service::open(
            c"chrome_libsecret_os_crypt_password_v2",
            c"application",
            SECRET_SCHEMA_DONT_MATCH_NAME,
        )?;
        if unlocked(&[("application", "AmpleFile")])? {
            lookup(&service, c"application", c"AmpleFile")
        } else {
            Ok(None)
        }
    }
    fn lookup(
        service: &Service,
        attribute: &CStr,
        name: &CStr,
    ) -> crate::EngineResult<Option<String>> {
        let mut error = ptr::null_mut();
        // SAFETY: lookup uses the matching libsecret signature, a live schema and C strings.
        unsafe {
            let lookup = service
                .lib
                .get::<Lookup>(b"secret_password_lookup_sync\0")
                .map_err(io::Error::other)?;
            let free = service
                .lib
                .get::<DropPointer>(b"secret_password_free\0")
                .map_err(io::Error::other)?;
            let result = lookup(
                service.schema,
                ptr::null_mut(),
                &mut error,
                attribute.as_ptr(),
                name.as_ptr(),
                ptr::null::<c_char>(),
            );
            service.check(error)?;
            if result.is_null() {
                return Ok(None);
            }
            let text = CStr::from_ptr(result)
                .to_str()
                .map(str::to_string)
                .map_err(|_| io::Error::other("The stored provider key is unreadable."));
            free(result.cast());
            text.map(Some).map_err(Into::into)
        }
    }
    pub(super) fn write(account: &str, value: Option<&str>) -> crate::EngineResult<()> {
        let service = Service::open(c"com.amplefile.ImageProvider", c"account", 0)?;
        let name = CString::new(account)?;
        let mut error = ptr::null_mut();
        // SAFETY: the schema and C strings live through the synchronous call and the GError slot is writable.
        unsafe {
            if let Some(key) = value {
                let key = CString::new(key)?;
                let store = service
                    .lib
                    .get::<Store>(b"secret_password_store_sync\0")
                    .map_err(io::Error::other)?;
                let ok = store(
                    service.schema,
                    ptr::null(),
                    item_label().as_ptr(),
                    key.as_ptr(),
                    ptr::null_mut(),
                    &mut error,
                    c"account".as_ptr(),
                    name.as_ptr(),
                    ptr::null::<c_char>(),
                );
                service.check(error)?;
                if ok == 0 {
                    return Err(crate::EngineError::failure(
                        "The desktop keyring did not save the provider key.",
                    ));
                }
            } else {
                let clear = service
                    .lib
                    .get::<Clear>(b"secret_password_clear_sync\0")
                    .map_err(io::Error::other)?;
                clear(
                    service.schema,
                    ptr::null_mut(),
                    &mut error,
                    c"account".as_ptr(),
                    name.as_ptr(),
                    ptr::null::<c_char>(),
                );
                service.check(error)?;
            }
        }
        Ok(())
    }

    pub(super) fn item_label() -> &'static CStr {
        if amplefile_core::identity::RELEASED_LINUX {
            c"AmpleFile image provider"
        } else {
            c"AmpleFile Native Preview image provider"
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use security_framework::passwords::*;
    const SERVICE: &str = "com.amplefile.ImageProvider";
    pub(super) fn read(account: &str) -> crate::EngineResult<Option<String>> {
        match get_generic_password(SERVICE, account) {
            Ok(data) => String::from_utf8(data)
                .map(Some)
                .map_err(|_| crate::EngineError::failure("The stored provider key is unreadable.")),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(_) => Err(crate::EngineError::failure(
                "Unlock your login keychain and try again.",
            )),
        }
    }
    pub(super) fn released() -> crate::EngineResult<Option<String>> {
        match get_generic_password("AmpleFile Safe Storage", "AmpleFile") {
            Ok(data) => String::from_utf8(data).map(Some).map_err(|_| {
                crate::EngineError::failure("AmpleFile secure storage is unreadable.")
            }),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(_) => Err(crate::EngineError::failure(
                "Unlock your login keychain to restore the AmpleFile connection.",
            )),
        }
    }
    pub(super) fn write(account: &str, value: Option<&str>) -> crate::EngineResult<()> {
        match value {
            Some(key) => set_generic_password(SERVICE, account, key.as_bytes()),
            None => delete_generic_password(SERVICE, account),
        }
        .or_else(|e| {
            if value.is_none() && e.code() == -25300 {
                Ok(())
            } else {
                Err(crate::EngineError::failure(
                    "Unlock your login keychain and try again.",
                ))
            }
        })
    }
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Slot {
    Native,
    #[cfg(target_os = "linux")]
    KWallet,
    Removed,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum SavedSlot {
    Account(Account),
    Legacy(bool),
    Slot(Slot),
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Account {
    slot: Slot,
    account: String,
    #[serde(default)]
    profile: Option<ProfileIdentity>,
}

#[derive(PartialEq, serde::Deserialize, serde::Serialize)]
struct ProfileIdentity {
    filesystem: u64,
    inode: u64,
    created: Option<std::time::SystemTime>,
}

impl ProfileIdentity {
    fn read(state: &Path) -> crate::EngineResult<Self> {
        use std::os::unix::fs::MetadataExt;
        let directory = std::fs::File::open(state)?;
        let metadata = directory.metadata()?;
        let filesystem = metadata.dev();
        #[cfg(target_os = "linux")]
        let filesystem = rustix::fs::fstatvfs(&directory)
            .ok()
            .map(|stats| stats.f_fsid)
            .filter(|id| *id != 0)
            .unwrap_or(filesystem);
        Ok(Self {
            filesystem,
            inode: metadata.ino(),
            created: metadata.created().ok(),
        })
    }
}

impl Account {
    fn owned_by(&self, profile: &ProfileIdentity) -> bool {
        // Older path-derived entries are still keyed by the current
        // canonical path. An older opaque account has no proof of ownership.
        self.account.is_empty() || self.profile.as_ref() == Some(profile)
    }

    fn name(&self, state: &Path, provider: &str) -> crate::EngineResult<String> {
        if self.account.is_empty() {
            Ok(legacy_account(&state.canonicalize()?, provider))
        } else {
            Ok(self.account.clone())
        }
    }
}

pub(crate) fn marker(state: &Path, provider: &str) -> std::path::PathBuf {
    state
        .join("native-engine-v1")
        .join(format!("image-key-{provider}.json"))
}

/// An atomic marker replacement records every committed change, including one
/// that keeps the same provider configured. Its file identity contains no key.
pub(super) fn revision(state: &Path, provider: &str) -> crate::EngineResult<String> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::metadata(marker(state, provider)) {
        Ok(metadata) => Ok(format!(
            "{}:{}:{}:{}",
            metadata.dev(),
            metadata.ino(),
            metadata.mtime(),
            metadata.mtime_nsec()
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok("missing".into()),
        Err(error) => Err(error.into()),
    }
}

fn record(state: &Path, provider: &str) -> crate::EngineResult<Option<Account>> {
    match std::fs::read(marker(state, provider)) {
        Ok(bytes) => Ok(Some(match serde_json::from_slice(&bytes)? {
            SavedSlot::Account(account) => account,
            SavedSlot::Legacy(true) | SavedSlot::Slot(Slot::Native) => Account {
                slot: Slot::Native,
                account: String::new(),
                profile: None,
            },
            #[cfg(target_os = "linux")]
            SavedSlot::Slot(Slot::KWallet) => Account {
                slot: Slot::KWallet,
                account: String::new(),
                profile: None,
            },
            SavedSlot::Legacy(false) | SavedSlot::Slot(Slot::Removed) => Account {
                slot: Slot::Removed,
                account: String::new(),
                profile: None,
            },
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn slot(state: &Path, provider: &str) -> crate::EngineResult<Option<Slot>> {
    Ok(record(state, provider)?.map(|record| record.slot))
}

fn save(state: &Path, provider: &str, record: &Account) -> crate::EngineResult<()> {
    crate::store::atomic(&marker(state, provider), &serde_json::to_vec(record)?).map_err(Into::into)
}

pub(super) fn configured(
    state: &Path,
    provider: &str,
) -> crate::EngineResult<Option<(bool, bool)>> {
    let Some(record) = record(state, provider)? else {
        return Ok(None);
    };
    if matches!(record.slot, Slot::Removed) {
        return Ok(Some((false, false)));
    }
    if !record.owned_by(&ProfileIdentity::read(state)?) {
        return Ok(Some((false, true)));
    }
    #[cfg(target_os = "linux")]
    if matches!(record.slot, Slot::Native) {
        return Ok(Some((
            native::available(&record.name(state, provider)?),
            false,
        )));
    }
    Ok(Some((true, false)))
}

pub(crate) fn get(state: &Path, provider: &str) -> crate::EngineResult<Option<Zeroizing<String>>> {
    let Some(record) = record(state, provider)? else {
        return Ok(None);
    };
    if !record.owned_by(&ProfileIdentity::read(state)?) || matches!(record.slot, Slot::Removed) {
        return Ok(None);
    }
    let account = record.name(state, provider)?;
    match record.slot {
        Slot::Native => native::read(&account).map(|key| key.map(Zeroizing::new)),
        #[cfg(target_os = "linux")]
        Slot::KWallet => kwallet::read(&account),
        Slot::Removed => Ok(None),
    }
}

pub(crate) fn set(state: &Path, provider: &str, value: Option<&str>) -> crate::EngineResult<()> {
    let profile = ProfileIdentity::read(state)?;
    let current = record(state, provider)?
        .filter(|record| record.owned_by(&profile) && !matches!(record.slot, Slot::Removed));
    let account = match &current {
        Some(record) => record.name(state, provider)?,
        None => format!("{}-{provider}", uuid::Uuid::new_v4()),
    };
    let next = match current.map(|record| record.slot) {
        Some(Slot::Native) => {
            native::write(&account, value)?;
            Slot::Native
        }
        #[cfg(target_os = "linux")]
        Some(Slot::KWallet) => {
            kwallet::write(&account, value)?;
            Slot::KWallet
        }
        _ if value.is_some() => match native::write(&account, value) {
            Ok(()) => Slot::Native,
            #[cfg(target_os = "linux")]
            Err(secret_service) => {
                kwallet::write(&account, value).map_err(|_| secret_service)?;
                Slot::KWallet
            }
            #[cfg(not(target_os = "linux"))]
            Err(error) => return Err(error),
        },
        _ => Slot::Removed,
    };
    let slot = if value.is_none() { Slot::Removed } else { next };
    save(
        state,
        provider,
        &Account {
            slot,
            account,
            profile: Some(profile),
        },
    )
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn assert_private_test_bus() {
    kwallet::private_test_bus();
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn assert_released_key_backend(expect_wallet: bool) {
    assert_eq!(native::released().unwrap().is_none(), expect_wallet);
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn seed_test_wallet() -> zbus::Result<()> {
    kwallet::seed_test_wallet()?;
    assert!(
        native::released().unwrap().is_none(),
        "This fixture must read the wallet route."
    );
    Ok(())
}

pub(super) fn with_released_password<T>(
    allow_wallet: bool,
    mut decode: impl FnMut(&str) -> Option<T>,
) -> crate::EngineResult<ReleasedPassword<T>> {
    let mut attempted = false;
    let mut decode = |pass: &str| {
        if pass.is_empty() {
            return None;
        }
        attempted = true;
        decode(pass)
    };
    let libsecret_or_keychain =
        native::released().map(|secret| secret.and_then(|secret| decode(&Zeroizing::new(secret))));
    #[cfg(target_os = "linux")]
    if allow_wallet && !matches!(libsecret_or_keychain, Ok(Some(_))) {
        match kwallet::with_passwords(&mut decode) {
            Ok(Some(result)) => return Ok(ReleasedPassword::Decoded(result)),
            Err(error) if !attempted => return Err(error),
            _ => {}
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = allow_wallet;
    match libsecret_or_keychain {
        Ok(Some(value)) => Ok(ReleasedPassword::Decoded(value)),
        // The wallet may have supplied a password even when the primary
        // keyring was unavailable. Report its completed decryption attempt.
        _ if attempted => Ok(ReleasedPassword::Invalid),
        Ok(None) => Ok(ReleasedPassword::Missing),
        Err(error) => Err(error),
    }
}

pub(super) enum ReleasedPassword<T> {
    Decoded(T),
    Invalid,
    Missing,
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "run by the private GNOME keyring driver after locking its collection"]
fn locked_secret_service_refuses_to_save() {
    assert_private_test_bus();
    let fixture = std::path::PathBuf::from(std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR").unwrap());
    let state = fixture.join("profile");
    let before = std::fs::read(marker(&state, "openai")).unwrap();
    assert_eq!(configured(&state, "openai").unwrap(), Some((false, false)));
    let source = state.join("secure-settings/google.bin.bak");
    let ciphertext = std::fs::read(&source).unwrap();
    assert_eq!(
        crate::image_key_migration::status(&state, "google").unwrap(),
        (false, false)
    );
    assert!(crate::image_key_migration::read(&state, "google").is_err());
    assert_eq!(std::fs::read(source).unwrap(), ciphertext);
    let error = set(&state, "openai", Some("locked-fixture")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Unlock the desktop keyring and try again."
    );
    assert_eq!(std::fs::read(marker(&state, "openai")).unwrap(), before);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "run on the unlocked private GNOME keyring"]
fn reading_a_legacy_key_leaves_its_marker_unchanged() {
    assert_private_test_bus();
    let fixture = std::path::PathBuf::from(std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR").unwrap());
    let state = fixture.join("legacy-profile");
    let marker = marker(&state, "google");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, b"true").unwrap();
    let account = legacy_account(&state.canonicalize().unwrap(), "google");
    native::write(&account, Some("legacy-fixture")).unwrap();
    let before = revision(&state, "google").unwrap();
    assert_eq!(
        get(&state, "google").unwrap().unwrap().as_str(),
        "legacy-fixture"
    );
    assert_eq!(revision(&state, "google").unwrap(), before);
    assert_eq!(std::fs::read(marker).unwrap(), b"true");
    set(&state, "google", None).unwrap();
    assert!(get(&state, "google").unwrap().is_none());
    assert!(native::read(&account).unwrap().is_none());
}
