//! Verify the pinned inputs before embedding them in the isolated reader.
use sha2::{Digest, Sha256};
use std::{env, fs, io, path::Path};

const FETCH: &str = "python3 scripts/fetch-reader-models.py";
const CACHE_VAR: &str = "AMPLEFILE_READER_MODEL_CACHE";

pub fn verify(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = root.join("resources/reader-models/manifest.json");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rerun-if-env-changed={CACHE_VAR}");
    let cache = env::var_os(CACHE_VAR)
        .filter(|path| !path.is_empty())
        .map_or_else(|| root.join("target/reader-models"), |path| root.join(path));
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
