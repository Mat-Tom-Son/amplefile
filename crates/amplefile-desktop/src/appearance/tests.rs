use super::*;
use serde_json::{Value, json};
use std::fs;
fn v(p: Appearance) -> Value {
    serde_json::to_value(p).unwrap()
}
#[test]
fn appearance_controls_match_the_released_closed_values() {
    let default = Appearance::default();
    for c in CHOICES {
        for &(value, _) in c.options {
            let p = default.patch(c.key, value).unwrap();
            assert_eq!(p.choice(c.key), value);
            assert_eq!(serde_json::from_value::<Appearance>(v(p)).unwrap(), p);
        }
        assert!(default.patch(c.key, "unexpected").is_err());
    }
    for s in [
        "#123",
        "#ab00gg",
        "https://example.org/color",
        "red",
        " #ffddee",
    ] {
        assert!(Accent::parse(s).is_err());
    }
    assert_eq!(
        v(default.patch("accent", "#AABBCC").unwrap())["accent"],
        "#aabbcc"
    );
    let mut unknown = v(default);
    unknown["fontUrl"] = json!("no");
    assert!(serde_json::from_value::<Appearance>(unknown).is_err());
    let mut future = v(default);
    future["version"] = json!(3);
    assert!(serde_json::from_value::<Appearance>(future).is_err());
    let mut missing = v(default);
    missing.as_object_mut().unwrap().remove("chatSteps");
    assert!(serde_json::from_value::<Appearance>(missing).is_err());
    for n in [13, 23] {
        assert!(default.patch("readingSize", &n.to_string()).is_err());
    }
    let explicit = Appearance {
        motion: Motion::Reduce,
        transparency: Transparency::Opaque,
        contrast: Contrast::More,
        ..default
    };
    let p = explicit.apply_preset(default.preset(Palette::Paper));
    assert_eq!(p.palette, Palette::Paper);
    assert_eq!(p.motion, Motion::Reduce);
    assert_eq!(p.transparency, Transparency::Opaque);
    assert_eq!(p.contrast, Contrast::More);
}
#[test]
fn reads_do_not_write_migrates_existing_preferences_and_protects_future_versions() -> io::Result<()>
{
    let temp = tempfile::tempdir()?;
    let state = temp.path();
    let root = state.join("native-window");
    assert_eq!(store::preferences(state)?, Appearance::default());
    assert!(store::presets(state)?.is_empty());
    assert!(!root.exists());
    fs::create_dir(&root)?;
    let pref = root.join(store::PREFERENCES);
    let native = r#"{"mode":"Light","density":"Spacious","text":"Large"}"#;
    fs::write(&pref, native)?;
    let p = store::preferences(state)?;
    assert_eq!(p.mode, Mode::Light);
    assert_eq!(p.density, Density::Spacious);
    assert_eq!(p.text, TextSize::Large);
    assert_eq!(fs::read_to_string(&pref)?, native);
    let mut old = v(p);
    old["version"] = json!(1);
    old.as_object_mut().unwrap().remove("chatSteps");
    fs::write(&pref, serde_json::to_vec(&old)?)?;
    assert_eq!(store::preferences(state)?, p);
    store::save_preferences(state, p)?;
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&pref)?)?, v(p));
    let future = br#"{"version":27,"vendor":"new build"}"#;
    fs::write(&pref, future)?;
    assert!(store::save_preferences(state, p).is_err());
    assert_eq!(fs::read(&pref)?, future);
    Ok(())
}
#[test]
fn saved_presets_import_export_independently_and_enforce_names_size_and_capacity() -> io::Result<()>
{
    let tmp = tempfile::tempdir()?;
    let state = tmp.path();
    let p = Appearance::default().preset(Palette::Neutral);
    let preset = Preset::new("  Calm  ", p)?;
    assert_eq!(preset.name, "Calm");
    assert!(Preset::new(&"🎨".repeat(31), p).is_err());
    assert!(Preset::new("x\ny", p).is_err());
    let path = state.join("calm.amplefile-appearance.json");
    store::export(&preset, &path)?;
    assert_eq!(store::import(state, &path)?, preset);
    assert_eq!(store::presets(state)?, vec![preset.clone()]);
    assert_eq!(store::preferences(state)?, Appearance::default());
    store::save_preset(state, Preset::new("cAlM", p.preset(Palette::Ink))?)?;
    assert_eq!(store::presets(state)?.len(), 1);
    for i in 1..24 {
        store::save_preset(state, Preset::new(&format!("p{i}"), p)?)?;
    }
    assert!(store::save_preset(state, Preset::new("twenty-five", p)?).is_err());
    store::remove_preset(state, "cAlM")?;
    assert_eq!(store::presets(state)?.len(), 23);
    fs::write(&path, vec![b' '; 16385])?;
    assert!(store::import(state, &path).is_err());
    let future = br#"{"version":9,"presets":[]}"#;
    let saved = state.join("native-window").join(store::PRESETS_FILE);
    fs::write(&saved, future)?;
    assert!(store::save_preset(state, preset).is_err());
    assert_eq!(fs::read(saved)?, future);
    Ok(())
}
#[test]
fn reads_real_electron_latin1_and_utf16_records_without_touching_the_database() -> io::Result<()> {
    use std::collections::BTreeMap;
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("Local Storage/leveldb");
    fs::create_dir_all(&db)?;
    let mut expected = BTreeMap::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/appearance");
    for entry in fs::read_dir(fixture)? {
        let entry = entry?;
        let filename = entry.file_name().into_string().unwrap();
        let raw = filename.trim_end_matches(".fixture");
        if raw != "CURRENT" && !raw.starts_with("MANIFEST-") && !raw.ends_with(".log") {
            continue;
        }
        let content = fs::read(entry.path())?;
        fs::write(db.join(raw), &content)?;
        expected.insert(raw.to_owned(), content);
    }
    let p = store::preferences(tmp.path())?;
    assert_eq!(p.mode, Mode::Light);
    assert_eq!(p.palette, Palette::Paper);
    assert_eq!(p.reading_size, 19);
    assert_eq!(p.accent, Accent::Hex(0x3b7a50));
    assert_eq!(p.transparency, Transparency::Opaque);
    assert_eq!(
        store::presets(tmp.path())?,
        vec![Preset::new("Demo 花", p)?]
    );
    assert!(!tmp.path().join("native-window").exists());
    let after: BTreeMap<_, _> = fs::read_dir(&db)?
        .map(|r| {
            let entry = r?;
            Ok((
                entry.file_name().into_string().unwrap(),
                fs::read(entry.path())?,
            ))
        })
        .collect::<io::Result<_>>()?;
    assert_eq!(expected, after);
    Ok(())
}

