//! Exercise real sidebar gestures, folder links and their context menu.
use super::*;
use std::collections::BTreeSet;

pub(super) fn scenario(evidence: &Path) -> Result<()> {
    let home = evidence.join("home");
    let config = evidence.join("config");
    let profile = evidence.join("profile");
    let prefs = profile.join("native-window");
    let docs = home.join("Documents");
    let downloads = home.join("Downloads");
    let added = home.join("Workspace");
    let connected = home.join("Connected Project");
    let other = home.join("Archive");
    let missing = home.join("Missing");
    let original = added.join("Original.txt");
    for folder in [
        &docs, &downloads, &added, &connected, &other, &missing, &config,
    ] {
        fs::create_dir_all(folder)?;
    }
    fs::write(
        config.join("user-dirs.dirs"),
        "XDG_DOCUMENTS_DIR=\"$HOME/Documents\"\nXDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\n",
    )?;
    fs::write(&original, b"Original content")?;
    fs::write(docs.join("Plain.txt"), b"Plain content")?;
    symlink(&added, docs.join("Folder shortcut"))?;
    symlink(&original, docs.join("File shortcut"))?;
    symlink(added.join("Missing"), docs.join("Broken shortcut"))?;
    previously_onboarded(&profile)?;
    fs::write(
        prefs.join("sidebar-folders.json"),
        serde_json::to_vec(&[&added])?,
    )?;
    let project = amplefile_core::Registry::connect(&profile, &connected)?;
    let archive = amplefile_core::Registry::connect(&profile, &other)?;
    amplefile_core::Registry::connect(&profile, &missing)?;
    fs::write(
        connected.join("Project.txt"),
        "The quasar telescope is ready.",
    )?;
    fs::write(other.join("Archive.txt"), "An archived quasar observation.")?;
    amplefile_core::set_smart_search_master(&profile, true)?;
    for folder in [&project, &archive] {
        amplefile_core::set_smart_search_enabled(&profile, folder, true)?;
        amplefile_core::refresh_smart_search(&profile, folder)?;
    }

    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing binary directory")?
        .join("amplefile-desktop");
    let _app = WindowProcess(
        Command::new(bin)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_HOME", evidence.join("data"))
            .env("XDG_CACHE_HOME", evidence.join("cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .arg(&docs)
            .spawn()?,
        profile,
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^Documents"]).unwrap_or_default();
            !id.is_empty()
        },
        "Documents window",
    )?;
    xd(&["windowfocus", &id])?;
    let sidebar = Some((0, 80, 229, 660));
    let list = Some((232, 110, 900, 400));
    let title = |name: &str| {
        wait_until(
            || {
                xd(&["getwindowname", &id])
                    .is_ok_and(|title| title == format!("{name} — AmpleFile"))
            },
            name,
        )
    };
    let snapshot = || {
        fs::read(prefs.join("tabs.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
    };
    let tabs = |active, paths: &[&Path]| {
        let expected: Vec<_> = paths
            .iter()
            .map(|p| json!(p.as_os_str().as_encoded_bytes()))
            .collect();
        wait_until(
            || {
                snapshot().is_some_and(|data| {
                    data["active"] == json!(active)
                        && data["tabs"].as_array().is_some_and(|tabs| {
                            tabs.iter().map(|tab| &tab["location"]).eq(expected.iter())
                        })
                })
            },
            "saved tab locations in visual order",
        )
    };
    let click_row =
        |words: &[&str], region, button| click_label_in(&id, evidence, words, None, region, button);

    let (x, y) = label_position(&id, evidence, &["Folder", "shortcut"], list)?;
    xd(&[
        "mousemove",
        "--window",
        &id,
        &x.to_string(),
        &y.to_string(),
        "click",
        "--repeat",
        "2",
        "1",
    ])?;
    title("Workspace")?;
    xd(&["key", "alt+Left"])?;
    title("Documents")?;
    click_row(&["Plain.txt"], list, "1")?;
    let info = Some((950, 44, 1270, 300));
    label_position(&id, evidence, &["Plain.txt"], info)?;
    click_row(&["File", "shortcut"], list, "3")?;
    label_position(&id, evidence, &["File", "shortcut"], info)?;
    label_position(&id, evidence, &["Get", "Info"], list)?;
    let menu = window_words(&id, evidence)?.to_ascii_lowercase();
    for removed in ["attach to chat", "add files here", "ctrl+i", "ctrl + i"] {
        assert!(!menu.contains(removed), "unexpected menu text: {menu}");
    }
    click_row(&["Show", "Original"], list, "1")?;
    title("Workspace")?;
    wait_until(
        || {
            snapshot().is_some_and(|data| {
                data["tabs"][0]["view"]["selected"]
                    == json!([original.as_os_str().as_encoded_bytes()])
            })
        },
        "Show Original selected the original file",
    )?;
    xd(&["key", "alt+Left"])?;
    title("Documents")?;
    click_row(&["Broken", "shortcut"], list, "1")?;
    xd(&["key", "ctrl+Down"])?;
    label_position(&id, evidence, &["broken", "link"], None)?;
    title("Documents")?;

    click_row(&["Workspace"], sidebar, "2")?;
    tabs(0, &[&docs, &added])?;
    let (x, y) = label_position(&id, evidence, &["Downloads"], sidebar)?;
    xd(&["keydown", "Control_L"])?;
    let click = xd(&[
        "mousemove",
        "--window",
        &id,
        &x.to_string(),
        &y.to_string(),
        "click",
        "1",
    ]);
    xd(&["keyup", "Control_L"])?;
    click?;
    tabs(1, &[&docs, &downloads, &added])?;

    xd(&["key", "ctrl+Page_Up"])?;
    tabs(0, &[&docs, &downloads, &added])?;
    xd(&["key", "ctrl+t"])?;
    tabs(1, &[&docs, &docs, &downloads, &added])?;

    let (x, y) = label_position(&id, evidence, &["Workspace"], sidebar)?;
    let added_row = |button| {
        xd(&[
            "mousemove",
            "--window",
            &id,
            &x.to_string(),
            &y.to_string(),
            "click",
            button,
        ])
    };
    added_row("2")?;
    tabs(1, &[&docs, &docs, &added, &downloads, &added])?;
    xd(&["key", "ctrl+Page_Down"])?;
    click_row(&["Downloads"], sidebar, "1")?;
    xd(&["key", "alt+Left"])?;
    tabs(2, &[&docs, &docs, &added, &downloads, &added])?;
    xd(&["key", "ctrl+Page_Up"])?;
    added_row("3")?;
    click_row(&["Remove", "from", "Sidebar"], None, "1")?;
    tabs(1, &[&docs, &docs, &home, &downloads, &home])?;
    assert_eq!(
        snapshot().expect("saved tabs")["tabs"][2]["forward"],
        json!([downloads.as_os_str().as_encoded_bytes()]),
        "a background tab retained forward history outside the removed place",
    );
    label_position(&id, evidence, &["removed", "from", "the", "sidebar"], None)?;

    click_row(&["Connected", "Project"], sidebar, "3")?;
    label_position(&id, evidence, &["Organize"], None)?;
    let menu = window_words(&id, evidence)?;
    for item in [
        "Customize Connected Folder",
        "Organize",
        "Open Terminal Here",
        "Disconnect",
    ] {
        assert!(menu.contains(item), "missing {item} in {menu}");
    }
    for removed in [
        "Get Info",
        "Show in System File Manager",
        "Copy Folder Path",
        "Refresh",
    ] {
        assert!(!menu.contains(removed), "unexpected {removed} in {menu}");
    }
    xd(&["key", "Escape"])?;
    click_row(&["Plain.txt"], list, "1")?;
    let titlebar = Some((25, 0, 350, 38));
    let popup = Some((32, 39, 415, 510));
    click_row(&["View"], titlebar, "1")?;
    let (_, previous) = label_position(&id, evidence, &["Show", "Previous", "Tab"], popup)?;
    let (_, next) = label_position(&id, evidence, &["Show", "Next", "Tab"], popup)?;
    assert!(previous < next, "View menu tab commands are out of order");
    xd(&["key", "Escape"])?;

    click_row(&["Edit"], titlebar, "1")?;
    click_row(&["Select", "All"], popup, "1")?;
    label_position(&id, evidence, &["4", "Items", "Selected"], info)?;

    click_row(&["File"], titlebar, "1")?;
    label_position(&id, evidence, &["Close", "Window"], popup)?;
    let menu = window_words(&id, evidence)?;
    for extra in [
        "Open Folder…",
        "New Folder…",
        "New File…",
        "Save Checkpoint",
    ] {
        assert!(!menu.contains(extra), "unexpected {extra} in {menu}");
    }
    xd(&["key", "Escape"])?;
    click_row(&["Downloads"], sidebar, "1")?;
    title("Downloads")?;
    xd(&["key", "ctrl+n"])?;
    let windows = || {
        fs::read(prefs.join("windows.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
    };
    wait_until(
        || {
            let Some(windows) = windows() else {
                return false;
            };
            let Some(front) = windows["front"].as_str().filter(|id| *id != "primary") else {
                return false;
            };
            fs::read(prefs.join(format!("tabs-{front}.json")))
                .ok()
                .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                .is_some_and(|tabs| {
                    tabs["tabs"][0]["location"] == json!(downloads.as_os_str().as_encoded_bytes())
                })
        },
        "New Window opened at the front window’s folder",
    )?;
    let mut new_id = String::new();
    wait_until(
        || {
            new_id = xd(&["search", "--onlyvisible", "--name", "^Downloads"])
                .unwrap_or_default()
                .split_whitespace()
                .find(|window| *window != id)
                .unwrap_or_default()
                .to_owned();
            !new_id.is_empty()
        },
        "new Downloads window was painted",
    )?;
    xd(&["windowfocus", &new_id, "key", "ctrl+shift+w"])?;
    wait_until(
        || {
            windows().is_some_and(|data| {
                data["windows"]
                    .as_array()
                    .is_some_and(|rows| rows.len() == 1 && rows[0]["id"] == "primary")
            })
        },
        "Close Window closed the new file window",
    )?;
    xd(&["windowfocus", &id])?;
    title("Downloads")?;
    xd(&["key", "ctrl+f"])?;
    click_row(&["All", "Connected", "Folders"], None, "1")?;
    wait_until(
        || {
            snapshot().is_some_and(|data| {
                let Some(index) = data["active"].as_u64() else {
                    return false;
                };
                data["tabs"]
                    .get(index as usize)
                    .is_some_and(|tab| tab["view"]["search_scope"] == "allConnectedFolders")
                    && data["tabs"][0]["view"]["search_scope"] == "here"
            })
        },
        "search scope is saved independently in each tab",
    )?;
    click_row(&["Names", "and", "File", "Text"], None, "1")?;
    fs::rename(&missing, home.join("Disconnected"))?;
    xd(&["type", "quasar"])?;
    let results = Some((232, 145, 940, 760));
    let (_, heading) = label_position(&id, evidence, &["Best", "Matches"], results)?;
    let (_, project) = label_position(&id, evidence, &["Project.txt"], results)?;
    let (_, archive) = label_position(&id, evidence, &["Archive.txt"], results)?;
    assert!(heading < project && heading < archive);
    label_position(&id, evidence, &["Line", "1"], results)?;
    label_position(&id, evidence, &["Connected", "Project"], results)?;
    label_position(&id, evidence, &["items", "were", "skipped"], None)?;
    capture(&id, evidence, "cross-folder-search.png")?;
    xd(&["key", "Escape"])?;
    click_row(&["Documents"], sidebar, "1")?;
    title("Documents")?;

    let at = |(x, y): (u32, u32), button| {
        xd(&[
            "mousemove",
            "--window",
            &id,
            &x.to_string(),
            &y.to_string(),
            "click",
            button,
        ])
    };
    let plain = label_position(&id, evidence, &["Plain.txt"], list)?;
    let broken = label_position(&id, evidence, &["Broken", "shortcut"], list)?;
    let file_link = label_position(&id, evidence, &["File", "shortcut"], list)?;
    at(plain, "1")?;
    for point in [broken, file_link] {
        xd(&["keydown", "Control_L"])?;
        let click = at(point, "1");
        xd(&["keyup", "Control_L"])?;
        click?;
    }
    at(plain, "3")?;
    let paths_menu = Some((
        plain.0.saturating_sub(18),
        plain.1,
        plain.0 + 260,
        plain.1 + 100,
    ));
    click_row(&["Copy", "Paths"], paths_menu, "1")?;
    let copied = if env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut command = Command::new("timeout");
        command.args(["3s", "wl-paste", "--type", "text", "--no-newline"]);
        String::from_utf8(run(command)?.stdout)?
    } else {
        clipboard::Clipboard::open()?.text()?
    };
    let expected: BTreeSet<_> = ["Broken shortcut", "File shortcut", "Plain.txt"]
        .into_iter()
        .map(|name| docs.join(name))
        .collect();
    assert_eq!(copied.lines().count(), 3);
    assert_eq!(
        copied.lines().map(PathBuf::from).collect::<BTreeSet<_>>(),
        expected
    );

    at(plain, "3")?;
    click_row(&["New", "Folder", "with", "Selection"], None, "1")?;
    let group = docs.join("New Folder With Items");
    wait_until(
        || {
            expected.iter().all(|path| {
                group
                    .join(path.file_name().unwrap())
                    .symlink_metadata()
                    .is_ok()
            })
        },
        "New Folder with Selection moved all selected entries",
    )?;
    label_position(&id, evidence, &["Rename"], None)?;
    xd(&["key", "Escape", "ctrl+z"])?;
    wait_until(
        || !group.exists() && expected.iter().all(|path| path.symlink_metadata().is_ok()),
        "one Undo returned the files and removed the grouping folder",
    )?;

    click_row(&["Plain.txt"], list, "1")?;
    xd(&["key", "ctrl+c"])?;
    let drop_zone = docs.join("Drop Zone");
    fs::create_dir(&drop_zone)?;
    xd(&["key", "ctrl+r"])?;
    let destination = label_position(&id, evidence, &["Drop", "Zone"], list)?;
    let folder_menu = Some((
        destination.0.saturating_sub(10),
        destination.1,
        destination.0 + 384,
        780,
    ));
    at(destination, "3")?;
    click_row(&["Paste", "Here"], folder_menu, "1")?;
    wait_until(
        || fs::read(drop_zone.join("Plain.txt")).is_ok_and(|data| data == b"Plain content"),
        "Paste Here copied the selected file into the clicked folder",
    )?;
    at(destination, "3")?;
    click_row(&["New", "Folder", "Here"], folder_menu, "1")?;
    xd(&["key", "ctrl+a"])?;
    xd(&["type", "created"])?;
    xd(&["key", "Return"])?;
    wait_until(
        || drop_zone.join("created").is_dir(),
        "New Folder Here created inside the clicked folder",
    )?;

    let registered = |path: &Path| {
        let profile = prefs.parent().expect("fixture profile");
        wait_until(
            || {
                amplefile_core::Registry::load(profile)
                    .is_ok_and(|registry| registry.folders().iter().any(|f| f.root == path))
            },
            "Connect This Folder registered the clicked folder",
        )
    };
    click_row(&["Documents"], sidebar, "3")?;
    click_row(
        &["Connect", "This", "Folder"],
        Some((25, 200, 500, 540)),
        "1",
    )?;
    registered(&docs)?;
    click_row(&["Drop", "Zone"], list, "3")?;
    click_row(
        &["Connect", "This", "Folder"],
        Some((230, 155, 780, 700)),
        "1",
    )?;
    registered(&drop_zone)?;
    title("Drop Zone")?;
    label_position(&id, evidence, &["Drop", "Zone"], sidebar)?;
    fs::create_dir(drop_zone.join("Keyboard Target"))?;
    fs::write(drop_zone.join(".Hidden Fixture.txt"), "a hidden file")?;
    xd(&["key", "ctrl+h", "ctrl+t"])?;
    label_position(&id, evidence, &["Fixture.txt"], list)?;
    assert_eq!(
        fs::read_to_string(prefs.join("show-hidden-files.json"))?.trim(),
        "true"
    );
    xd(&["key", "ctrl+f"])?;
    xd(&["type", "Keyboard Target"])?;
    let search_rows = Some((230, 203, 920, 650));
    label_position(&id, evidence, &["Keyboard", "Target"], search_rows)?;
    xd(&["key", "ctrl+f"])?;
    label_position(&id, evidence, &["Keyboard", "Target"], search_rows)?;
    xd(&["key", "Down"])?;
    label_position(&id, evidence, &["selected"], Some((745, 741, 955, 794)))?;
    click_row(&["Keyboard", "Target"], search_rows, "1")?;
    title("Drop Zone")?;
    xd(&["key", "Return"])?;
    title("Keyboard Target")?;
    println!("Folder links, tab insertion, sidebar removal, application menus and search passed.");
    Ok(())
}
