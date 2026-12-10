use super::*;

pub(super) fn scenario(
    accessibility: &atspi::Session,
    window: &str,
    evidence: &Path,
    profile: &Path,
    home: &Path,
) -> Result<()> {
    fs::create_dir_all(home.join(".codex/skills/amplefile"))?;
    let released_skill = home.join(".codex/skills/amplefile/SKILL.md");
    let released_text = "---\nname: amplefile\n---\nReleased Skill";
    fs::write(&released_skill, released_text)?;

    let open = || {
        xd(&["key", "ctrl+comma"])?;
        accessibility.find(atspi::Role::Button, "Close Settings")?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let close = || {
        xd(&["key", "Escape"])?;
        wait_until(
            || {
                accessibility
                    .visible(atspi::Role::Button, "Close Settings")
                    .is_ok_and(|visible| !visible)
            },
            "Settings dismissed",
        )?;
        assert!(!xd(&["getwindowname", window])?.is_empty());
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let page = |name| accessibility.activate(atspi::Role::PageTab, name);
    open()?;
    capture(window, evidence, "settings-models.png")?;
    // A page tab is one keyboard stop. Arrow keys navigate the Settings sections.
    let wait_for_page = |name: &str| -> Result<()> {
        let bus = &accessibility.bus;
        let mut observed = Vec::new();
        let result = wait_until(
            || {
                let Ok(items) = atspi::flat(bus) else {
                    return false;
                };
                observed.clear();
                for item in items {
                    let focused = item.is_focused(bus).unwrap_or(false);
                    let selected = item.has_role(bus, atspi::Role::PageTab).unwrap_or(false)
                        && item.is_selected(bus).unwrap_or(false);
                    if item.name == name && selected && focused {
                        return true;
                    }
                    if focused || selected {
                        observed.push((item.name, selected, focused));
                    }
                }
                false
            },
            &format!("the selected and focused Settings page {name}"),
        );
        if let Err(error) = result {
            let _ = capture(window, evidence, "settings-navigation-failure.png");
            return Err(format!("{error}. Selected and focused nodes: {observed:?}").into());
        }
        Ok(())
    };
    page("Appearance")?;
    wait_for_page("Appearance")?;
    for (key, name) in [
        ("Home", "Appearance"),
        ("Down", "AI Providers"),
        ("Down", "AI Models"),
        ("Down", "Computer Control"),
        ("Down", "Search"),
        ("Down", "Automations"),
        ("Down", "Command Line"),
    ] {
        xd(&["key", "--clearmodifiers", "--delay", "40", key])?;
        wait_for_page(name)?;
    }
    accessibility.find(atspi::Role::Button, "Add to Terminal")?;
    capture(window, evidence, "settings-command-line.png")?;
    accessibility.activate(atspi::Role::Button, "Add to Terminal")?;
    wait_until(
        || home.join(".local/bin/amplefile-native").is_file(),
        "Install Command",
    )?;
    accessibility.activate(atspi::Role::Button, "Add Codex Skill")?;
    wait_until(
        || {
            home.join(".codex/skills/amplefile-native/SKILL.md")
                .is_file()
        },
        "install outside-agent Codex Skill",
    )?;
    assert_eq!(fs::read_to_string(released_skill)?, released_text);
    capture(window, evidence, "settings-installed.png")?;
    page("Search")?;
    accessibility.find(atspi::Role::ToggleButton, "Smart Search")?;
    capture(window, evidence, "settings-search.png")?;
    for expected in [false, true] {
        accessibility.activate_toggle("Smart Search", !expected)?;
        wait_until(
            || amplefile_core::smart_search_master_enabled(profile).is_ok_and(|on| on == expected),
            &format!("Smart Search saved as {expected}"),
        )?;
    }
    page("Appearance")?;
    accessibility.find(atspi::Role::Button, "Color Mode")?;
    capture(window, evidence, "appearance-settings.png")?;
    let mode = |expected: &str| {
        fs::read(profile.join("native-window/appearance.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .is_some_and(|value| value["mode"] == expected)
    };
    accessibility.select_menu_option("Color Mode", "Light")?;
    wait_until(|| mode("light"), "Light appearance saved")?;
    close()?;
    wait_until(
        || sample_color(window, 810, 753, [255, 255, 255], 0),
        "Light settings applied to the file window",
    )?;
    capture(window, evidence, "light-settings.png")?;
    open()?;
    page("Appearance")?;
    accessibility.select_menu_option("Color Mode", "Dark")?;
    wait_until(|| mode("dark"), "Dark appearance saved")?;
    close()?;
    wait_until(
        || sample_color(window, 810, 753, [30, 30, 33], 0),
        "Dark settings restored",
    )?;
    Ok(())
}