#[test]
fn desktop_sources_take_literal_colors_from_the_theme() {
    fn scan(
        root: &Path,
        directory: &Path,
        inline_color: &regex::Regex,
        violations: &mut Vec<String>,
    ) {
        for item in fs::read_dir(directory).unwrap() {
            let item = item.unwrap();
            let path = item.path();
            if item.file_type().unwrap().is_dir() {
                scan(root, &path, inline_color, violations);
                continue;
            }
            let relative = path.strip_prefix(root).unwrap();
            if path.extension().is_none_or(|ext| ext != "rs")
                || matches!(
                    relative.to_str(),
                    Some(
                        "appearance/theme.rs"
                            | "appearance/palettes.rs"
                            | "appearance/model.rs"
                            | "appearance/tests.rs"
                            | "ui/colors.rs"
                    )
                )
            {
                continue;
            }
            for (line, text) in fs::read_to_string(&path).unwrap().lines().enumerate() {
                if inline_color.is_match(text) {
                    violations.push(format!("{}:{}: {text}", relative.display(), line + 1));
                }
            }
        }
    }
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let inline_color = regex::Regex::new(r"\b0x[0-9a-fA-F]{6}(?:[0-9a-fA-F]{2})?\b").unwrap();
    let mut violations = Vec::new();
    scan(&sources, &sources, &inline_color, &mut violations);
    violations.sort();
    assert!(
        violations.is_empty(),
        "Use a named appearance color:\n{}",
        violations.join("\n")
    );
}

