use super::model::*;
use rustix::fs::{FlockOperation, flock};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
pub const PREFERENCES: &str = "appearance.json";
pub const PRESETS_FILE: &str = "appearance-presets.json";
pub const NEWER_APPEARANCE: &str =
    "These appearance settings were saved by a newer build. Changes apply only to this window.";
const NEWER_PRESETS: &str =
    "These saved presets need a newer build; this build will leave them untouched.";
const UNREADABLE_APPEARANCE: &str =
    "Saved appearance settings could not be read. Your next change will try to save them again.";
const UNREADABLE_PRESETS: &str =
    "Saved presets could not be read. Export any presets you want to keep before saving again.";
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
fn path(state: &Path, file: &str) -> PathBuf {
    state.join("native-window").join(file)
}
fn regular(path: &Path, local_record: bool) -> io::Result<fs::File> {
    use rustix::fs::{Mode, OFlags, open};
    let mut flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    if local_record {
        flags |= OFlags::NOFOLLOW;
    }
    let file = fs::File::from(open(path, flags, Mode::empty())?);
    if !file.metadata()?.is_file() {
        return Err(invalid("Choose a regular appearance file."));
    }
    Ok(file)
}
fn raw(path: &Path) -> io::Result<Option<Value>> {
    let file = match regular(path, true) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut data = vec![];
    file.take(524_289).read_to_end(&mut data)?;
    if data.len() > 524_288 {
        return Err(invalid(
            "Saved appearance settings are too large to replace.",
        ));
    }
    Ok(Some(serde_json::from_slice(&data)?))
}
fn source(state: &Path, file: &str) -> io::Result<Option<Value>> {
    match raw(&path(state, file))? {
        Some(v) => Ok(Some(v)),
        None => super::legacy::value(state, file),
    }
}
fn migrate(mut v: Value) -> io::Result<Appearance> {
    let default = serde_json::to_value(Appearance::default())?;
    if v["version"].is_null()
        && v.as_object().is_some_and(|o| {
            o.keys()
                .all(|k| matches!(k.as_str(), "mode" | "density" | "text"))
        })
    {
        let mut new = default;
        for (old, key) in [
            ("mode", "mode"),
            ("density", "density"),
            ("text", "textSize"),
        ] {
            if let Some(value) = v[old].as_str() {
                new[key] = json!(value.to_ascii_lowercase());
            }
        }
        return Ok(serde_json::from_value(new)?);
    }
    if v["version"] == 1 {
        let mut new = default;
        let old = v
            .as_object()
            .ok_or_else(|| invalid("Invalid appearance record."))?;
        for (k, value) in old {
            if k != "version" {
                new[k] = value.clone();
            }
        }
        v = new;
    }
    Ok(serde_json::from_value(v)?)
}
pub fn preferences(state: &Path) -> io::Result<Appearance> {
    let Some(value) = source(state, PREFERENCES).map_err(|_| invalid(UNREADABLE_APPEARANCE))?
    else {
        return Ok(Appearance::default());
    };
    if value["version"].as_u64().is_some_and(|version| version > 2) {
        return Err(invalid(NEWER_APPEARANCE));
    }
    migrate(value).map_err(|_| invalid(UNREADABLE_APPEARANCE))
}
pub fn saved_presets(state: &Path) -> io::Result<Vec<Preset>> {
    let Some(value) = source(state, PRESETS_FILE).map_err(|_| invalid(UNREADABLE_PRESETS))? else {
        return Ok(vec![]);
    };
    if value["version"].as_u64().is_some_and(|version| version > 2) {
        return Err(invalid(NEWER_PRESETS));
    }
    parse_presets(value).map_err(|_| invalid(UNREADABLE_PRESETS))
}
pub fn presets(state: &Path) -> io::Result<Vec<Preset>> {
    source(state, PRESETS_FILE)?
        .map(parse_presets)
        .transpose()
        .map(Option::unwrap_or_default)
}
fn parse_presets(v: Value) -> io::Result<Vec<Preset>> {
    let version = v["version"].as_u64();
    if !matches!(version, Some(1 | 2))
        || v.as_object()
            .is_none_or(|o| o.keys().any(|s| s != "version" && s != "presets"))
    {
        return Err(invalid(
            "These saved presets need a supported collection version.",
        ));
    }
    let rows = v["presets"]
        .as_array()
        .filter(|r| r.len() <= 24)
        .ok_or_else(|| invalid("Invalid saved presets."))?;
    let mut entries = Vec::new();
    let mut names = std::collections::HashSet::new();
    for row in rows {
        let mut row = row.clone();
        if version == Some(1) {
            row["preferences"] = serde_json::to_value(migrate(row["preferences"].clone())?)?;
        }
        let p = serde_json::from_value::<Preset>(row)?.validate()?;
        if !names.insert(p.name.to_lowercase()) {
            return Err(invalid("Saved preset names must be unique."));
        }
        entries.push(p);
    }
    Ok(entries)
}
fn write(state: &Path, file: &str, edit: impl FnOnce() -> io::Result<Value>) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let path = path(state, file);
    let dir = path
        .parent()
        .ok_or_else(|| invalid("Invalid appearance path."))?;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(dir)?;
    let held = fs::File::open(dir)?;
    flock(&held, FlockOperation::LockExclusive)?;
    match source(state, file) {
        Ok(Some(v)) if v["version"].as_u64().is_some_and(|v| v > 2) => {
            return Err(invalid(if file == PREFERENCES {
                NEWER_APPEARANCE
            } else {
                NEWER_PRESETS
            }));
        }
        // Recover syntactically damaged JSON on the next explicit change.
        Err(e) if e.kind() != io::ErrorKind::InvalidData => return Err(e),
        Err(e) if e.to_string().contains("too large") => return Err(e),
        _ => {}
    }
    let value = edit()?;
    let file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(file.as_file(), &value)?;
    file.as_file().sync_all()?;
    file.persist(&path)?;
    held.sync_all()
}
pub fn save_preferences(state: &Path, p: Appearance) -> io::Result<()> {
    write(state, PREFERENCES, || Ok(serde_json::to_value(p)?))
}
pub fn save_preset(state: &Path, p: Preset) -> io::Result<()> {
    write(state, PRESETS_FILE, || {
        let mut entries = presets(state)?;
        if let Some(old) = entries
            .iter_mut()
            .find(|r| r.name.to_lowercase() == p.name.to_lowercase())
        {
            *old = p
        } else {
            if entries.len() >= 24 {
                return Err(invalid("Keep up to 24 saved presets."));
            }
            entries.push(p);
        }
        Ok(json!({"version":2,"presets":entries}))
    })
}
pub fn remove_preset(state: &Path, name: &str) -> io::Result<()> {
    write(state, PRESETS_FILE, || {
        let mut entries = presets(state)?;
        entries.retain(|p| p.name != name);
        Ok(json!({"version":2,"presets":entries}))
    })
}
pub fn import(state: &Path, file: &Path) -> io::Result<Preset> {
    let mut data = Vec::new();
    regular(file, false)?.take(16385).read_to_end(&mut data)?;
    let p = Preset::import(&data)?;
    save_preset(state, p.clone())?;
    Ok(p)
}
pub fn export(p: &Preset, file: &Path) -> io::Result<()> {
    use std::io::Write;
    let parent = file
        .parent()
        .ok_or_else(|| invalid("Choose a preset destination."))?;
    let mut new = tempfile::NamedTempFile::new_in(parent)?;
    new.write_all(&p.export()?)?;
    new.as_file().sync_all()?;
    new.persist(file)?;
    Ok(())
}
