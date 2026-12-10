//! Same-window Trash with real files, tab history, selection and confirmation.
use super::*;
use amplefile_host::{HostClient, WindowAction};
use amplefile_platform::system_trash::Listing;

fn activate_file_window(app: &WindowProcess, evidence: &Path, place: &str) -> Result<String> {
    let id = app.file_window("^AmpleFile$")?;
    xd(&["windowactivate", "--sync", &id])?;
    wait_for_first_paint(&id)?;
    window_place(&id, evidence, place)?;
    Ok(id)
}
fn listing(host: &HostClient) -> Result<Listing> {
    Ok(serde_json::from_value(
        host.window_action(WindowAction::ListTrash)?,
    )?)
}
fn only_owned(host: &HostClient, originals: &[PathBuf]) -> Result<()> {
    let entries = listing(host)?;
    if entries.stray_records != 0
        || entries.truncated
        || entries.total_items != originals.len()
        || entries.items.iter().any(|i| {
            !originals
                .iter()
                .any(|p| Some(p) == i.original_path.as_ref())
        })
    {
        return Err(
            "The Trash includes an item outside this test; no deletion was confirmed.".into(),
        );
    }
    Ok(())
}
pub fn scenario(ev: &Path) -> Result<()> {
    if ev.join("home").exists() || ev.join("state").exists() {
        return Err("Trash verification needs a fresh evidence directory.".into());
    }
    let _wm = questions::private_manager(ev)?;
    let accessibility = atspi::Session::start()?;
    let bus = accessibility.bus.clone();
    let executable = env::current_exe()?;
    let bundle = executable
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing binary")?;
    let home = ev.join("home");
    let state = ev.join("state");
    let work = home.join("Documents");
    let data = home.join(".local/share");
    let bin = ev.join("bin");
    for dir in [&work, &data, &bin] {
        fs::create_dir_all(dir)?;
    }
    previously_onboarded(&state)?;
    let start = |tool: &str| -> Result<Command> {
        let mut c = Command::new(bundle.join(tool));
        c.env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_SESSION_TYPE", "x11")
            .env("HOME", &home)
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env("XDG_DATA_HOME", &data)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env(
                "PATH",
                env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
            )
            .stderr(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(ev.join("window.log"))?,
            );
        Ok(c)
    };
    let mut app = WindowProcess(
        start("amplefile-desktop")?.arg(&work).spawn()?,
        state.clone(),
    );
    let id = activate_file_window(&app, ev, "Documents")?;
    wait_until(
        || HostClient::connect(&state).is_ok(),
        "private desktop host",
    )?;
    let host = HostClient::connect(&state)?;
    // No purge can be confirmed unless its complete reviewed listing belongs to this test.
    only_owned(&host, &[])?;
    let notes = work.join("Field notes.txt");
    let budget = work.join("Trip budget.csv");
    fs::write(&notes, b"cedar\n")?;
    fs::write(&budget, b"May,2026\n")?;
    host.window_action(WindowAction::Trash {
        paths: vec![notes.clone(), budget.clone()],
    })?;
    only_owned(&host, &[notes.clone(), budget.clone()])?;
    let both = ["Field notes.txt", "Trip budget.csv"];
    let filtered = ["Trip budget.csv"];
    let rows = |expected: &[&str], selected: bool| {
        wait_until(
            || {
                atspi::flat(&bus).is_ok_and(|tree| {
                    let items: Vec<_> = tree
                        .iter()
                        .filter(|item| item.has_role(&bus, atspi::Role::ListItem).unwrap_or(false))
                        .collect();
                    items.len() == expected.len()
                        && expected.iter().all(|name| {
                            items.iter().any(|item| {
                                item.name == *name
                                    && (!selected || item.is_selected(&bus).unwrap_or(false))
                            })
                        })
                })
            },
            &format!("the exact Trash rows {expected:?}, selected when requested"),
        )
    };
    let next_tab = |window: &str, active: u64| -> Result<()> {
        xd(&["windowactivate", "--sync", window])?;
        wait_until(
            || {
                fs::read(state.join("native-window/tabs.json"))
                    .ok()
                    .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                    .is_some_and(|tabs| {
                        tabs["active"] == active
                            && tabs["tabs"].as_array().is_some_and(|rows| rows.len() == 2)
                    })
            },
            "both Trash tabs saved with the current tab active",
        )?;
        xd(&["key", "--clearmodifiers", "ctrl+Tab"])?;
        Ok(())
    };
    accessibility.activate(atspi::Role::Button, "Trash")?;
    window_place(&id, ev, "Trash")?;
    rows(&both, false)?;
    std::thread::sleep(Duration::from_millis(140));
    capture(&id, ev, "trash-list.png")?;
    accessibility.activate(atspi::Role::ListItem, "Field notes.txt")?;
    atspi::wait_for(&bus, "Put Back")?;
    capture(&id, ev, "trash-selected.png")?;
    xd(&["mousemove", "--window", &id, "420", "360", "click", "1"])?;
    wait_until(
        || atspi::flat(&bus).is_ok_and(|tree| !tree.iter().any(|n| n.name == "Put Back")),
        "clear Trash selection by clicking the list background",
    )?;
    accessibility.activate(atspi::Role::ListItem, "Field notes.txt")?;
    atspi::wait_for(&bus, "Put Back")?;
    xd(&["windowsize", "--sync", &id, "860", "640"])?;
    std::thread::sleep(Duration::from_millis(150));
    capture(&id, ev, "trash-narrow.png")?;
    xd(&["windowsize", "--sync", &id, "1280", "800"])?;
    xd(&["key", "F2", "ctrl+d", "ctrl+x", "ctrl+v"])?;
    only_owned(&host, &[notes.clone(), budget.clone()])?;
    if fs::read_dir(&work)?.count() != 0 {
        return Err("Trash keyboard commands changed its backing folder".into());
    }

    xd(&["windowactivate", "--sync", &id, "windowfocus", &id])?;
    accessibility
        .find(atspi::Role::ListItem, "Field notes.txt")?
        .grab_focus(&bus)?;
    let list_focused = |tree: &[atspi::Item]| {
        tree.iter().any(|item| {
            matches!(item.name.as_str(), "Trash contents" | "Field notes.txt")
                && item.is_focused(&bus).unwrap_or(false)
        })
    };
    wait_until(
        || atspi::flat(&bus).is_ok_and(|tree| list_focused(&tree)),
        "Trash list focus before opening Delete Immediately",
    )?;
    xd(&["key", "--clearmodifiers", "Delete"])?;
    let cancel = accessibility.find(atspi::Role::Button, "Cancel")?;
    accessibility.find(atspi::Role::Button, "Delete Immediately")?;
    wait_until(
        || cancel.is_focused(&bus).unwrap_or(false),
        "Cancel has focus before pressing Escape",
    )?;
    capture(&id, ev, "trash-confirm.png")?;
    xd(&["key", "--clearmodifiers", "Escape"])?;
    wait_until(
        || {
            atspi::flat(&bus).is_ok_and(|tree| {
                !tree.iter().any(|item| item.name == "Cancel") && list_focused(&tree)
            })
        },
        "Delete confirmation closed and keyboard focus returned to the Trash list",
    )
    .inspect_err(|_| {
        let _ = capture(&id, ev, "trash-cancel-focus-failure.png");
    })?;
    only_owned(&host, &[notes.clone(), budget.clone()])?;
    xd(&["key", "ctrl+a"])?;
    rows(&both, true)?;
    accessibility.activate(atspi::Role::ColumnHeader, "Name")?;
    xd(&["key", "ctrl+f"])?;
    xd(&["type", "budget"])?;
    rows(&filtered, false)?;
    accessibility.activate(atspi::Role::ListItem, "Trip budget.csv")?;
    rows(&filtered, true)?;
    xd(&["key", "ctrl+t"])?;
    window_place(&id, ev, "Trash")?;
    rows(&both, false)?;
    next_tab(&id, 1)?;
    rows(&filtered, false)?;
    accessibility.activate(atspi::Role::ListItem, "Trip budget.csv")?;
    capture(&id, ev, "trash-two-tabs.png")?;
    let desktop_bus = accessibility.find(atspi::Role::Button, "Trash")?.bus;
    xd(&["key", "ctrl+q"])?;
    wait_until(
        || app.0.try_wait().is_ok_and(|s| s.is_some()),
        "Quit for Trash restoration",
    )?;
    wait_until(
        || atspi::flat(&bus).is_ok_and(|tree| tree.iter().all(|node| node.bus != desktop_bus)),
        "the closed window to leave the private accessibility tree",
    )?;
    app.0 = start("amplefile-desktop")?.spawn()?;
    let id = activate_file_window(&app, ev, "Trash")?;
    rows(&filtered, true)?;
    atspi::wait_for(&bus, "Put Back")?;
    next_tab(&id, 0)?;
    rows(&both, false)?;
    xd(&["key", "ctrl+w"])?;
    rows(&filtered, false)?;
    xd(&["key", "ctrl+bracketleft"])?;
    window_place(&id, ev, "Documents")?;
    xd(&["key", "ctrl+bracketright"])?;
    window_place(&id, ev, "Trash")?;
    wait_until(
        || HostClient::connect(&state).is_ok(),
        "private desktop host",
    )?;
    let host = HostClient::connect(&state)?;
    only_owned(&host, &[notes.clone(), budget.clone()])?;
    accessibility.activate(atspi::Role::ListItem, "Field notes.txt")?;
    accessibility.activate(atspi::Role::Button, "Delete Immediately…")?;
    accessibility.find(atspi::Role::Button, "Cancel")?;
    accessibility.activate(atspi::Role::Button, "Delete Immediately")?;
    wait_until(
        || listing(&host).is_ok_and(|l| l.total_items == 1),
        "Confirmed delete",
    )?;
    only_owned(&host, std::slice::from_ref(&budget))?;
    rows(&filtered, false)?;
    accessibility.activate(atspi::Role::ListItem, "Trip budget.csv")?;
    rows(&filtered, true)?;
    fs::write(&budget, b"keep me")?;
    let put_back = accessibility.find_when(atspi::Role::Button, "Put Back", |button| {
        const ENABLED: u32 = 1 << 8;
        let state: Vec<u32> = button.call("GetState", &())?;
        Ok(state.first().is_some_and(|bits| bits & ENABLED != 0)
            && atspi::in_active_window(button)?)
    })?;
    put_back.activate(&bus)?;
    accessibility.activate(atspi::Role::Button, "Show")?;
    window_place(&id, ev, "Documents")?;
    if fs::read(&budget)? != b"keep me" {
        return Err("Put Back overwrote a file".into());
    }
    let restored = fs::read_dir(&work)?
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .map(|e| e.path())
        .find(|p| p != &budget && fs::read(p).is_ok_and(|b| b == b"May,2026\n"))
        .ok_or("Missing restored copy")?;
    host.window_action(WindowAction::Trash {
        paths: vec![restored.clone()],
    })?;
    accessibility.activate(atspi::Role::Button, "Trash")?;
    window_place(&id, ev, "Trash")?;
    let restored_name = restored
        .file_name()
        .ok_or("Missing restored filename")?
        .to_string_lossy();
    rows(&[restored_name.as_ref()], false)?;
    only_owned(&host, std::slice::from_ref(&restored))?;
    accessibility.activate(atspi::Role::Button, "Empty Trash…")?;
    accessibility.find(atspi::Role::Button, "Cancel")?;
    xd(&["key", "Escape"])?;
    only_owned(&host, std::slice::from_ref(&restored))?;
    accessibility.activate(atspi::Role::Button, "Empty Trash…")?;
    accessibility.activate(atspi::Role::Button, "Empty Trash")?;
    wait_until(
        || listing(&host).is_ok_and(|l| l.total_items == 0),
        "Empty completed",
    )?;
    rows(&[], false)?;
    capture(&id, ev, "trash-empty.png")?;
    // A broken private Trash metadata directory must be reported as a read
    // failure. Recover it in place and activate the offered retry.
    let info = data.join("Trash/info");
    let saved_info = data.join("Trash/test-info");
    fs::rename(&info, &saved_info)?;
    fs::write(&info, "not a directory")?;
    xd(&["key", "ctrl+r"])?;
    atspi::wait_for(&bus, "Try Again")?;
    capture(&id, ev, "trash-read-error.png")?;
    fs::remove_file(&info)?;
    fs::rename(&saved_info, &info)?;
    accessibility.activate(atspi::Role::Button, "Try Again")?;
    wait_until(
        || {
            atspi::flat(&bus).is_ok_and(|tree| {
                tree.iter().any(|n| n.name == "Name") && !tree.iter().any(|n| n.name == "Try Again")
            })
        },
        "Trash read recovered",
    )?;
    only_owned(&host, &[])?;
    // A sidebar menu creates another Trash tab. Closing it returns to the first.
    let trash = accessibility.find_when(atspi::Role::Button, "Trash", |item| {
        atspi::inside(item, "Sidebar")
    })?;
    let (x, y, width, height) = trash.screen_bounds(&bus)?;
    xd(&[
        "mousemove",
        &(x + width / 2).to_string(),
        &(y + height / 2).to_string(),
        "click",
        "3",
    ])?;
    accessibility.activate(atspi::Role::MenuItem, "Open in New Tab")?;
    rows(&[], false)?;
    xd(&["key", "ctrl+w"])?;
    window_place(&id, ev, "Trash")?;
    xd(&["key", "ctrl+n"])?;
    let mut other = String::new();
    wait_until(
        || {
            other = xd(&[
                "search",
                "--onlyvisible",
                "--class",
                "com.amplefile.desktop.rust-development",
            ])
            .unwrap_or_default()
            .lines()
            .find(|window| *window != id)
            .unwrap_or_default()
            .to_owned();
            !other.is_empty()
        },
        "an independent second native file window",
    )?;
    xd(&["windowactivate", "--sync", &other])?;
    wait_for_first_paint(&other)?;
    window_place(&other, ev, "Documents")?;
    // Keyboard commands are routed to the front window; Trash stays in place.
    window_place(&id, ev, "Trash")?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || xd(&["getwindowname", &other]).is_err(),
        "second window closed",
    )?;
    xd(&["windowactivate", "--sync", &id])?;
    rows(&[], false)?;

    xd(&["key", "ctrl+q"])?;
    wait_until(|| app.0.try_wait().is_ok_and(|s| s.is_some()), "Quit")?;
    let proof = json!({"sameMainWindow":true,"inspectorSelection":true,"keyboardMultiselection":true,"search":true,"duplicateTrashTab":true,"restoredSelectionAndQuery":true,"backAndForward":true,"deleteCancelledThenConfirmed":true,"putBackPreservedConflictAndShow":true,"emptyCancelledThenConfirmed":true,"privateListingCheckedBeforeDestruction":true,"readErrorAndRetry":true,"openInNewTabMenu":true,"secondWindowIndependent":true,"fileShortcutsIsolated":true});
    fs::write(
        ev.join("trash-journey.json"),
        serde_json::to_vec_pretty(&proof)?,
    )?;
    println!("{proof}");
    Ok(())
}
