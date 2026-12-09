use crate::preferences;
use serde_json::{Map, Value};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

static WRITING: Mutex<()> = Mutex::new(());

fn update(state: &Path, change: impl FnOnce(&mut Map<String, Value>) -> bool) -> io::Result<bool> {
    let _writing = WRITING
        .lock()
        .map_err(|_| io::Error::other("Desktop preferences lock failed."))?;
    let path = state.join("desktop-preferences.json");
    let mut prefs = preferences::read(&path)?.unwrap_or_default();
    if !change(&mut prefs) {
        return Ok(false);
    }
    preferences::write(&path, &prefs)?;
    Ok(true)
}

pub(super) fn mark_notice_shown(state: &Path) -> io::Result<bool> {
    update(state, |prefs| {
        if prefs.get("trayNoticeShown").and_then(Value::as_bool) == Some(true) {
            return false;
        }
        prefs.insert("trayNoticeShown".into(), true.into());
        true
    })
}

pub(super) fn picker_directory(state: &Path) -> Option<PathBuf> {
    let record = preferences::read::<Value>(&state.join("desktop-preferences.json"))
        .ok()
        .flatten()?;
    let path = PathBuf::from(record["folderPickerDirectory"].as_str()?);
    (path.is_absolute() && path.is_dir()).then_some(path)
}

pub(super) fn save_picker_directory(state: &Path, folder: &Path) -> io::Result<()> {
    if let Some(directory) = folder.parent().and_then(Path::to_str) {
        update(state, |prefs| {
            prefs.insert("folderPickerDirectory".into(), directory.into());
            true
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn picker_and_notice_share_release_preferences_without_dropping_other_choices() -> io::Result<()>
    {
        let profile = tempfile::tempdir()?;
        let folder = profile.path().join("Previously Chosen");
        let prefs = profile.path().join("desktop-preferences.json");
        fs::create_dir(&folder)?;
        preferences::write(
            &prefs,
            &serde_json::json!({
                "closeToTray": false, "trayNoticeShown": true, "folderPickerDirectory": folder,
            }),
        )?;
        assert_eq!(picker_directory(profile.path()), Some(folder.clone()));
        assert!(!mark_notice_shown(profile.path())?);
        save_picker_directory(profile.path(), &folder)?;
        assert_eq!(
            picker_directory(profile.path()).as_deref(),
            Some(profile.path())
        );
        let record: Value = preferences::read(&prefs)?.expect("updated preferences");
        assert_eq!(record["closeToTray"], false);
        assert_eq!(record["trayNoticeShown"], true);
        Ok(())
    }
}
