//! Import the two released image-provider records. No arbitrary filenames,
//! keychain identities, export API, or external process enter this path.
use crate::{
    image_keyring::{self, ReleasedPassword},
    invalid,
};
use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use std::{
    ffi::OsStr,
    io::{self, Read},
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::Mutex,
};
use zeroize::Zeroizing;
fn format() -> (&'static [u8], NonZeroU32) {
    #[cfg(target_os = "macos")]
    {
        (b"v10", NonZeroU32::MIN.saturating_add(1002))
    }
    #[cfg(target_os = "linux")]
    {
        (b"v11", NonZeroU32::MIN)
    }
}
fn ensure_provider(provider: &str) -> crate::EngineResult<()> {
    if matches!(provider, "google" | "openai") {
        Ok(())
    } else {
        Err(invalid("Unknown image provider.").into())
    }
}
// Development imports are opt-in for a separately named copy, for one Engine launch.
// A released Linux build reads its inherited records in place.
fn import_requested(state: &Path, selected: Option<&OsStr>) -> bool {
    state.file_name().is_some_and(|name| {
        name != amplefile_core::identity::PRODUCT && name != amplefile_core::identity::PROFILE
    }) && selected
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .and_then(|path| path.canonicalize().ok())
        .as_deref()
        == Some(state)
}

// Serializes inspection and quarantine of a separately selected profile copy.
static INSPECTING: Mutex<()> = Mutex::new(());

fn folder(state: &Path, provider: &str) -> crate::EngineResult<Option<PathBuf>> {
    ensure_provider(provider)?;
    if amplefile_core::identity::RELEASED_LINUX {
        return Ok(Some(state.join("secure-settings")));
    }
    let selected = std::env::var_os("AMPLEFILE_IMPORT_RELEASED_IMAGE_KEYS");
    Ok(import_requested(state, selected.as_deref()).then(|| state.join("secure-settings")))
}

