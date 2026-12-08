//! Device preferences are queried off the UI thread. A missing/unsupported
//! desktop service leaves individual preferences at the host defaults.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DeviceAppearance {
    pub contrast: bool,
    pub motion: bool,
    pub opaque: bool,
    pub accent: Option<u32>,
    pub prefers_light: Option<bool>,
    #[cfg(target_os = "linux")]
    pub buttons: Option<crate::WindowButtons>,
}
#[cfg(target_os = "linux")]
pub fn device_appearance() -> DeviceAppearance {
    use std::{collections::HashMap, process::Command};
    use zbus::{
        blocking::{Connection, Proxy},
        zvariant::OwnedValue,
    };
    let Ok(c) = Connection::session() else {
        return DeviceAppearance::default();
    };
    let Ok(proxy) = Proxy::new(
        &c,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    ) else {
        return DeviceAppearance::default();
    };
    type Settings = HashMap<String, HashMap<String, OwnedValue>>;
    let groups = [
        "org.freedesktop.appearance",
        "org.gnome.desktop.interface",
        "org.gnome.desktop.a11y.interface",
        "org.gnome.desktop.wm.preferences",
    ];
    let values: Settings = proxy.call("ReadAll", &(&groups[..],)).unwrap_or_default();
    let value = |scope: &str, name: &str| values.get(scope)?.get(name)?.try_clone().ok();
    let accent = value(groups[0], "accent-color")
        .and_then(|v| <(f64, f64, f64)>::try_from(v).ok())
        .and_then(|(r, g, b)| {
            let rgb = [r, g, b];
            rgb.iter().all(|n| (0.0..=1.0).contains(n)).then(|| {
                rgb.into_iter()
                    .fold(0, |c, n| (c << 8) | (n * 255.).round() as u32)
            })
        });
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let running = |name: &str| {
        desktop
            .split(':')
            .any(|part| part.eq_ignore_ascii_case(name))
    };
    let gsettings = |group, name| {
        Command::new("gsettings")
            .args(["get", group, name])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|result| result.trim().trim_matches('\'').to_owned())
    };
    let contrast = value(groups[0], "contrast").and_then(|v| u32::try_from(v).ok()) == Some(1)
        || (running("gnome") && gsettings(groups[2], "high-contrast").as_deref() == Some("true"));
    let enabled = value(groups[1], "enable-animations").and_then(|v| bool::try_from(v).ok());
    let reduced = value(groups[2], "reduced-motion").and_then(|v| String::try_from(v).ok());
    // Fedora's portal publishes the standardized keys; GNOME supplies its
    // animation preference via GSettings when absent from the portal.
    let motion = if let Some(v) = reduced {
        v == "on" || v == "reduce"
    } else if let Some(v) = enabled {
        !v
    } else if running("gnome") {
        gsettings(groups[1], "enable-animations").as_deref() == Some("false")
    } else {
        false
    };
    let prefers_light = match value(groups[0], "color-scheme").and_then(|v| u32::try_from(v).ok()) {
        Some(1) => Some(false),
        Some(2) => Some(true),
        _ => None,
    };
    let buttons = if running("kde") {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
            });
        let text = config
            .and_then(|root| std::fs::read_to_string(root.join("kwinrc")).ok())
            .unwrap_or_default();
        Some(crate::WindowButtons::kde(&text))
    } else {
        let local = || {
            gsettings(groups[3], "button-layout")
                .as_deref()
                .and_then(crate::WindowButtons::gnome)
        };
        let portal = || {
            value(groups[3], "button-layout")
                .and_then(|v| String::try_from(v).ok())
                .as_deref()
                .and_then(crate::WindowButtons::gnome)
        };
        if running("gnome") {
            local().or_else(portal)
        } else {
            portal().or_else(local)
        }
    };
    DeviceAppearance {
        accent,
        prefers_light,
        buttons,
        contrast,
        motion,
        opaque: false,
    }
}
#[cfg(target_os = "macos")]
pub fn device_appearance() -> DeviceAppearance {
    fn read(domain: &str, key: &str) -> Option<String> {
        let result = std::process::Command::new("/usr/bin/defaults")
            .args(["read", domain, key])
            .output()
            .ok()?;
        result
            .status
            .success()
            .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
    }
    let accessibility = |k| {
        read("com.apple.universalaccess", k)
            .as_deref()
            .is_some_and(|s| matches!(s, "1" | "true" | "YES"))
    };
    let accent = read("-g", "AppleAccentColor").and_then(|v| match v.as_str() {
        "-1" => Some(0x8e8e93),
        "0" => Some(0xff3b30),
        "1" => Some(0xff9500),
        "2" => Some(0xffcc00),
        "3" => Some(0x34c759),
        "4" => Some(0x007aff),
        "5" => Some(0xaf52de),
        "6" => Some(0xff2d55),
        _ => None,
    });
    DeviceAppearance {
        accent,
        contrast: accessibility("increaseContrast"),
        motion: accessibility("reduceMotion"),
        opaque: accessibility("reduceTransparency"),
        prefers_light: None,
    }
}
