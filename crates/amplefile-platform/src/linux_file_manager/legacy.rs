//! Remove obsolete desktop integration entries written by older previews.
use super::{CHOOSER, RELEASE_PICKER_ID, config, problem};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{fs, io, path::Path};

const FILE_MANAGER_BUS: &str = "org.freedesktop.FileManager1";
const PICKER_BUS: &str = "org.freedesktop.impl.portal.desktop.amplefile";
const FILE_MANAGER_MARK: &str = "# Written by AmpleFile for Settings → File Manager → Show Files from Other Apps.\n# Turning that off restores the previous service.\n";
const PICKER_MARK: &str = "# Installed by AmpleFile\n";
pub(super) const PICKER_COPIED: &str = "# Copied by AmpleFile\n";
pub(super) const PICKER_ADDED: &str = "# AmpleFile added the following FileChooser preference.\n";
const PACKAGED_PREVIEW: &str = "/opt/amplefile-native-local/amplefile-desktop";

fn points_to_preview(body: &str, name: &str, flag: &str, launcher: &Path) -> bool {
    let group = "D-BUS Service";
    if config::setting(body, group, "Name") != Some(name)
        || body
            .lines()
            .filter(|line| {
                line.split_once('=')
                    .is_some_and(|(key, _)| key.trim() == "Exec")
            })
            .count()
            != 1
    {
        return false;
    }
    let Some(exec) = config::setting(body, group, "Exec").and_then(|exec| exec.strip_suffix(flag))
    else {
        return false;
    };
    // Older previews wrote one absolute, optionally single-quoted path.
    let path = Path::new(if let Some(quoted) = exec.strip_prefix('\'') {
        let Some(closed) = quoted.strip_suffix('\'') else {
            return false;
        };
        closed
    } else if exec.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return false;
    } else {
        exec
    });
    if !path.is_absolute() {
        return false;
    }
    let resolved = path.canonicalize();
    match resolved {
        Ok(path) => path == launcher || path == Path::new(PACKAGED_PREVIEW),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            path == Path::new(PACKAGED_PREVIEW)
        }
        Err(_) => false,
    }
}

pub(super) fn file_manager(data: &Path, launcher: &Path) -> io::Result<bool> {
    let path = data.join(format!("dbus-1/services/{FILE_MANAGER_BUS}.service"));
    let Some(body) = config::regular_text(&path)? else {
        return Ok(false);
    };
    if !body.starts_with(FILE_MANAGER_MARK)
        || !points_to_preview(&body, FILE_MANAGER_BUS, "", launcher)
    {
        return Ok(false);
    }
    if let Some(saved) = body
        .lines()
        .find_map(|line| line.strip_prefix("# amplefile-replaced: "))
    {
        config::write(&path, &STANDARD.decode(saved.trim()).map_err(problem)?)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(true)
}

pub(super) fn private_file_reveal(data: &Path) -> io::Result<bool> {
    const NAME: &str = "com.amplefile.desktop.rust-development.FileManager1";
    const MARK: &str = "# com.amplefile.desktop.rust-development FileManager1\n";
    let path = data.join(format!("dbus-1/services/{NAME}.service"));
    let Some(body) = config::regular_text(&path)? else {
        return Ok(false);
    };
    if !body.starts_with(MARK) || config::setting(&body, "D-BUS Service", "Name") != Some(NAME) {
        return Ok(false);
    }
    fs::remove_file(path)?;
    Ok(true)
}

pub(super) fn picker(paths: &config::Paths, launcher: &Path) -> io::Result<bool> {
    let service = paths
        .data
        .join(format!("dbus-1/services/{PICKER_BUS}.service"));
    if !service.is_file() {
        return Ok(false);
    }
    let _lock = paths.picker_lock()?;
    let Some(body) = config::regular_text(&service)? else {
        return Ok(false);
    };
    if !body.starts_with(PICKER_MARK)
        || !points_to_preview(&body, PICKER_BUS, " --file-picker-portal", launcher)
    {
        return Ok(false);
    }
    let portal = paths.data.join(format!(
        "xdg-desktop-portal/portals/{RELEASE_PICKER_ID}.portal"
    ));
    let descriptor = config::regular_text(&portal)?;
    if descriptor.as_ref().is_some_and(|text| {
        !text.starts_with(PICKER_MARK)
            || config::setting(text, "portal", "DBusName") != Some(PICKER_BUS)
            || config::setting(text, "portal", "Interfaces") != Some(&format!("{CHOOSER};"))
    }) || fs::symlink_metadata(&portal).is_ok_and(|m| !m.is_file())
    {
        return Ok(false);
    }
    // Keep the service as proof of ownership until both related files are cleaned.
    paths.remove_legacy_picker_preference()?;
    if descriptor.is_some() {
        fs::remove_file(portal)?;
    }
    fs::remove_file(service)?;
    Ok(true)
}