#[test]
fn file_window_and_settings_colors_follow_the_release_in_each_palette() {
    // Expected colors come from the released application-appearance.ts grounds
    // and file-manager-tokens.css, including the dark sRGB mixes.
    let release: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/linux-0.4.1-palettes.json"
    ))
    .unwrap();
    for (name, palette) in [
        ("original", Palette::Original),
        ("paper", Palette::Paper),
        ("neutral", Palette::Neutral),
        ("slate", Palette::Slate),
        ("ink", Palette::Ink),
    ] {
        let prefs = Appearance {
            palette,
            ..Appearance::default()
        };
        for (mode, light) in [("light", true), ("dark", false)] {
            // GNOME's green device accent must leave file selection blue.
            let device = Device {
                accent: Some(0x358448),
                ..Device::default()
            };
            let colors = Colors::new(prefs, light, device);
            for (key, role) in [
                ("window", Color::Window),
                ("sidebar", Color::Sidebar),
                ("panel", Color::Panel),
                ("card", Color::Card),
                ("field", Color::Field),
                ("text", Color::Text),
                ("textMuted", Color::TextMuted),
                ("textSubtle", Color::TextSubtle),
                ("stripe", Color::Stripe),
                ("button", Color::Button),
                ("buttonHover", Color::ButtonHover),
                ("chrome", Color::Chrome),
                ("chromeBorder", Color::ChromeBorder),
            ] {
                let fill = resolve(role, prefs, device, colors);
                assert_eq!(
                    format!("#{:06x}", u32::from(fill) >> 8),
                    release[name][mode][key],
                    "{name} {mode} {key}"
                );
            }
            assert_eq!(active_selection(prefs, colors), 0x0a64d6);
        }
    }
}

#[test]
fn smart_search_mark_colors_follow_the_release_in_each_palette() {
    use crate::panel_search::Phase;
    let release: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/linux-0.4.1-palettes.json"
    ))
    .unwrap();
    for (name, palette) in [
        ("original", Palette::Original),
        ("paper", Palette::Paper),
        ("neutral", Palette::Neutral),
        ("slate", Palette::Slate),
        ("ink", Palette::Ink),
    ] {
        let prefs = Appearance {
            palette,
            ..Appearance::default()
        };
        for (mode, light) in [("light", true), ("dark", false)] {
            let device = Device::default();
            let colors = Colors::new(prefs, light, device);
            for (phase, key) in [
                (Phase::Off, "textSubtle"),
                (Phase::Ready, "indexReady"),
                (Phase::Unavailable, "indexProblem"),
                (Phase::Waiting, "indexBusy"),
                (Phase::Queued, "indexBusy"),
                (Phase::Reserved, "indexBusy"),
                (Phase::Battery, "indexBusy"),
                (Phase::Paused, "indexBusy"),
                (Phase::Pending, "indexBusy"),
                (Phase::ReaderUnavailable, "indexBusy"),
                (Phase::WatchUnavailable, "indexBusy"),
                (
                    Phase::Running(amplefile_core::IndexPhase::ReadingFiles),
                    "indexBusy",
                ),
            ] {
                let actual = resolve(phase.color(), prefs, device, colors);
                assert_eq!(
                    format!("#{:06x}", u32::from(actual) >> 8),
                    release[name][mode][key],
                    "{name} {mode} {key}"
                );
            }
        }
    }
}

#[test]
fn high_contrast_strengthens_field_edges_independently_of_card_edges() {
    let prefs = Appearance::default();
    let device = Device {
        contrast: true,
        ..Device::default()
    };
    for light in [true, false] {
        let colors = Colors::new(prefs, light, device);
        assert_eq!(
            resolve(Color::TextMuted, prefs, device, colors),
            resolve(Color::Text, prefs, device, colors)
        );
        assert_eq!(resolve(Color::Border, prefs, device, colors).a, 0.32);
        assert_eq!(resolve(Color::CardBorder, prefs, device, colors).a, 0.32);
        assert_eq!(resolve(Color::FieldBorder, prefs, device, colors).a, 0.50);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn gnome_font_name_keeps_the_family_and_ignores_portal_point_size() {
    assert_eq!(gnome_font_family("Adwaita Sans 11\n"), Some("Adwaita Sans"));
    assert_eq!(gnome_font_family("Inter 12.5"), Some("Inter"));
    assert_eq!(gnome_font_family("No such schema"), None);
}
