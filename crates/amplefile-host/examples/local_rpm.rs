//! Package a verified native bundle without modifying desktop associations.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Component, Path, PathBuf},
    process::Command,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const ID: &str = "com.amplefile.desktop.rust-development";
fn checked(cmd: &mut Command) -> Result<()> {
    let result = cmd.status()?;
    if !result.success() {
        return Err(format!("{} exited {result}", cmd.get_program().to_string_lossy()).into());
    }
    Ok(())
}
fn put(dest: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(dest.parent().ok_or("Invalid payload path")?)?;
    fs::write(dest, bytes)?;
    Ok(())
}
fn main() -> Result<()> {
    let argv = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let [bundle, out] = argv.as_slice() else {
        return Err("Usage: local_rpm NATIVE_BUNDLE OUTPUT_DIRECTORY".into());
    };
    let bundle = bundle.canonicalize()?;
    let manifest = fs::read(bundle.join("manifest.json"))?;
    let key = format!("{:x}", Sha256::digest(&manifest));
    let id = &key[..12];
    let contents: Value = serde_json::from_slice(&manifest)?;
    if contents["target"] != "linux-x86_64" {
        return Err("This RPM targets x86-64 Linux.".into());
    }
    fs::create_dir_all(out)?;
    let result = out.join(format!("amplefile-native-local-0.1.0-1.{id}.x86_64.rpm"));
    if result.try_exists()? {
        return Err("This local RPM already exists.".into());
    }
    let work = tempfile::Builder::new()
        .prefix(".rpm-")
        .tempdir_in(out.canonicalize()?)?;
    let root = work.path();
    let payload = root.join("payload");
    let app = payload.join("opt/amplefile-native-local");
    for (name, record) in contents["files"]
        .as_object()
        .ok_or("Missing file manifest")?
    {
        if !Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err("Invalid bundle path.".into());
        }
        let from = bundle.join(name);
        let file = fs::File::open(&from)?;
        let meta = file.metadata()?;
        if !meta.is_file() || record["bytes"] != meta.len() || from.canonicalize()? != from {
            return Err(format!("Unexpected file {name}").into());
        }
        let dest = app.join(name);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::copy(from, &dest)?;
        let mut sha = Sha256::new();
        io::copy(&mut fs::File::open(&dest)?, &mut sha)?;
        if record["sha256"] != format!("{:x}", sha.finalize()) {
            return Err(format!("Bundle digest differs for {name}").into());
        }
        fs::set_permissions(
            &dest,
            fs::Permissions::from_mode(if meta.permissions().mode() & 0o111 != 0 {
                0o755
            } else {
                0o644
            }),
        )?;
    }
    put(&app.join("manifest.json"), &manifest)?;
    let desktop = payload.join(format!("usr/share/applications/{ID}.desktop"));
    put(
        &desktop,
        include_bytes!("../../../packaging/native/com.amplefile.desktop.rust-development.desktop"),
    )?;
    checked(Command::new("desktop-file-validate").arg(&desktop))?;
    put(
        &payload.join(format!("usr/share/icons/hicolor/256x256/apps/{ID}.png")),
        include_bytes!("../../../desktop/assets/brand/AmpleFile.iconset/icon_256x256.png"),
    )?;
    put(
        &payload.join("usr/share/licenses/amplefile-native-local/LICENSE"),
        include_bytes!("../../../LICENSE"),
    )?;
    fs::create_dir_all(payload.join("usr/bin"))?;
    symlink(
        "/opt/amplefile-native-local/amplefile",
        payload.join("usr/bin/amplefile-native"),
    )?;
    let spec = root.join("SPECS/local.spec");
    put(
        &spec,
        include_bytes!("../../../packaging/native/amplefile-native-local.spec"),
    )?;
    let sources = root.join("SOURCES");
    fs::create_dir(&sources)?;
    checked(
        Command::new("tar")
            .arg("--sort=name")
            .arg("--owner=0")
            .arg("--group=0")
            .arg("-cf")
            .arg(sources.join("native-payload.tar"))
            .arg("-C")
            .arg(&payload)
            .arg("."),
    )?;
    checked(
        Command::new("rpmbuild")
            .arg("-bb")
            .arg("--define")
            .arg(format!("_topdir {}", root.display()))
            .arg("--define")
            .arg(format!("candidate_id {id}"))
            .arg(&spec),
    )?;
    let artifact = root.join("RPMS/x86_64").join(result.file_name().unwrap());
    let mut dest = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&result)?;
    if let Err(err) =
        io::copy(&mut fs::File::open(artifact)?, &mut dest).and_then(|_| dest.sync_all())
    {
        drop(dest);
        fs::remove_file(&result)?;
        return Err(err.into());
    }
    println!("{}", result.canonicalize()?.display());
    Ok(())
}
