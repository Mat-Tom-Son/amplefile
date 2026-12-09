//! Assemble a private candidate from the native executables.
//! The model identity is shared with the release and checked before publication.
#[cfg(target_os = "linux")]
#[path = "package/electron_handoff.rs"]
mod electron_handoff;
#[cfg(target_os = "macos")]
#[path = "package/mac_identity.rs"]
mod mac_identity;
#[cfg(target_os = "linux")]
#[path = "package/node.rs"]
mod node;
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
    let [bin, models, parent, extra @ ..] = args.as_slice() else {
        return Err("Usage: local_candidate BINARY_DIR RELEASE_MODEL_DIR OUTPUT_PARENT [RELEASE_ENGINE_DIR]".into());
    };
    if (!cfg!(target_os = "linux") && !extra.is_empty()) || extra.len() > 1 {
        return Err("Supply one optional release Engine directory on Linux.".into());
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
    #[cfg(target_os = "linux")]
    {
        let name = "installed-update.json";
        let path = stage.path().join(name);
        fs::write(
            &path,
            serde_json::to_vec(&json!({
                "version": 1,
                "packageName": amplefile_core::identity::PACKAGE,
                "appId": amplefile_core::identity::APP_ID,
                "applicationVersion": amplefile_core::identity::VERSION,
                "files": {
                    "amplefile-desktop": manifest["files"]["amplefile-desktop"],
                    "amplefile-engine": manifest["files"]["amplefile-engine"],
                },
            }))?,
        )?;
        manifest["files"][name] = json!({"sha256":digest(&path)?,"bytes":path.metadata()?.len()});
    }
    #[cfg(target_os = "linux")]
    if amplefile_core::identity::RELEASED_LINUX {
        let name = "resources/app.asar";
        let path = stage.path().join(name);
        fs::create_dir(stage.path().join("resources"))?;
        electron_handoff::write(fs::File::create(&path)?, amplefile_core::identity::VERSION)?;
        manifest["files"][name] = json!({"sha256":digest(&path)?,"bytes":path.metadata()?.len()});
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let engine = stage.path().join("amplefile-engine");
        let status = Command::new("/usr/bin/codesign")
            .args([
                "--force",
                "--sign",
                "-",
                "--timestamp=none",
                "--identifier",
                amplefile_core::identity::ENGINE_APP_ID,
            ])
            .arg(&engine)
            .status()?;
        if !status.success() {
            return Err("Could not sign the local Engine.".into());
        }
        manifest["files"]["amplefile-engine"] =
            json!({"sha256":digest(&engine)?,"bytes":engine.metadata()?.len()});
        let helper = "amplefile-computer-mac";
        let project =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../amplefile-computer/Cargo.toml");
        let built = Command::new("cargo")
            .args([
                "build",
                "--release",
                "--locked",
                "--bin",
                helper,
                "--message-format=json-render-diagnostics",
                "--manifest-path",
            ])
            .arg(project)
            .env(
                "AMPLEFILE_MAC_ENGINE_CDHASH",
                mac_identity::engine_cdhash(&engine)?,
            )
            .env("MACOSX_DEPLOYMENT_TARGET", "14.0")
            .output()?;
        if !built.status.success() {
            return Err(format!(
                "Building the Engine-bound Mac helper failed: {}",
                String::from_utf8_lossy(&built.stderr)
            )
            .into());
        }
        let executable = std::str::from_utf8(&built.stdout)?
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| {
                v["reason"] == "compiler-artifact"
                    && v["target"]["name"] == helper
                    && v["executable"].is_string()
            })
            .and_then(|v| v["executable"].as_str().map(PathBuf::from))
            .ok_or("Cargo returned no Mac helper path.")?;
        manifest["files"][helper] = copy(&executable, &stage.path().join(helper), true)?;
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(runtime) = extra.first() {
            node::stage(runtime, stage.path(), &mut manifest["files"])?;
        }
        let source_root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let git = |args: &[&str]| -> io::Result<String> {
            let output = std::process::Command::new("git")
                .args(["-C", source_root])
                .args(args)
                .output()?;
            if !output.status.success() {
                return Err(io::Error::other("Could not identify candidate source."));
            }
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        };
        manifest["productVersion"] = json!(amplefile_core::identity::VERSION);
        if let Some(release) = amplefile_core::identity::LINUX_RPM_RELEASE {
            manifest["rpmRelease"] = json!(release);
        }
        let commit = git(&["rev-parse", "HEAD"])?;
        let dirty = !git(&["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty();
        if amplefile_core::identity::LINUX_RELEASE_SOURCE
            .is_some_and(|built| built != commit || dirty)
        {
            return Err("Assemble the Linux release at its original clean build commit.".into());
        }
        manifest["source"] = json!({"commit": commit, "dirty": dirty});
        let notices = "THIRD-PARTY-LICENSES.txt";
        let notice_path = stage.path().join(notices);
        let result = std::process::Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../packaging/native/third-party-notices.py"
            ))
            .stdout(fs::File::create(&notice_path)?)
            .status()?;
        if !result.success() {
            return Err("Could not collect the locked dependencies' license notices.".into());
        }
        manifest["files"][notices] =
            json!({"sha256":digest(&notice_path)?,"bytes":notice_path.metadata()?.len()});
        let helper = "amplefile-wayland";
        let record = copy(&bin.join(helper), &stage.path().join(helper), true)?;
        let identity = json!({"schema":"amplefile.wayland-helper-source.v1","protocolVersion":1,
            "target":format!("{}-unknown-linux-gnu",env::consts::ARCH),"binarySha256":record["sha256"]});
        manifest["files"][helper] = record;
        let marker = stage.path().join("wayland-helper.json");
        fs::write(&marker, serde_json::to_vec_pretty(&identity)?)?;
        manifest["files"]["wayland-helper.json"] =
            json!({"sha256":digest(&marker)?,"bytes":fs::metadata(&marker)?.len()});
    }
    let reader_notices = "DOCUMENT-READER-NOTICES.txt";
    let notice_path = stage.path().join(reader_notices);
    fs::write(
        &notice_path,
        concat!(
            include_str!("../../../resources/reader-models/NOTICE.md"),
            "\nPinned reader model manifest\n\n",
            include_str!("../../../resources/reader-models/manifest.json"),
            "\nOCRS license\n\n",
            include_str!("../../../resources/reader-models/OCRS-LICENSE.txt"),
            "\nPaddleOCR license\n\n",
            include_str!("../../../resources/reader-models/PaddleOCR-LICENSE.txt"),
            "\navif-parse license\n\n",
            include_str!("../../../resources/reader-models/avif-parse-LICENSE.txt"),
        ),
    )?;
    manifest["files"][reader_notices] =
        json!({"sha256":digest(&notice_path)?,"bytes":notice_path.metadata()?.len()});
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
    let path = parent.join(format!("{}-native-{}", env::consts::OS, &id[..12]));
    if path.exists() {
        return Err(format!("This build already exists at {}", path.display()).into());
    }
    fs::rename(stage.path(), &path)?;
    println!("{}", path.canonicalize()?.display());
    Ok(())
}