fn each(directory: &Path, provider: &str) -> crate::EngineResult<Vec<(PathBuf, Vec<u8>)>> {
    let mut records = vec![];
    for ext in ["bin", "bin.bak"] {
        let path = directory.join(format!("{provider}.{ext}"));
        match crate::attachments::opened(&path) {
            Ok(fd) if fd.metadata()?.is_file() => {
                let mut bytes = Vec::new();
                fd.take(16401).read_to_end(&mut bytes)?;
                records.push((path, bytes));
            }
            Ok(_) => return Err(invalid("Expected an ordinary credential record.").into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(records)
}

enum InheritedKey {
    Missing,
    Sealed,
    Unreadable,
    Decoded(Zeroizing<String>),
}

fn inspect(
    directory: &Path,
    provider: &str,
    for_status: bool,
) -> crate::EngineResult<InheritedKey> {
    let records = each(directory, provider)?;
    if !records.is_empty() {
        let (header, _) = format();
        let valid = records
            .iter()
            .filter(|(_, record)| record.len() <= 16400)
            .filter_map(|(_, record)| record.strip_prefix(header))
            .filter(|cipher| !cipher.is_empty() && cipher.len().is_multiple_of(16))
            .collect::<Vec<_>>();
        let unopened = if valid.is_empty() {
            InheritedKey::Missing
        } else {
            InheritedKey::Sealed
        };
        match image_keyring::with_released_password(!for_status, |pass| decode(pass, &valid)) {
            Ok(ReleasedPassword::Decoded(key)) => return Ok(InheritedKey::Decoded(key)),
            Ok(ReleasedPassword::Missing) => return Ok(unopened),
            Err(_) if for_status => return Ok(unopened),
            Err(error) => return Err(error),
            Ok(ReleasedPassword::Invalid) => {}
        }
        if amplefile_core::identity::RELEASED_LINUX || for_status {
            return Ok(InheritedKey::Unreadable);
        }
        // The development import can quarantine its separate copy.
        let id = uuid::Uuid::new_v4();
        for (path, _) in records {
            let mut held = path.as_os_str().to_owned();
            held.push(format!(".unreadable-{id}"));
            std::fs::rename(path, held)?;
        }
        return Ok(InheritedKey::Unreadable);
    }
    Ok(if unreadable_records(directory, provider)?.is_empty() {
        InheritedKey::Missing
    } else {
        InheritedKey::Unreadable
    })
}

pub(super) fn retained_release_key(state: &Path, provider: &str) -> bool {
    amplefile_core::identity::RELEASED_LINUX
        && ensure_provider(provider).is_ok()
        && ["bin", "bin.bak"].into_iter().any(|extension| {
            std::fs::symlink_metadata(
                state
                    .join("secure-settings")
                    .join(format!("{provider}.{extension}")),
            )
            .is_ok_and(|metadata| metadata.is_file())
        })
}

fn unreadable_records(directory: &Path, provider: &str) -> crate::EngineResult<Vec<PathBuf>> {
    let names = match std::fs::read_dir(directory) {
        Ok(names) => names,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let primary = format!("{provider}.bin.unreadable-");
    let backup = format!("{provider}.bin.bak.unreadable-");
    let mut records = Vec::new();
    for item in names {
        let item = item?;
        let name = item.file_name();
        if let Some(name) = name.to_str()
            && (name.starts_with(&primary) || name.starts_with(&backup))
            && !name.ends_with(".superseded")
            && item.file_type()?.is_file()
        {
            records.push(item.path());
        }
    }
    Ok(records)
}

pub(super) fn supersede(state: &Path, provider: &str) -> crate::EngineResult<()> {
    if amplefile_core::identity::RELEASED_LINUX {
        return Ok(());
    }
    let Some(directory) = folder(state, provider)? else {
        return Ok(());
    };
    let _guard = crate::lock(&INSPECTING);
    for path in unreadable_records(&directory, provider)? {
        let mut destination = path.as_os_str().to_owned();
        destination.push(".superseded");
        std::fs::rename(path, destination)?;
    }
    Ok(())
}

pub(super) fn status(state: &Path, provider: &str) -> crate::EngineResult<(bool, bool)> {
    let Some(directory) = folder(state, provider)? else {
        return Ok((false, false));
    };
    Ok(match inspect(&directory, provider, true)? {
        InheritedKey::Decoded(_) => (true, false),
        // The released profile has a saved key even when the wallet must be
        // unlocked before use. Neither poll nor quarantine it from Settings.
        InheritedKey::Sealed => (amplefile_core::identity::RELEASED_LINUX, false),
        InheritedKey::Unreadable => (false, true),
        InheritedKey::Missing => (false, false),
    })
}

pub(super) fn read(state: &Path, provider: &str) -> crate::EngineResult<Option<Zeroizing<String>>> {
    let Some(directory) = folder(state, provider)? else {
        return Ok(None);
    };
    let _guard = crate::lock(&INSPECTING);
    match inspect(&directory, provider, false)? {
        InheritedKey::Decoded(key) => Ok(Some(key)),
        InheritedKey::Unreadable => Err(unreadable().into()),
        InheritedKey::Missing | InheritedKey::Sealed => Ok(None),
    }
}

fn unreadable() -> io::Error {
    invalid(
        "The released image-provider connection could not be restored. Unlock AmpleFile secure storage or enter its key again in Settings.",
    )
}

fn decode(pass: &str, ciphertexts: &[&[u8]]) -> Option<Zeroizing<String>> {
    let (_, iterations) = format();
    let mut key = Zeroizing::new([0u8; 16]);
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA1,
        iterations,
        b"saltysalt",
        pass.as_bytes(),
        key.as_mut(),
    );
    for ciphertext in ciphertexts {
        let mut plain = Zeroizing::new(ciphertext.to_vec());
        let Ok(value) = cbc::Decryptor::<aes::Aes128>::new((&*key).into(), (&[b' '; 16]).into())
            .decrypt_padded_mut::<Pkcs7>(&mut plain)
        else {
            continue;
        };
        let Ok(value) = std::str::from_utf8(value) else {
            continue;
        };
        if !value.is_empty() && value.len() <= 8192 && !value.chars().any(char::is_control) {
            return Some(Zeroizing::new(value.to_owned()));
        }
    }
    None
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn chromium_v11_decodes_an_independent_aes_cbc_fixture() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let pass = "AAECAwQFBgcICQoLDA0ODw==";
    let encrypted = STANDARD
        .decode("qrII1QUL1KBY/ZFVIcD14CbCyujzHJW9WEF9J+17MZg=")
        .unwrap();
    assert!(decode("different-password", &[&encrypted]).is_none());
    assert_eq!(
        &**decode(pass, &[&[0u8; 16], &encrypted]).unwrap(),
        "af-synthetic-release-key"
    );
}

#[cfg(test)]
#[test]
fn only_an_explicit_separately_named_copy_can_import() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    for (name, allowed) in [
        ("Copied profile", true),
        ("AmpleFile", false),
        ("AmpleFile Rust Development", false),
    ] {
        let path = scratch.path().join(name);
        std::fs::create_dir(&path)?;
        let path = path.canonicalize()?;
        assert!(!import_requested(&path, None));
        assert_eq!(import_requested(&path, Some(path.as_os_str())), allowed);
    }
    Ok(())
}
