//! All three Linux formats stage exactly the files in the native bundle.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Component, Path},
    process::Command,
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const ID: &str = "com.amplefile.desktop.rust-development";
pub fn checked(cmd: &mut Command) -> Result<()> {
    let result = cmd.status()?;
    if !result.success() {
        return Err(format!("{} exited {result}", cmd.get_program().to_string_lossy()).into());
    }
    Ok(())
}
pub fn put(dest: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(dest.parent().ok_or("Invalid payload path")?)?;
    fs::write(dest, bytes)?;
    Ok(())
}
pub struct Bundle {
    pub id: String,
    manifest: Vec<u8>,
    contents: Value,
}
impl Bundle {
    pub fn read(bundle: &Path) -> Result<Self> {
        let manifest = fs::read(bundle.join("manifest.json"))?;
        let key = format!("{:x}", Sha256::digest(&manifest));
        let id = &key[..12];
        let contents: Value = serde_json::from_slice(&manifest)?;
        if contents["target"] != "linux-x86_64" {
            return Err("This package targets x86-64 Linux.".into());
        }
        Ok(Self {
            id: id.to_owned(),
            manifest,
            contents,
        })
    }
    pub fn stage(&self, bundle: &Path, payload: &Path) -> Result<()> {
        let manifest = &self.manifest;
        let contents = &self.contents;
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
        put(&app.join("manifest.json"), manifest)?;
        let desktop = payload.join(format!("usr/share/applications/{ID}.desktop"));
        put(
            &desktop,
            include_bytes!(
                "../../../../packaging/native/com.amplefile.desktop.rust-development.desktop"
            ),
        )?;
        checked(Command::new("desktop-file-validate").arg(&desktop))?;
        put(
            &payload.join(format!("usr/share/icons/hicolor/256x256/apps/{ID}.png")),
            include_bytes!("../../../../desktop/assets/brand/AmpleFile.iconset/icon_256x256.png"),
        )?;
        put(
            &payload.join("usr/share/licenses/amplefile-native-local/LICENSE"),
            include_bytes!("../../../../LICENSE"),
        )?;
        fs::create_dir_all(payload.join("usr/bin"))?;
        symlink(
            "/opt/amplefile-native-local/amplefile",
            payload.join("usr/bin/amplefile-native"),
        )?;
        Ok(())
    }
}
