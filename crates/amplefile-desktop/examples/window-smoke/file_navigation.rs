//! Exercise real sidebar gestures, folder links and their context menu.
use super::*;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;

pub(super) fn scenario(evidence: &Path) -> Result<()> {
    let accessibility = atspi::Session::start()?;
    let center = |role, name| -> Result<(i32, i32)> {
        let (x, y, width, height) =
            accessibility.bounds_when(role, name, atspi::in_active_window)?;
        Ok((x + width / 2, y + height / 2))
    };
    let click_at = |(x, y): (i32, i32), button| -> Result<()> {
        xd(&["mousemove", &x.to_string(), &y.to_string(), "click", button])?;
        Ok(())
    };
    let open_menu = |role, name| click_at(center(role, name)?, "3");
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
    let terminal = evidence.join("record-terminal");
    let terminal_cwd = evidence.join("terminal-cwd");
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
    fs::write(
        &terminal,
        b"#!/bin/sh\nprintf '%s\\n' \"$PWD\" > \"$AMPLEFILE_TEST_TERMINAL_CWD\"\n",
    )?;
    fs::set_permissions(&terminal, fs::Permissions::from_mode(0o700))?;
    let terminal_picker = evidence.join("xdg-terminal-exec");
    fs::write(&terminal_picker, b"#!/bin/sh\nexit 1\n")?;
    fs::set_permissions(&terminal_picker, fs::Permissions::from_mode(0o700))?;
    let search_path = env::join_paths(
        std::iter::once(evidence.to_owned())
            .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>()),
    )?;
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
            .env("PATH", search_path)
            .env("TERMINAL", &terminal)
            .env("AMPLEFILE_TEST_TERMINAL_CWD", &terminal_cwd)
            .arg(&docs)
            .spawn()?,
        profile,
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^AmpleFile$"]).unwrap_or_default();
            !id.is_empty()
        },
        "Documents window",
    )?;
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    let list = Some((232, 110, 900, 400));
    let title = |name: &str| {
        let label = if name == "Recents" {
            "Recent files".to_owned()
        } else {
            format!("{name} contents")
        };
        accessibility.find_when(atspi::Role::Table, &label, atspi::in_active_window)?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let sidebar_center = |name: &str| -> Result<(i32, i32)> {
        let (x, y, width, height) =
            accessibility.bounds_when(atspi::Role::Button, name, |item| {
                Ok(atspi::inside(item, "Sidebar")? && atspi::in_active_window(item)?)
            })?;
        Ok((x + width / 2, y + height / 2))
    };
    let sidebar_click = |name, button| click_at(sidebar_center(name)?, button);
    let context_item = |label| {
        accessibility.bounds_when(atspi::Role::MenuItem, label, |item| {
            Ok(atspi::inside(item, "Context Menu")? && atspi::in_active_window(item)?)
        })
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
    let file_point = |name| -> Result<(i32, i32)> {
        let (x, y, _, height) =
            accessibility.bounds_when(atspi::Role::TableCell, name, atspi::in_active_window)?;
        Ok((x + 30, y + height / 2))
    };

    let (x, y, _, height) = accessibility.bounds_when(
        atspi::Role::TableRow,
        "Folder shortcut",
        atspi::in_active_window,
    )?;
    xd(&[
        "mousemove",
        &(x + 42).to_string(),
        &(y + height / 2).to_string(),
        "click",
        "--repeat",
        "2",
        "1",
    ])?;
    title("Workspace")?;
    xd(&["key", "ctrl+bracketleft"])?;
    title("Documents")?;
    click_at(file_point("Plain.txt")?, "1")?;
    let info = Some((950, 44, 1270, 300));
    label_position(&id, evidence, &["Plain.txt"], info)?;
    click_at(file_point("File shortcut")?, "3")?;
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
    xd(&["key", "ctrl+bracketleft"])?;
    title("Documents")?;
    click_at(file_point("Broken shortcut")?, "1")?;
    xd(&["key", "ctrl+Down"])?;
    label_position(&id, evidence, &["broken", "link"], None)?;
    title("Documents")?;

    sidebar_click("Workspace", "2")?;
    tabs(0, &[&docs, &added])?;
    xd(&["keydown", "Control_L"])?;
    let click = sidebar_click("Downloads", "1");
    xd(&["keyup", "Control_L"])?;
    click?;
    tabs(1, &[&docs, &downloads, &added])?;

    xd(&["key", "ctrl+Page_Up"])?;
    tabs(0, &[&docs, &downloads, &added])?;
    xd(&["key", "ctrl+t"])?;
    tabs(1, &[&docs, &docs, &downloads, &added])?;

    let added_row = |button| sidebar_click("Workspace", button);
    added_row("2")?;
    tabs(1, &[&docs, &docs, &added, &downloads, &added])?;
    xd(&["key", "ctrl+Page_Down"])?;
    sidebar_click("Downloads", "1")?;
    xd(&["key", "ctrl+bracketleft"])?;
    tabs(2, &[&docs, &docs, &added, &downloads, &added])?;
    xd(&["key", "ctrl+Page_Up"])?;
    tabs(1, &[&docs, &docs, &added, &downloads, &added])?;
    added_row("3")?;
    let (x, y, width, height) = context_item("Remove from Sidebar")?;
    click_at((x + width / 2, y + height / 2), "1")?;
    tabs(1, &[&docs, &docs, &home, &downloads, &home])?;
    assert_eq!(
        snapshot().expect("saved tabs")["tabs"][2]["forward"],
        json!([downloads.as_os_str().as_encoded_bytes()]),
        "a background tab retained forward history outside the removed place",
    );
    accessibility.find_when(
        atspi::Role::StatusBar,
        "Workspace was removed from the sidebar. The folder is still on your computer.",
        atspi::in_active_window,
    )?;

    sidebar_click("Connected Project", "3")?;
    for item in [
        "Customize Connected Folder",
        "Organize",
        "Open Terminal Here",
        "Disconnect…",
    ] {
        context_item(item)?;
    }
    let menu = window_words(&id, evidence)?;
    for removed in [
        "Get Info",
        "Show in System File Manager",
        "Copy Folder Path",
        "Refresh",
    ] {
        assert!(!menu.contains(removed), "unexpected {removed} in {menu}");
    }
    xd(&["key", "Escape"])?;
    click_at(file_point("Plain.txt")?, "1")?;
    let titlebar = Some((25, 0, 350, 38));
    let popup = Some((32, 24, 415, 510));
    click_row(&["View"], titlebar, "1")?;
    let (_, previous) = label_position(&id, evidence, &["Show", "Previous", "Tab"], popup)?;
    let (_, next) = label_position(&id, evidence, &["Show", "Next", "Tab"], popup)?;
    assert!(previous < next, "View menu tab commands are out of order");
    xd(&["key", "Escape"])?;

    click_at(file_point("Plain.txt")?, "1")?;
    click_row(&["File"], titlebar, "1")?;
    click_row(&["Open", "Terminal", "Here"], popup, "1")?;
    wait_until(
        || {
            fs::read_to_string(&terminal_cwd)
                .is_ok_and(|cwd| cwd.trim_end() == docs.to_string_lossy())
        },
        "File → Open Terminal Here used the folder shown with a file selected",
    )?;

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
    sidebar_click("Downloads", "1")?;
    title("Downloads")?;
    sidebar_click("Recents", "1")?;
    title("Recents")?;
    click_row(&["File"], titlebar, "1")?;
    click_row(&["New", "Window"], popup, "1")?;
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
        "New Window opened the folder underlying the front window’s Recents",
    )?;
    let mut new_id = String::new();
    wait_until(
        || {
            new_id = xd(&["search", "--onlyvisible", "--name", "^AmpleFile$"])
                .unwrap_or_default()
                .split_whitespace()
                .find(|window| *window != id)
                .unwrap_or_default()
                .to_owned();
            !new_id.is_empty()
        },
        "new Downloads window mapped",
    )?;
    xd(&["windowfocus", &new_id])?;
    wait_for_first_paint(&new_id)?;
    xd(&["key", "ctrl+shift+w"])?;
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
    title("Recents")?;
    sidebar_click("Downloads", "1")?;
    title("Downloads")?;
    xd(&["key", "ctrl+f"])?;
    fs::rename(&missing, home.join("Disconnected"))?;
    accessibility
        .find(atspi::Role::Entry, "Search Downloads")?
        .set_text(&accessibility.bus, "quasar")?;
    accessibility.activate(atspi::Role::ToggleButton, "All Connected Folders")?;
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
    let (_, heading) = center(atspi::Role::Heading, "Best Matches")?;
    let (_, project) = center(atspi::Role::ListItem, "Project.txt")?;
    let (_, archive) = center(atspi::Role::ListItem, "Archive.txt")?;
    assert!(heading < project && heading < archive);
    let best_matches = Some((237, 140, 940, 344));
    label_position(&id, evidence, &["Line", "1"], best_matches)?;
    label_position(&id, evidence, &["Connected", "Project"], best_matches)?;
    label_position(
        &id,
        evidence,
        &["items", "were", "skipped"],
        Some((229, 680, 939, 778)),
    )?;
    capture(&id, evidence, "cross-folder-search.png")?;
    xd(&["key", "Escape"])?;
    sidebar_click("Documents", "1")?;
    title("Documents")?;

    let plain = file_point("Plain.txt")?;
    let broken = file_point("Broken shortcut")?;
    let file_link = file_point("File shortcut")?;
    click_at(plain, "1")?;
    for point in [broken, file_link] {
        xd(&["keydown", "Control_L"])?;
        let click = click_at(point, "1");
        xd(&["keyup", "Control_L"])?;
        click?;
    }
    click_at(plain, "3")?;
    accessibility.activate(atspi::Role::MenuItem, "Copy Paths")?;
    let copied = if env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut command = Command::new("timeout");
        command.args(["3s", "wl-paste", "--type", "text", "--no-newline"]);
        String::from_utf8(run(command)?.stdout)?
    } else {
        let clipboard = clipboard::Clipboard::open()?;
        let mut copied = String::new();
        wait_until(
            || {
                copied = clipboard.read(b"UTF8_STRING").unwrap_or_default();
                !copied.is_empty()
            },
            "the Copy Paths selection on the clipboard",
        )?;
        copied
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

    click_at(plain, "3")?;
    accessibility.activate(atspi::Role::MenuItem, "New Folder with Selection (3 Items)")?;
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
    label_position(&id, evidence, &["Rename"], Some((390, 240, 890, 530)))?;
    xd(&["key", "Escape", "ctrl+z"])?;
    wait_until(
        || !group.exists() && expected.iter().all(|path| path.symlink_metadata().is_ok()),
        "one Undo returned the files and removed the grouping folder",
    )?;

    let (x, y, _, height) =
        accessibility.bounds_when(atspi::Role::TableRow, "Plain.txt", atspi::in_active_window)?;
    click_at((x + 42, y + height / 2), "1")?;
    accessibility.find_when(atspi::Role::TableRow, "Plain.txt", atspi::is_selected)?;
    xd(&["key", "ctrl+c"])?;
    let clipboard = clipboard::Clipboard::open()?;
    let uri = url::Url::from_file_path(docs.join("Plain.txt"))
        .map_err(|()| "The clipboard fixture needs an absolute path")?;
    let payload = format!("copy\n{uri}");
    wait_until(
        || {
            clipboard
                .read(b"x-special/gnome-copied-files")
                .is_ok_and(|copy| copy == payload)
        },
        "Copy placed only Plain.txt on the file clipboard",
    )?;
    let drop_zone = docs.join("Drop Zone");
    fs::create_dir(&drop_zone)?;
    xd(&["key", "ctrl+r"])?;
    open_menu(atspi::Role::TableRow, "Drop Zone")?;
    accessibility.activate(atspi::Role::MenuItem, "Paste Here")?;
    wait_until(
        || fs::read(drop_zone.join("Plain.txt")).is_ok_and(|data| data == b"Plain content"),
        "Paste Here copied the selected file into the clicked folder",
    )?;
    accessibility.find(atspi::Role::Heading, "Drop Zone")?;
    wait_until(
        || {
            matches!(
                accessibility.visible(atspi::Role::MenuItem, "Paste Here"),
                Ok(false)
            )
        },
        "the Paste Here menu closed",
    )?;
    open_menu(atspi::Role::TableRow, "Drop Zone")?;
    accessibility.activate(atspi::Role::MenuItem, "New Folder Here…")?;
    accessibility.find(atspi::Role::Dialog, "New Folder")?;
    let input = accessibility.find_when(atspi::Role::Entry, "Name", |input| {
        const FOCUSED: u32 = 1 << 12;
        let state: Vec<u32> = input.call("GetState", &())?;
        Ok(state.first().is_some_and(|bits| bits & FOCUSED != 0))
    })?;
    xd(&["key", "ctrl+a"])?;
    xd(&["type", "created"])?;
    wait_until(
        || {
            input
                .text(&accessibility.bus)
                .is_ok_and(|text| text == "created")
        },
        "the exact child folder name before submitting",
    )?;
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
    wait_until(
        || {
            matches!(
                accessibility.visible(atspi::Role::Dialog, "New Folder"),
                Ok(false)
            )
        },
        "the new-folder dialog closed",
    )?;
    click_at(sidebar_center("Documents")?, "3")?;
    accessibility.activate(atspi::Role::MenuItem, "Connect This Folder")?;
    registered(&docs)?;
    accessibility.find(atspi::Role::Button, "Customize")?;
    open_menu(atspi::Role::TableRow, "Drop Zone")?;
    accessibility.activate(atspi::Role::MenuItem, "Connect This Folder")?;
    registered(&drop_zone)?;
    title("Drop Zone")?;
    let registry = amplefile_core::Registry::load(prefs.parent().expect("fixture profile"))?;
    let recent_ids = [&drop_zone, &docs].map(|path| {
        registry
            .context(path)
            .expect("registered fixture")
            .id
            .as_str()
    });
    wait_until(
        || {
            fs::read(prefs.join("recent-connected-folders.json"))
                .ok()
                .and_then(|data| serde_json::from_slice::<Vec<String>>(&data).ok())
                .is_some_and(|ids| ids.iter().take(2).map(String::as_str).eq(recent_ids))
        },
        "Open Recent saved the visited Connected Folders in order",
    )?;
    sidebar_center("Drop Zone")?;
    let nested = drop_zone.join("Keyboard Target");
    let unreadable = nested.join("Unreadable");
    fs::create_dir_all(&unreadable)?;
    fs::write(unreadable.join("Recovered.txt"), b"recovered")?;
    fs::write(drop_zone.join(".Hidden Fixture.txt"), "a hidden file")?;
    xd(&["key", "ctrl+h", "ctrl+t"])?;
    label_position(&id, evidence, &["Fixture.txt"], list)?;
    assert_eq!(
        fs::read_to_string(prefs.join("show-hidden-files.json"))?.trim(),
        "true"
    );
    xd(&["key", "ctrl+f"])?;
    accessibility.find_when(atspi::Role::Entry, "Search Drop Zone", atspi::is_focused)?;
    xd(&["type", "Keyboard Target"])?;
    accessibility.find_when(atspi::Role::ListItem, "Keyboard Target", |item| {
        atspi::inside(item, "Search results")
    })?;
    accessibility.find_when(atspi::Role::StatusBar, "1 item", |item| {
        Ok(atspi::in_active_window(item)? && !atspi::inside(item, "Path")?)
    })?;
    xd(&["key", "ctrl+f"])?;
    accessibility.find_when(atspi::Role::Entry, "Search Drop Zone", atspi::is_focused)?;
    xd(&["key", "Down"])?;
    let (x, y, _, height) =
        accessibility.bounds_when(atspi::Role::ListItem, "Keyboard Target", |item| {
            Ok(atspi::inside(item, "Search results")? && atspi::is_selected(item)?)
        })?;
    accessibility.find_when(atspi::Role::StatusBar, "1 of 1 selected", |item| {
        Ok(atspi::in_active_window(item)? && !atspi::inside(item, "Path")?)
    })?;
    click_at((x + 42, y + height / 2), "1")?;
    accessibility.find_when(
        atspi::Role::Entry,
        "Search Drop Zone",
        atspi::in_active_window,
    )?;
    wait_until(
        || {
            snapshot().is_some_and(|saved| {
                saved["active"].as_u64().is_some_and(|active| {
                    saved["tabs"][active as usize]["location"]
                        == json!(drop_zone.as_os_str().as_encoded_bytes())
                })
            })
        },
        "clicking the keyboard target kept the search in Drop Zone",
    )?;
    xd(&["key", "Return"])?;
    title("Keyboard Target")?;

    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000))?;
    // Restore the fixture even if locating or opening the inaccessible folder fails.
    let permission_check = (|| -> Result<_> {
        let (x, y, _, height) = accessibility.bounds_when(
            atspi::Role::TableRow,
            "Unreadable",
            atspi::in_active_window,
        )?;
        click_at((x + 42, y + height / 2), "1")?;
        xd(&["key", "ctrl+Down"])?;
        title("Unreadable")?;
        let body = Some((230, 160, 955, 690));
        label_position(&id, evidence, &["Permission", "denied"], body)?;
        label_position(&id, evidence, &["Go", "to", "Enclosing", "Folder"], body)?;
        label_position(&id, evidence, &["Try", "Again"], body)
    })();
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o700))?;
    permission_check?;
    accessibility
        .find_when(atspi::Role::Button, "Try Again", |item| {
            atspi::inside(item, "Unreadable contents")
        })?
        .activate(&accessibility.bus)?;
    accessibility.find_when(
        atspi::Role::TableRow,
        "Recovered.txt",
        atspi::in_active_window,
    )?;

    click_row(&["Help"], titlebar, "1")?;
    label_position(&id, evidence, &["Shortcut", "Keys"], popup)?;
    label_position(&id, evidence, &["About", "AmpleFile"], popup)?;
    xd(&["key", "Escape"])?;

    let downloads_tab = center(atspi::Role::PageTab, "Downloads")?;
    click_at(downloads_tab, "3")?;
    for label in ["Close Tab", "Close Other Tabs", "Close Tabs to the Right"] {
        accessibility.find_when(atspi::Role::MenuItem, label, |item| {
            atspi::inside(item, "Context Menu")
        })?;
    }
    assert!(!accessibility.visible(atspi::Role::MenuItem, "Reopen Closed Tab")?);
    xd(&["key", "Escape"])?;
    let file = accessibility.find(atspi::Role::TableRow, "Recovered.txt")?;
    let (x, y, _, height) = file.screen_bounds(&accessibility.bus)?;
    drag_between(None, (x + 36, y + height / 2), downloads_tab)?;
    wait_until(
        || {
            !unreadable.join("Recovered.txt").exists()
                && fs::read(downloads.join("Recovered.txt"))
                    .is_ok_and(|bytes| bytes == b"recovered")
        },
        "dropping on a background tab moved the file to that tab's folder",
    )?;
    title("Unreadable")?;
    let count = snapshot()
        .and_then(|saved| saved["tabs"].as_array().map(Vec::len))
        .ok_or("Cannot read the folder tab count")?;
    let downloads_location = json!(downloads.as_os_str().as_encoded_bytes());
    click_at(downloads_tab, "2")?;
    wait_until(
        || {
            snapshot().is_some_and(|saved| {
                saved["tabs"].as_array().is_some_and(|tabs| {
                    tabs.len() + 1 == count
                        && tabs.iter().all(|tab| tab["location"] != downloads_location)
                })
            })
        },
        "middle-click closed the background Downloads tab",
    )?;
    title("Unreadable")?;
    println!("Folder links, tab insertion, sidebar removal, application menus and search passed.");
    Ok(())
}
