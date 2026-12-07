//! Assemble a private Linux candidate from the native executables.
//! The model identity is shared with the release and checked before publication.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
fn digest(path: &Path) -> io::Result<String> {
    let mut sha = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}
fn copy(source: &Path, dest: &Path, executable: bool) -> io::Result<Value> {
    if !fs::metadata(source)?.is_file() {
        return Err(io::Error::other("Missing candidate input."));
    }
    fs::copy(source, dest)?;
    fs::set_permissions(
        dest,
        fs::Permissions::from_mode(if executable { 0o755 } else { 0o644 }),
    )?;
    Ok(json!({"sha256":digest(dest)?,"bytes":fs::metadata(dest)?.len()}))
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let [bin, models, parent] = args.as_slice() else {
        return Err("Usage: local_candidate BINARY_DIR RELEASE_MODEL_DIR OUTPUT_PARENT".into());
    };
    let spec: Value = serde_json::from_str(include_str!(
        "../../../src/shared/index-embedding-model.json"
    ))?;
    let model = "granite-embedding-107m-multilingual-Q8_0.gguf";
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".candidate-")
        .tempdir_in(parent)?;
    let mut manifest =
        json!({"version":1,"target":format!("{}-{}",env::consts::OS,env::consts::ARCH),"files":{}});
    for file in [
        "amplefile-desktop",
        "amplefile-engine",
        "amplefile",
        "amplefile-index-worker",
        "amplefile-document-reader",
    ] {
        manifest["files"][file] = copy(&bin.join(file), &stage.path().join(file), true)?;
    }
    let assets = stage.path().join("index-model");
    fs::create_dir(&assets)?;
    for file in [model, "NOTICE.md", "LICENSE"] {
        manifest["files"][format!("index-model/{file}")] =
            copy(&models.join(file), &assets.join(file), false)?;
    }
    let weight = &manifest["files"][format!("index-model/{model}")];
    if weight["sha256"] != spec["sha256"] || weight["bytes"] != spec["bytes"] {
        return Err("The model differs from the pinned release model.".into());
    }
    fs::create_dir(assets.join("licenses"))?;
    for entry in fs::read_dir(models.join("licenses"))? {
        let entry = entry?;
        let name = entry.file_name();
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = assets.join("licenses").join(&name);
        manifest["files"][format!("index-model/licenses/{}", name.to_string_lossy())] =
            copy(&entry.path(), &path, false)?;
    }
    let encoded = serde_json::to_vec_pretty(&manifest)?;
    let id = format!("{:x}", Sha256::digest(&encoded));
    fs::write(stage.path().join("manifest.json"), encoded)?;
    let path = parent.join(format!("linux-native-{}", &id[..12]));
    if path.exists() {
        return Err(format!("This build already exists at {}", path.display()).into());
    }
    fs::rename(stage.path(), &path)?;
    println!("{}", path.canonicalize()?.display());
    Ok(())
}
