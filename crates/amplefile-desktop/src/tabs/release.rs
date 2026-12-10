use super::*;
use serde_json::Value;
use std::path::Component;

fn restore(
    stored: &Value,
    panel: Option<bool>,
    resolve: impl Fn(&Value) -> Option<PathBuf>,
) -> Option<SavedTabs> {
    let stored_active = stored["active"].as_u64().unwrap_or(0);
    let mut active = 0;
    let mut tabs = Vec::new();
    let history = |entries: &[Value]| {
        entries
            .iter()
            .filter_map(&resolve)
            .map(|path| SavedPlace::from_place(&Location::Folder(path)))
            .collect()
    };
    for (index, tab) in stored["tabs"].as_array()?.iter().enumerate() {
        let Some(path) = resolve(&tab["location"]) else {
            continue;
        };
        if tabs.len() == TAB_LIMIT {
            break;
        }
        active += usize::from((index as u64) < stored_active);
        let mut saved = SavedTab::at(&path);
        if let Some(entries) = tab["back"].as_array() {
            saved.back = history(&entries[entries.len().saturating_sub(20)..]);
        }
        if let Some(entries) = tab["forward"].as_array() {
            // Rust uses a stack for forward navigation.
            saved.forward = history(&entries[..entries.len().min(20)]);
            saved.forward.reverse();
        }
        saved.recents = tab["view"] == "recents";
        saved.trash = (tab["view"] == "trash").then(trash::SavedTrash::default);
        saved.view.panel = panel;
        tabs.push(saved);
    }
    (!tabs.is_empty()).then(|| SavedTabs {
        version: 1,
        active: active.min(tabs.len() - 1),
        show_bar: stored["showTabBar"] == true,
        tabs,
        ..Default::default()
    })
}

pub(crate) fn seed(state: &Path, session: &Path, slot: u32) {
    if session.exists() {
        return;
    }
    let storage = |key: &str| crate::appearance::legacy::value(state, key).ok().flatten();
    let Some(stored) = storage(&format!("tabs-{slot}")) else {
        return;
    };
    let panel = storage("folder-panel").and_then(|value| value.as_bool());
    let registry = amplefile_core::Registry::load(state).ok();
    let standard = crate::sidebar::standard_folders();
    let resolve = |location: &Value| {
        let relative = location["path"].as_str()?;
        if relative.len() > 4096 || relative.contains('\0') {
            return None;
        }
        let relative = Path::new(relative);
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return None;
        }
        let place = &location["place"];
        let id = place["id"].as_str()?;
        let root = match place["kind"].as_str()? {
            "connected-folder" => registry
                .as_ref()?
                .folders()
                .iter()
                .find(|folder| folder.id == id)?
                .root
                .clone(),
            "standard" if id == "computer" => PathBuf::from("/"),
            "standard" if id.starts_with("added-") => {
                crate::sidebar::AddedFolders::released_place(state, id)?
            }
            "standard" => standard.iter().find(|(_, _, kind)| *kind == id)?.0.clone(),
            _ => return None,
        };
        let path = if relative.as_os_str().is_empty() {
            root
        } else {
            root.join(relative)
        };
        path.is_dir().then_some(path)
    };
    if let Some(tabs) = restore(&stored, panel, resolve)
        && let Err(error) = preferences::write(session, &tabs)
    {
        eprintln!("Could not keep released folder tabs: {error}");
    }
}

#[cfg(test)]
#[test]
fn restores_active_tab_and_forward_order_when_a_released_location_is_gone() {
    let stored = serde_json::json!({"active": 2, "showTabBar": true, "tabs": [
        {"location": "/lab", "forward": ["/next", "/later"]},
        {"location": null},
        {"location": "/docs", "view": "recents"}
    ]});
    let tabs = restore(&stored, Some(false), |value| {
        value.as_str().map(PathBuf::from)
    })
    .unwrap();
    assert_eq!(tabs.active, 1);
    assert!(tabs.show_bar);
    assert_eq!(tabs.tabs[1].path(), Path::new("/docs"));
    assert!(tabs.tabs[1].recents);
    assert_eq!(tabs.tabs[1].view.panel, Some(false));
    assert!(matches!(
        tabs.tabs[0].forward.last().and_then(SavedPlace::read),
        Some(Location::Folder(path)) if path == Path::new("/next")
    ));
}
