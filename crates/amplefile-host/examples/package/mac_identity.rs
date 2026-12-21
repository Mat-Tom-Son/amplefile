use amplefile_core::identity::{MAC_PRODUCTION, MAC_TEAM_ID};
use std::{path::Path, process::Command};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The Engine must have its final signature before compiling the helper.
/// Ad hoc signing a production identity would break that binding and TCC.
pub fn sign(file: &Path, id: &str, development_helper: bool) -> Result<()> {
    let mut cmd = Command::new("/usr/bin/codesign");
    cmd.args(["--force", "--identifier", id]);
    if MAC_PRODUCTION {
        let signer = std::env::var("AMPLEFILE_MAC_SIGN_IDENTITY")?;
        if !signer.starts_with("Developer ID Application: ")
            || !signer.ends_with(&format!("({MAC_TEAM_ID})"))
        {
            return Err(
                "Expected a Developer ID Application identity for the configured team.".into(),
            );
        }
        cmd.args(["--options", "runtime", "--timestamp", "--sign", &signer]);
    } else {
        let identity = if development_helper {
            "Apple Development:"
        } else {
            "-"
        };
        cmd.args(["--timestamp=none", "--sign", identity]);
    }
    if !cmd.arg(file).status()?.success()
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(file)
            .status()?
            .success()
    {
        return Err(format!("Could not sign {id}.").into());
    }
    Ok(())
}
pub fn engine_cdhash(engine: &Path) -> Result<String> {
    let out = Command::new("/usr/bin/codesign")
        .args(["-d", "-vvv"])
        .arg(engine)
        .output()?;
    let info = std::str::from_utf8(&out.stderr)?;
    let hash = info
        .lines()
        .find_map(|line| line.strip_prefix("CDHash="))
        .ok_or("The Engine has no CDHash.")?;
    if !out.status.success()
        || hash.len() != 40
        || !hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("Unexpected signed Engine identity.".into());
    }
    Ok(hash.into())
}
