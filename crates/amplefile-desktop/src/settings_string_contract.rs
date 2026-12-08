//! Exact release copy at the native production render sites. The fixture keeps
//! the original source and line for each label or message.
use regex::Regex;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Deserialize)]
struct Release {
    groups: BTreeMap<String, Vec<ReleaseString>>,
}

#[derive(Deserialize)]
struct ReleaseString {
    text: String,
    locations: Vec<Location>,
}

#[derive(Deserialize)]
struct Location {
    file: String,
    line: usize,
}

#[derive(Deserialize)]
struct Exception {
    reason: String,
    strings: BTreeSet<String>,
}

fn modules(group: &str) -> &[&str] {
    match group {
        "shell" => &[
            "settings.rs",
            "settings_shell.rs",
            "settings_automations.rs",
        ],
        "appearance" => &[
            "settings_appearance.rs",
            "appearance/model.rs",
            "appearance/palettes.rs",
            "settings_shell.rs",
        ],
        "folderAppearance" => &[
            "customize.rs",
            "customize_accessibility.rs",
            "customize_appearance.rs",
            "customize_icons.rs",
            "customize_search.rs",
            "customize_worker.rs",
            "appearance/theme.rs",
            "panel_search.rs",
            "dialog.rs",
        ],
        "providers" => &["settings.rs", "settings_images.rs", "harness_setup.rs"],
        "models" => &[
            "settings_models.rs",
            "settings_images.rs",
            "settings.rs",
            "harness_setup.rs",
        ],
        "computer" => &["settings_computer.rs", "settings.rs"],
        "search" => &["settings_search.rs", "settings.rs"],
        "automations" => &[
            "settings_automations.rs",
            "settings_automation_detail.rs",
            "automation_progress.rs",
            "settings.rs",
        ],
        "commandLine" => &["settings_command_line.rs", "settings.rs"],
        "fileManager" => &["linux_integration.rs", "settings.rs"],
        "recentlyDeleted" => &["settings_deleted.rs", "settings.rs"],
        "shortcutKeys" => &["shortcuts.rs", "settings_shell.rs", "settings.rs"],
        "connectAi" => &["settings_connect_ai.rs", "harness_setup.rs"],
        "fileNames" => &["file_actions.rs", "dialog.rs", "path_entry.rs"],
        "versionHistory" => &[
            "history_panel.rs",
            "history_comparison.rs",
            "version_history.rs",
            "version_history_accessibility.rs",
            "dialog.rs",
        ],
        "delete" => &["file_delete_dialog.rs", "dialog.rs"],
        "conflict" => &["transfer_conflict_dialog.rs", "transfers.rs", "places.rs"],
        "goToFolder" => &["path_sheet.rs", "path_entry.rs"],
        _ => panic!("No native render module for {group}"),
    }
}

fn native_literals(source: &str, lexer: &Regex, interpolation: &Regex) -> BTreeSet<String> {
    let mut test_depth = 0;
    let mut test_item = false;
    let mut strings = BTreeSet::new();
    for node in lexer.find_iter(source).map(|m| m.as_str()) {
        match node {
            "#[cfg(test)]" => test_item = true,
            ";" if test_item && test_depth == 0 => test_item = false,
            "{" if test_item => test_depth += 1,
            "}" if test_depth > 0 => {
                test_depth -= 1;
                test_item = test_depth > 0;
            }
            literal if !test_item && literal.starts_with('"') => {
                if let Ok(text) = serde_json::from_str::<String>(literal) {
                    let text = interpolation.replace_all(&text, "{}");
                    strings.insert(text.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            _ => (),
        }
    }
    strings
}

#[test]
fn settings_and_dialog_render_sites_keep_the_released_copy() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = root.join("../../benchmarks/native/product-parity/settings");
    let expected: Release =
        serde_json::from_slice(&fs::read(fixture.join("release-strings.json")).unwrap()).unwrap();
    let exceptions: BTreeMap<String, Vec<Exception>> =
        serde_json::from_slice(&fs::read(fixture.join("string-exceptions.json")).unwrap()).unwrap();
    let lexer =
        Regex::new(r#"(?s)//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"|#\[cfg\(test\)\]|[{};]"#).unwrap();
    let interpolation = Regex::new(r"\{[^{}]*\}").unwrap();
    let mut differences = Vec::new();
    let mut checked = 0;
    for (group, entries) in expected.groups {
        let rendered: BTreeSet<_> = modules(&group)
            .iter()
            .flat_map(|file| {
                let source = fs::read_to_string(root.join("src").join(file)).unwrap();
                native_literals(&source, &lexer, &interpolation)
            })
            .collect();
        let pending: BTreeMap<_, _> = exceptions
            .get(&group)
            .into_iter()
            .flatten()
            .flat_map(|exception| {
                assert!(!exception.reason.trim().is_empty());
                exception
                    .strings
                    .iter()
                    .map(|text| (text.as_str(), exception.reason.as_str()))
            })
            .collect();
        for item in &entries {
            match (
                rendered.contains(&item.text),
                pending.contains_key(item.text.as_str()),
            ) {
                (true, false) => checked += 1,
                (false, true) => (),
                (true, true) => differences.push(format!(
                    "{group}: remove stale exception for {:?}",
                    item.text
                )),
                (false, false) => {
                    let first = &item.locations[0];
                    differences.push(format!(
                        "{group}: missing {:?} ({}, line {})",
                        item.text, first.file, first.line
                    ));
                }
            }
        }
        for copy in pending.keys() {
            if !entries.iter().any(|item| item.text == *copy) {
                differences.push(format!(
                    "{group}: exception no longer in the release fixture: {copy:?}"
                ));
            }
        }
    }
    assert!(
        checked >= 200,
        "Settings string coverage fell to {checked} checked literals"
    );
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
