//! Import the two released image-provider records. No arbitrary filenames,
//! keychain identities, export API, or external process enter this path.
use crate::{image_keyring, invalid};
use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use std::{
    io::{self, Read},
    num::NonZeroU32,
    path::Path,
};
use zeroize::Zeroizing;
fn format() -> (&'static [u8], u32) {
    #[cfg(target_os = "macos")]
    {
        (b"v10", 1003)
    }
    #[cfg(target_os = "linux")]
    {
        (b"v11", 1)
    }
}
fn ensure_provider(provider: &str) -> io::Result<()> {
    if matches!(provider, "google" | "openai") {
        Ok(())
    } else {
        Err(invalid("Unknown image provider."))
    }
}
fn each(state: &Path, provider: &str) -> io::Result<Vec<Vec<u8>>> {
    ensure_provider(provider)?;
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
pub(super) fn restore(state: &Path, provider: &str) -> io::Result<bool> {
    let records = each(state, provider)?;
    if records.is_empty() {
        return Ok(false);
    }
    let (header, iterations) = format();
    let pass = Zeroizing::new(image_keyring::released()?.ok_or_else(|| {
        invalid("Unlock AmpleFile secure storage or enter this provider key again.")
    })?);
    let mut key = Zeroizing::new([0u8; 16]);
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA1,
        NonZeroU32::new(iterations).unwrap(),
        b"saltysalt",
        pass.as_bytes(),
        key.as_mut(),
    );
    for mut record in records {
        if !record.starts_with(header) {
            continue;
        }
        let protected = Zeroizing::new(record.split_off(header.len()));
        let mut plain = protected;
        let Ok(value) = cbc::Decryptor::<aes::Aes128>::new((&*key).into(), (&[b' '; 16]).into())
            .decrypt_padded_mut::<Pkcs7>(&mut plain)
        else {
            continue;
        };
        let Ok(value) = std::str::from_utf8(value) else {
            continue;
        };
        if value.is_empty() || value.len() > 8192 || value.chars().any(char::is_control) {
            continue;
        }
        image_keyring::set(state, provider, Some(value))?;
        return Ok(true);
    }
    Err(invalid(
        "The released image-provider connection could not be restored. Enter its key again in Settings.",
    ))
}

/// Explicit removal in Settings also disconnects the provider for an older
/// installed AmpleFile sharing this profile. Migration itself preserves both.
pub(super) fn remove(state: &Path, provider: &str) -> io::Result<()> {
    use rustix::fs::{AtFlags, Mode, OFlags, open, unlinkat};
    ensure_provider(provider)?;
    let dir = match open(
        state.join("secure-settings"),
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(dir) => dir,
        Err(rustix::io::Errno::NOENT) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for ext in ["bin.bak", "bin"] {
        match unlinkat(&dir, format!("{provider}.{ext}"), AtFlags::empty()) {
            Ok(()) | Err(rustix::io::Errno::NOENT) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
