use std::{io, path::Path};

pub(super) fn show_once(state: &Path) {
    if let Err(error) = show(state) {
        eprintln!("Could not show the background notice: {error}");
    }
}

fn show(state: &Path) -> io::Result<()> {
    let path = state.join("desktop-preferences.json");
    let mut desktop: serde_json::Map<String, serde_json::Value> =
        crate::preferences::read(&path)?.unwrap_or_default();
    if desktop
        .get("trayNoticeShown")
        .and_then(serde_json::Value::as_bool)
        == Some(true)
    {
        return Ok(());
    }
    desktop.insert("trayNoticeShown".into(), true.into());
    // Keep the released once flag even on a desktop without a notification
    // service, and preserve unrelated preferences from either implementation.
    crate::preferences::write(&path, &desktop)?;
    amplefile_platform::linux_notifications::still_running()
}
