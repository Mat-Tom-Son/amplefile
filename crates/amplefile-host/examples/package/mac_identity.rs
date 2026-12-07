use std::{path::Path, process::Command};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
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
