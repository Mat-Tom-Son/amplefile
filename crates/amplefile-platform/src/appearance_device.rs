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
    use futures_lite::{StreamExt, future};
    use std::{collections::HashMap, path::PathBuf, time::Duration};
    use zbus::{MatchRule, MessageStream, Proxy, connection, message::Type, zvariant::OwnedValue};

    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const SETTINGS: &str = "org.freedesktop.portal.Settings";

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

    type Snapshot = (DeviceAppearance, Option<String>);

    async fn watch_session(publish: &mut impl FnMut(Snapshot) -> bool) -> zbus::Result<()> {
        let connection = connection::Builder::session()?
            .method_timeout(Duration::from_secs(5))
            .build()
            .await?;
        let portal = Proxy::new(&connection, PORTAL, PATH, SETTINGS).await?;

        // Listen for replacements of the well-known portal name as well as
        // changes from its owner. The new owner may already have different settings.
        let owner_changed = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .add_arg(PORTAL)?
            .build();
        let setting_changed = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(PORTAL)?
            .path(PATH)?
            .interface(SETTINGS)?
            .member("SettingChanged")?
            .build();
        let owners = MessageStream::for_match_rule(owner_changed, &connection, None).await?;
        let changes = MessageStream::for_match_rule(setting_changed, &connection, None).await?;
        let mut events = owners.or(changes);

        let mut settings = Settings::new();
        if let Ok(snapshot) = portal.call("ReadAll", &(GROUPS,)).await {
            settings = snapshot;
            if !publish(preferences(&settings)) {
                return Ok(());
            }
        }
        while let Some(event) = events.next().await {
            let event = event?;
            if event
                .header()
                .member()
                .is_some_and(|name| name == "NameOwnerChanged")
            {
                let Ok((_, _, owner)) = event.body().deserialize::<(String, String, String)>()
                else {
                    continue;
                };
                if owner.is_empty() {
                    continue;
                }
                // A replacement may have claimed its name before exporting Settings.
                // Reconnect and retry the initial snapshot if the call is too early.
                settings = portal.call("ReadAll", &(GROUPS,)).await?;
            } else {
                let Ok((group, key, value)) =
                    event.body().deserialize::<(String, String, OwnedValue)>()
                else {
                    continue;
                };
                if !GROUPS.contains(&group.as_str()) {
                    continue;
                }
                settings.entry(group).or_default().insert(key, value);
            }
            if !publish(preferences(&settings)) {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Keep the last preferences while the portal or session bus reconnects.
    pub fn watch_device_appearance(
        mut update: impl FnMut(DeviceAppearance, Option<String>) -> bool,
        cancelled: impl Fn() -> bool,
    ) {
        let mut current = None;
        let mut connected = update(DeviceAppearance::default(), None);
        while connected && !cancelled() {
            let _ = future::block_on(watch_session(&mut |next| {
                if cancelled() {
                    connected = false;
                } else if current.as_ref() != Some(&next) {
                    connected = update(next.0, next.1.clone());
                    current = Some(next);
                }
                connected
            }));
            if connected && !cancelled() {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use zbus::zvariant::Str;

        /// One portal setting: group, key and value.
        type Entry = (&'static str, &'static str, OwnedValue);

        #[test]
        fn preferences_parse_portal_color_contrast_and_motion() {
            let text = |value: &str| OwnedValue::from(Str::from(value));
            let cases: &[(_, &[Entry], _)] = &[
                ("unset", &[], (false, false, None)),
                (
                    "dark, high contrast, reduced motion",
                    &[
                        (APPEARANCE, "color-scheme", 1u32.into()),
                        (APPEARANCE, "contrast", 1u32.into()),
                        (ACCESSIBILITY, "reduced-motion", text("reduce")),
                    ],
                    (true, true, Some(false)),
                ),
                (
                    "light, GNOME contrast and animations",
                    &[
                        (APPEARANCE, "color-scheme", 2u32.into()),
                        (APPEARANCE, "contrast", 2u32.into()),
                        (ACCESSIBILITY, "high-contrast", true.into()),
                        (INTERFACE, "enable-animations", false.into()),
                    ],
                    (true, true, Some(true)),
                ),
                (
                    "no preference and motion explicitly off",
                    &[
                        (APPEARANCE, "color-scheme", 0u32.into()),
                        (APPEARANCE, "contrast", 2u32.into()),
                        (ACCESSIBILITY, "reduced-motion", text("off")),
                        (INTERFACE, "enable-animations", false.into()),
                    ],
                    (false, false, None),
                ),
                (
                    "unrecognized color and mistyped contrast",
                    &[
                        (APPEARANCE, "color-scheme", 9u32.into()),
                        (APPEARANCE, "contrast", true.into()),
                        (ACCESSIBILITY, "reduced-motion", text("on")),
                    ],
                    (false, true, None),
                ),
                (
                    "mistyped motion falls back to animations",
                    &[
                        (APPEARANCE, "color-scheme", text("light")),
                        (ACCESSIBILITY, "reduced-motion", true.into()),
                        (INTERFACE, "enable-animations", false.into()),
                    ],
                    (false, true, None),
                ),
            ];
            for (name, entries, expected) in cases {
                let mut settings = Settings::new();
                for (group, key, value) in *entries {
                    settings
                        .entry((*group).into())
                        .or_default()
                        .insert((*key).into(), value.try_clone().unwrap());
                }
                let (device, _) = preferences(&settings);
                assert_eq!(
                    (device.contrast, device.motion, device.prefers_light),
                    *expected,
                    "{name}"
                );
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
