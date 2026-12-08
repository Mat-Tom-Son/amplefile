//! Context menus are opened with real X11 pointer input. The copied text is real
//! clipboard data and clipboard Paste uses the normal transfer lane.
use super::*;

pub fn scenario(evidence: &Path) -> Result<()> {
    let accessibility = atspi::Session::start()?;
    let home = evidence.join("home");
    let docs = home.join("Documents");
    let ordinary = docs.join("Ordinary Folder");
    let profile = evidence.join("profile");
    fs::create_dir_all(&ordinary)?;
    fs::create_dir_all(home.join("config"))?;
    fs::write(
        home.join("config/user-dirs.dirs"),
        "XDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n",
    )?;
    fs::write(docs.join("Source.txt"), b"clipboard bytes\n")?;
    previously_onboarded(&profile)?;
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing binary directory")?
        .join("amplefile-desktop");
    let _app = WindowProcess(
        Command::new(bin)
            .env_remove("WAYLAND_DISPLAY")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .arg(&docs)
            .spawn()?,
        profile.clone(),
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^Documents"]).unwrap_or_default();
            !id.is_empty()
        },
        "Standard Folder window",
    )?;
    xd(&["windowfocus", &id])?;
    let click = |words: &[&str]| click_label(&id, evidence, words, None);
    let open_background =
        |folder: &str| open_file_list_background(&accessibility, &format!("{folder} contents"));
    let menu_position = |label| -> Result<i32> {
        let item = accessibility.find(atspi::Role::MenuItem, label)?;
        let (_, y, _, _) = item.screen_bounds(&accessibility.bus)?;
        Ok(y)
    };
    open_background("Documents")?;
    let labels = [
        "Open in New Tab",
        "Open in New Window",
        "Open Terminal Here",
        "Copy Folder Path",
        "Get Info",
        "New Folder Here…",
        "Refresh",
        "Connect This Folder",
    ];
    let mut previous = None;
    for label in labels {
        let y = menu_position(label)?;
        assert!(
            previous.is_none_or(|prior| prior < y),
            "{label} appeared out of order"
        );
        previous = Some(y);
    }
    capture(&id, evidence, "empty-clipboard.png")?;
    xd(&["key", "Escape"])?;
    click_label_in(
        &id,
        evidence,
        &["Ordinary", "Folder"],
        None,
        Some((230, 119, 510, 204)),
        "1",
    )?;
    xd(&["key", "ctrl+Down"])?;
    label_position(&id, evidence, &["This", "folder", "is", "empty"], None)?;
    xd(&["key", "ctrl+v"])?;
    label_position(&id, evidence, &["before", "pasting"], None)?;
    label_position(&id, evidence, &["This", "folder", "is", "empty"], None)?;
    xd(&["key", "ctrl+bracketleft"])?;
    click_label_in(
        &id,
        evidence,
        &["Source.txt"],
        None,
        Some((230, 119, 510, 204)),
        "3",
    )?;
    click(&["Get", "Info"])?;
    label_position(&id, evidence, &["Source.txt"], Some((950, 45, 1260, 280)))?;
    xd(&["key", "ctrl+c"])?;
    click_label_in(
        &id,
        evidence,
        &["Ordinary", "Folder"],
        None,
        Some((230, 119, 510, 204)),
        "1",
    )?;
    xd(&["key", "ctrl+Down"])?;
    wait_until(
        || xd(&["getwindowname", &id]).is_ok_and(|s| s == "Ordinary Folder — AmpleFile"),
        "ordinary folder",
    )?;
    label_position(&id, evidence, &["This", "folder", "is", "empty"], None)?;
    accessibility.activate(atspi::Role::Button, "New Folder…")?;
    accessibility.find(atspi::Role::Dialog, "New Folder")?;
    accessibility.find_when(atspi::Role::Entry, "Name", |entry| {
        // ATSPI_STATE_FOCUSED
        let state: Vec<u32> = entry.call("GetState", &())?;
        Ok(state.first().is_some_and(|bits| bits & (1 << 12) != 0))
    })?;
    xd(&["key", "ctrl+a"])?;
    xd(&["type", "Created"])?;
    xd(&["key", "Return"])?;
    wait_until(
        || ordinary.join("Created").is_dir(),
        "new folder from the empty state",
    )?;
    wait_until(
        || {
            accessibility
                .visible(atspi::Role::Dialog, "New Folder")
                .is_ok_and(|open| !open)
        },
        "New Folder dismissed",
    )?;
    open_background("Ordinary Folder")?;
    let new_y = menu_position("New Folder Here…")?;
    let paste_y = menu_position("Paste Here")?;
    let refresh_y = menu_position("Refresh")?;
    assert!(new_y < paste_y && paste_y < refresh_y);
    assert!(!accessibility.visible(atspi::Role::MenuItem, "Add Files Here…")?);
    let menu_text = crate::window_words(&id, evidence)?;
    assert!(!menu_text.contains("Add Files Here"));
    capture(&id, evidence, "file-clipboard.png")?;
    accessibility.activate(atspi::Role::MenuItem, "Paste Here")?;
    wait_until(
        || fs::read(ordinary.join("Source.txt")).is_ok_and(|b| b == b"clipboard bytes\n"),
        "Paste Here copied the file",
    )?;
    accessibility.find(atspi::Role::ListItem, "Source.txt")?;
    open_background("Ordinary Folder")?;
    accessibility.activate(atspi::Role::MenuItem, "Connect This Folder")?;
    wait_until(
        || {
            amplefile_core::Registry::load(&profile)
                .is_ok_and(|r| r.folders().iter().any(|f| f.root == ordinary))
        },
        "Connect This Folder",
    )?;
    accessibility.find(atspi::Role::Button, "Customize")?;
    open_background("Ordinary Folder")?;
    menu_position("New Folder Here…")?;
    capture(&id, evidence, "connected.png")?;
    xd(&["key", "Escape"])?;
    click_label_in(
        &id,
        evidence,
        &["Created"],
        None,
        Some((230, 119, 510, 210)),
        "1",
    )?;
    xd(&["key", "ctrl+Down"])?;
    wait_until(
        || xd(&["getwindowname", &id]).is_ok_and(|s| s == "Created — AmpleFile"),
        "subfolder inside a Connected Folder",
    )?;
    open_background("Created")?;
    accessibility.activate(atspi::Role::MenuItem, "Connect This Folder")?;
    let nested = ordinary.join("Created");
    wait_until(
        || {
            amplefile_core::Registry::load(&profile)
                .is_ok_and(|r| r.folders().iter().any(|f| f.root == nested))
        },
        "nested Connected Folder registration",
    )?;
    fs::write(
        evidence.join("background-menu.json"),
        serde_json::to_vec_pretty(&json!({
            "standardFolderMenu": true,
            "ordinaryFolderMenu": true,
            "connectedFolderMenu": true,
            "nestedFolderConnectedFromItsBackground": true,
            "entryGetInfo": true,
            "emptyStateCreatesFolder": true,
            "emptyStatePreservedOnPasteFailure": true,
            "pasteHereCopiedTheFile": true,
            "addFilesHereAbsent": true
        }))?,
    )?;
    Ok(())
}
