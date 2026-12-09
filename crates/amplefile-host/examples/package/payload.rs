//! Copy the exact input manifest into a private packaging directory.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Component, Path},
    process::Command,
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[allow(unused_imports, reason = "the Mac packager uses the bundle app ID")]
pub use amplefile_core::identity::APP_ID as ID;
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
    #[allow(
        dead_code,
        reason = "the Mac packager uses a content-addressed output folder"
    )]
    pub id: String,
    manifest: Vec<u8>,
    pub(super) contents: Value,
}
impl Bundle {
    pub fn read(bundle: &Path, target: &str) -> Result<Self> {
        let manifest = fs::read(bundle.join("manifest.json"))?;
        let key = format!("{:x}", Sha256::digest(&manifest));
        let id = &key[..12];
        let contents: Value = serde_json::from_slice(&manifest)?;
        if contents["version"] != 1 || contents["target"] != target {
            return Err(format!("Expected a version 1 {target} native bundle.").into());
        }
        Ok(Self {
            id: id.to_owned(),
            manifest,
            contents,
        })
    }
    pub fn copy_to(&self, bundle: &Path, app: &Path) -> Result<()> {
        let contents = &self.contents;
        for (name, record) in contents["files"]
            .as_object()
            .ok_or("Missing file manifest")?
        {
            if name.is_empty()
                || !Path::new(name)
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
            fs::create_dir_all(
                dest.parent()
                    .ok_or_else(|| io::Error::other("Missing package destination folder."))?,
            )?;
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
        put(&app.join("manifest.json"), &self.manifest)?;
        Ok(())
    }
}
