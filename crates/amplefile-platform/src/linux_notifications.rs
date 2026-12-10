//! Freedesktop notifications use the session bus even when the desktop has no
//! StatusNotifier host.
use std::{collections::HashMap, io, time::Duration};
use zbus::{blocking::connection, zvariant::Value};

pub fn still_running() -> crate::PlatformResult<()> {
    let bus = connection::Builder::session()
        .and_then(|builder| builder.method_timeout(Duration::from_millis(600)).build())
        .map_err(io::Error::other)?;
    bus.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "AmpleFile",
            0_u32,
            "folder",
            "AmpleFile is still running",
            "Your Workers and the AmpleFile Agent can keep working in the background. Open AmpleFile again to bring back its window, or choose File → Quit to end it.",
            Vec::<&str>::new(),
            HashMap::<&str, Value<'_>>::new(),
            -1_i32,
        ),
    )
    .map_err(io::Error::other)?;
    Ok(())
}
