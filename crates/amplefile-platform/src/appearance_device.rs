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
mod linux {
    use super::DeviceAppearance;
    use std::{collections::HashMap, path::PathBuf};
    use zbus::{
        blocking::{Connection, Proxy},
        zvariant::OwnedValue,
    };

    const APPEARANCE: &str = "org.freedesktop.appearance";
    const INTERFACE: &str = "org.gnome.desktop.interface";
    const ACCESSIBILITY: &str = "org.gnome.desktop.a11y.interface";
    const WINDOW_MANAGER: &str = "org.gnome.desktop.wm.preferences";
    const GROUPS: &[&str] = &[APPEARANCE, INTERFACE, ACCESSIBILITY, WINDOW_MANAGER];

    type Settings = HashMap<String, HashMap<String, OwnedValue>>;

    fn preferences(settings: &Settings) -> (DeviceAppearance, Option<String>) {
        let value = |group: &str, key: &str| settings.get(group)?.get(key)?.try_clone().ok();
        let number = |group, key| u32::try_from(value(group, key)?).ok();
        let flag = |group, key| bool::try_from(value(group, key)?).ok();
        let text = |group, key| String::try_from(value(group, key)?).ok();
        let accent = value(APPEARANCE, "accent-color")
            .and_then(|v| <(f64, f64, f64)>::try_from(v).ok())
            .and_then(|(r, g, b)| {
                let rgb = [r, g, b];
                rgb.iter().all(|n| (0.0..=1.0).contains(n)).then(|| {
                    rgb.into_iter()
                        .fold(0, |c, n| (c << 8) | (n * 255.).round() as u32)
                })
            });
        let contrast = number(APPEARANCE, "contrast") == Some(1)
            || flag(ACCESSIBILITY, "high-contrast") == Some(true);
        let motion = text(ACCESSIBILITY, "reduced-motion").map_or_else(
            || flag(INTERFACE, "enable-animations") == Some(false),
            |value| matches!(value.as_str(), "on" | "reduce"),
        );
        let prefers_light = match number(APPEARANCE, "color-scheme") {
            Some(1) => Some(false),
            Some(2) => Some(true),
            _ => None,
        };
        let buttons = text(WINDOW_MANAGER, "button-layout")
            .as_deref()
            .and_then(crate::WindowButtons::gnome);
        (
            DeviceAppearance {
                accent,
                prefers_light,
                buttons,
                contrast,
                motion,
                opaque: false,
            },
            text(INTERFACE, "font-name"),
        )
    }

    pub fn kde_window_buttons() -> Option<crate::WindowButtons> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        if !desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("kde"))
        {
            return None;
        }
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
        let text = config
            .and_then(|root| std::fs::read_to_string(root.join("kwinrc")).ok())
            .unwrap_or_default();
        Some(crate::WindowButtons::kde(&text))
    }

    /// Run on a worker thread. Publish the initial snapshot and changes from
    /// the Settings portal until the connection or the consumer goes away.
    pub fn watch_device_appearance(
        mut update: impl FnMut(DeviceAppearance, Option<String>) -> bool,
    ) {
        let portal = Connection::session().and_then(|connection| {
            Proxy::new_owned(
                connection,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
            )
        });
        let Ok(portal) = portal else {
            let (device, font) = preferences(&Settings::new());
            update(device, font);
            return;
        };
        // Subscribe before ReadAll so changes during the initial query are queued.
        let signals = portal.receive_signal("SettingChanged");
        let mut settings: Settings = portal.call("ReadAll", &(GROUPS,)).unwrap_or_default();
        let mut current = preferences(&settings);
        if !update(current.0, current.1.clone()) {
            return;
        }
        if let Ok(signals) = signals {
            for signal in signals {
                let Ok((group, key, value)) =
                    signal.body().deserialize::<(String, String, OwnedValue)>()
                else {
                    continue;
                };
                if !GROUPS.contains(&group.as_str()) {
                    continue;
                }
                settings.entry(group).or_default().insert(key, value);
                let changed = preferences(&settings);
                if changed != current {
                    current = changed;
                    if !update(current.0, current.1.clone()) {
                        break;
                    }
                }
            }
        }
    }
}
#[cfg(target_os = "linux")]
pub use linux::{kde_window_buttons, watch_device_appearance};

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
