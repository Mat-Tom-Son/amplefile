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
    page("Appearance")?;
    xd(&[
        "key", "--delay", "60", "Home", "Down", "Down", "Down", "Down", "Down", "Down",
    ])?;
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
    accessibility.find(atspi::Role::ToggleButton, "Turn Off Smart Search")?;
    capture(window, evidence, "settings-search.png")?;
    for (label, expected) in [
        ("Turn Off Smart Search", false),
        ("Turn On Smart Search", true),
    ] {
        accessibility.activate(atspi::Role::ToggleButton, label)?;
        wait_until(
            || amplefile_core::smart_search_master_enabled(profile).is_ok_and(|on| on == expected),
            label,
        )?;
    }
    page("Appearance")?;
    accessibility.find(atspi::Role::RadioButton, "Color Mode, Light")?;
    capture(window, evidence, "appearance-settings.png")?;
    let mode = |expected: &str| {
        fs::read(profile.join("native-window/appearance.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .is_some_and(|value| value["mode"] == expected)
    };
    accessibility.activate(atspi::Role::RadioButton, "Color Mode, Light")?;
    wait_until(|| mode("light"), "Light appearance saved")?;
    close()?;
    wait_until(
        || sample_color(window, 810, 753, [255, 255, 255]),
        "Light settings applied to the file window",
    )?;
    capture(window, evidence, "light-settings.png")?;
    open()?;
    page("Appearance")?;
    accessibility.activate(atspi::Role::RadioButton, "Color Mode, Dark")?;
    wait_until(|| mode("dark"), "Dark appearance saved")?;
    close()?;
    wait_until(
        || sample_color(window, 810, 753, [30, 30, 33]),
        "Dark settings restored",
    )?;
    Ok(())
}
