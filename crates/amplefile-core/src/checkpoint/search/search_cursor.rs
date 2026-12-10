//! Search positions expire when their process exits. The signature carries no
//! authority. The caller still checks the scope and each file it resumes.
use super::Cursor;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    sync::OnceLock,
};

const MAX_CURSOR: usize = 128 * 1024;
const MAX_UNCOMPRESSED: u64 = 1024 * 1024;

struct Signer {
    inner: Sha256,
    outer: Sha256,
}

impl Signer {
    fn new(key: &[u8; 32]) -> Self {
        // HMAC-SHA256, with a key shorter than SHA-256's 64-byte block.
        let mut inner = [0x36; 64];
        let mut outer = [0x5c; 64];
        for (index, byte) in key.iter().enumerate() {
            inner[index] ^= byte;
            outer[index] ^= byte;
        }
        Self {
            inner: Sha256::new().chain_update(inner),
            outer: Sha256::new().chain_update(outer),
        }
    }

    fn sign(&self, text: &str) -> [u8; 32] {
        let digest = self.inner.clone().chain_update(text.as_bytes()).finalize();
        self.outer.clone().chain_update(digest).finalize().into()
    }
}

fn process_signer() -> &'static Signer {
    static SIGNER: OnceLock<Signer> = OnceLock::new();
    SIGNER.get_or_init(|| {
        let mut key = [0; 32];
        key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        Signer::new(&key)
    })
}

pub(super) fn encode(cursor: &Cursor) -> crate::CoreResult<String> {
    let mut compressor = DeflateEncoder::new(Vec::new(), Compression::fast());
    serde_json::to_writer(&mut compressor, cursor)?;
    let data = URL_SAFE_NO_PAD.encode(compressor.finish()?);
    let signature = URL_SAFE_NO_PAD.encode(process_signer().sign(&data));
    Ok(format!("{data}.{signature}"))
}

pub(super) fn decode(encoded: &str) -> crate::CoreResult<Cursor> {
    fn parse(encoded: &str) -> Option<Cursor> {
        if encoded.len() > MAX_CURSOR {
            return None;
        }
        let (data, signature) = encoded.split_once('.')?;
        let actual = URL_SAFE_NO_PAD.decode(signature).ok()?;
        let expected = process_signer().sign(data);
        if actual.len() != expected.len() {
            return None;
        }
        let difference = actual
            .iter()
            .zip(expected)
            .fold(0, |bits, (a, b)| bits | (a ^ b));
        if difference != 0 {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(data).ok()?;
        let mut text = Vec::new();
        DeflateDecoder::new(bytes.as_slice())
            .take(MAX_UNCOMPRESSED + 1)
            .read_to_end(&mut text)
            .ok()?;
        if text.len() as u64 > MAX_UNCOMPRESSED {
            return None;
        }
        serde_json::from_slice(&text).ok()
    }
    parse(encoded)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "This continuation cursor is invalid or expired. Start the retrieval again.",
            )
        })
        .map_err(Into::into)
}
