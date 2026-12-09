//! Verify the pinned inputs before embedding them in the isolated reader.
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const FETCH: &str = "python3 scripts/fetch-reader-models.py";
const CACHE_VAR: &str = "AMPLEFILE_READER_MODEL_CACHE";

fn model_cache(root: &Path) -> Result<PathBuf, String> {
    for key in [CACHE_VAR, "XDG_CACHE_HOME", "HOME"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    if let Some(path) = env::var_os(CACHE_VAR).filter(|path| !path.is_empty()) {
        return Ok(root.join(path));
    }
    let base = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .filter(|path| !path.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        })
        .ok_or_else(|| format!("Set {CACHE_VAR} when a home directory is unavailable."))?;
    Ok(base.join("amplefile-build/reader-models"))
}

pub fn verify(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = root.join("resources/reader-models/manifest.json");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let cache = model_cache(root)?;
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(manifest)?)?;
    let models = manifest["models"]
        .as_array()
        .ok_or("Missing models in reader model manifest.")?;
    for model in models {
        let name = model["name"].as_str().ok_or("Missing model name.")?;
        let path = cache.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let mut file = fs::File::open(&path)
            .map_err(|error| format!("Reader model {}: {error}. Run `{FETCH}`.", path.display()))?;
        let size = model["bytes"].as_u64().ok_or("Missing model size.")?;
        if file.metadata()?.len() != size {
            return Err(format!(
                "Reader model {} differs from the pinned size {size}. Run `{FETCH}`.",
                path.display()
            )
            .into());
        }
        let mut sha = Sha256::new();
        io::copy(&mut file, &mut sha)?;
        let actual = format!("{:x}", sha.finalize());
        if model["sha256"].as_str() != Some(&actual) {
            return Err(format!(
                "Reader model {} has SHA-256 {actual}, expected {}. Run `{FETCH}`.",
                path.display(),
                model["sha256"]
            )
            .into());
        }
    }
    println!(
        "cargo:rustc-env=AMPLEFILE_VERIFIED_READER_MODELS={}",
        cache.canonicalize()?.display()
    );
    Ok(())
}
