//! Import the two released image-provider records. No arbitrary filenames,
//! keychain identities, export API, or external process enter this path.
use crate::{image_keyring, invalid};
use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use std::{
    ffi::OsStr,
    io::{self, Read},
    num::NonZeroU32,
    path::Path,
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
fn ensure_provider(provider: &str) -> io::Result<()> {
    if matches!(provider, "google" | "openai") {
        Ok(())
    } else {
        Err(invalid("Unknown image provider."))
    }
}
// Import is opt-in for a separately named copy, for one Engine launch.
// The released and default preview profiles never inspect the old key files.
fn import_requested(state: &Path, selected: Option<&OsStr>) -> bool {
    state
        .file_name()
        .is_some_and(|name| name != "AmpleFile" && name != "AmpleFile Rust Development")
        && selected
            .map(Path::new)
            .filter(|path| path.is_absolute())
            .and_then(|path| path.canonicalize().ok())
            .as_deref()
            == Some(state)
}

fn each(state: &Path, provider: &str) -> io::Result<Vec<Vec<u8>>> {
    ensure_provider(provider)?;
    let selected = std::env::var_os("AMPLEFILE_IMPORT_RELEASED_IMAGE_KEYS");
    if !import_requested(state, selected.as_deref()) {
        return Ok(Vec::new());
    }
    let mut records = vec![];
    for ext in ["bin", "bin.bak"] {
        let path = state
            .join("secure-settings")
            .join(format!("{provider}.{ext}"));
        match crate::attachments::opened(&path) {
            Ok(fd) => {
                let m = fd.metadata()?;
                if !m.is_file() || m.len() > 16400 {
                    continue;
                }
                let mut bytes = Vec::new();
                fd.take(16401).read_to_end(&mut bytes)?;
                if bytes.len() <= 16400 {
                    records.push(bytes)
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(records)
}
pub(super) fn status(state: &Path, provider: &str) -> io::Result<(bool, bool)> {
    let records = each(state, provider)?;
    let ready = records.iter().any(|b| {
        b.strip_prefix(format().0)
            .is_some_and(|rest| !rest.is_empty() && rest.len().is_multiple_of(16))
    });
    Ok((ready, !ready && !records.is_empty()))
}
pub(super) fn read(state: &Path, provider: &str) -> io::Result<Option<Zeroizing<String>>> {
    let records = each(state, provider)?;
    if records.is_empty() {
        return Ok(None);
    }
    let (header, _) = format();
    let valid = records
        .iter()
        .filter_map(|record| record.strip_prefix(header))
        .filter(|cipher| !cipher.is_empty() && cipher.len().is_multiple_of(16))
        .collect::<Vec<_>>();
    if valid.is_empty() {
        return Err(unreadable());
    }
    image_keyring::with_released_password(|pass| decode(pass, &valid))?
        .map(Some)
        .ok_or_else(unreadable)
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
