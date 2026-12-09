use std::{io, path::Path};

pub(super) fn show_once(state: &Path) {
    if let Err(error) = show(state) {
        eprintln!("Could not show the background notice: {error}");
    }
}

fn show(state: &Path) -> io::Result<()> {
    if crate::desktop_preferences::mark_notice_shown(state)? {
        amplefile_platform::linux_notifications::still_running()?;
    }
    Ok(())
}
