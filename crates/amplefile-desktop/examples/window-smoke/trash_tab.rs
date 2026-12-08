//! Same-window Trash with real files, tab history, selection and confirmation.
use super::*;
use amplefile_host::{HostClient, WindowAction};
use amplefile_platform::system_trash::Listing;
use zbus::{blocking::Proxy, zvariant::OwnedObjectPath};

fn title(w: &str, name: &str) -> Result<()> {
    wait_until(
        || xd(&["getwindowname", w]).is_ok_and(|s| s == format!("{name} — AmpleFile")),
        name,
    )
}
fn named(prefix: &str) -> Result<String> {
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&[
                "search",
                "--onlyvisible",
                "--name",
                &format!("^{prefix}.*AmpleFile$"),
            ])
            .unwrap_or_default();
            !id.is_empty()
        },
        prefix,
    )?;
    Ok(id.lines().last().unwrap().to_string())
}
fn listing(host: &HostClient) -> Result<Listing> {
    Ok(serde_json::from_value(
        host.window_action(WindowAction::ListTrash)?,
    )?)
}
fn visible_items(bus: &zbus::blocking::Connection) -> Result<Vec<atspi::Item>> {
    let tree = atspi::flat(bus)?;
    let list = tree
        .iter()
        .find(|node| node.name == "Trash contents")
        .ok_or("Trash list is not visible")?;
    let proxy = Proxy::new(
        bus,
        list.bus.as_str(),
        list.path.as_str(),
        "org.a11y.atspi.Accessible",
    )?;
    let children: Vec<(String, OwnedObjectPath)> = proxy.call("GetChildren", &())?;
    children
        .into_iter()
        .map(|(bus, path)| {
            tree.iter()
                .find(|node| node.bus == bus && node.path == path)
                .cloned()
                .ok_or_else(|| "Trash row is not visible".into())
        })
        .collect()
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
    let (bus, mut reg) = tour::accessibility_bus()?;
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
    let id = named("Documents")?;
    xd(&["windowactivate", "--sync", &id])?;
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
    let press = |name: &str| {
        tour::press_control(&bus, name)
            .map_err(|error| format!("Could not press {name:?}: {error}"))
    };
    let both = ["Field notes.txt", "Trip budget.csv"];
    let filtered = ["Trip budget.csv"];
    let rows = |names: &[&str]| -> Result<()> {
        let mut observed = Ok(Vec::new());
        wait_until(
            || {
                observed = visible_items(&bus).map(|items| {
                    let mut actual: Vec<_> = items.into_iter().map(|item| item.name).collect();
                    actual.sort_unstable();
                    actual
                });
                observed.as_ref().is_ok_and(|actual| actual == names)
            },
            &format!("visible Trash rows {names:?}"),
        )
        .map_err(|error| format!("{error}. Last observed: {observed:?}").into())
    };
    let press_row = |name: &str| -> Result<()> {
        let mut row = None;
        wait_until(
            || {
                row = visible_items(&bus)
                    .ok()
                    .and_then(|items| items.into_iter().find(|item| item.name == name));
                row.is_some()
            },
            &format!("Trash row {name:?}"),
        )?;
        tour::press_item(&bus, &row.ok_or("Missing Trash row")?)
    };
    let empty = |id: &str| {
        label_position(
            id,
            ev,
            &["The", "Trash", "is", "empty"],
            Some((230, 165, 930, 680)),
        )
    };
    let open_trash =
        |id: &str| click_label_in(id, ev, &["Trash"], None, Some((0, 79, 220, 152)), "1");
    open_trash(&id)?;
    title(&id, "Trash")?;
    rows(&both)?;
    std::thread::sleep(Duration::from_millis(140));
    capture(&id, ev, "trash-list.png")?;
    press_row("Field notes.txt")?;
    atspi::wait_for(&bus, "Put Back")?;
    capture(&id, ev, "trash-selected.png")?;
    xd(&["mousemove", "--window", &id, "420", "360", "click", "1"])?;
    wait_until(
        || atspi::flat(&bus).is_ok_and(|tree| !tree.iter().any(|n| n.name == "Put Back")),
        "clear Trash selection by clicking the list background",
    )?;
    press_row("Field notes.txt")?;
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

    xd(&["key", "Delete"])?;
    atspi::wait_for(&bus, "Cancel")?;
    capture(&id, ev, "trash-confirm.png")?;
    xd(&["key", "Escape"])?;
    only_owned(&host, &[notes.clone(), budget.clone()])?;
    xd(&["key", "ctrl+a"])?;
    atspi::wait_for(&bus, "2 items")?;
    click_label_in(&id, ev, &["Name"], None, Some((230, 126, 430, 155)), "1")?;
    xd(&["key", "ctrl+f"])?;
    xd(&["type", "budget"])?;
    rows(&filtered)?;
    press_row("Trip budget.csv")?;
    xd(&["key", "ctrl+t"])?;
    title(&id, "Trash")?;
    rows(&both)?;
    xd(&["key", "ctrl+Tab"])?;
    rows(&filtered)?;
    press_row("Trip budget.csv")?;
    capture(&id, ev, "trash-two-tabs.png")?;
    xd(&["key", "ctrl+q"])?;
    wait_until(
        || app.0.try_wait().is_ok_and(|s| s.is_some()),
        "Quit for Trash restoration",
    )?;
    wait_until(
        || atspi::flat(&bus).is_ok_and(|tree| tree.len() == 1),
        "the closed window to leave the private accessibility tree",
    )?;
    tour::set_accessibility_enabled(false)?;
    app.0 = start("amplefile-desktop")?.spawn()?;
    let id = named("Trash")?;
    xd(&["windowactivate", "--sync", &id])?;
    tour::set_accessibility_enabled(true)?;
    if let Err(error) = rows(&filtered) {
        capture(&id, ev, "trash-restored-failure.png")?;
        return Err(error);
    }
    atspi::wait_for(&bus, "Put Back")?;
    xd(&["key", "ctrl+Tab"])?;
    rows(&both)?;
    xd(&["key", "ctrl+w"])?;
    rows(&filtered)?;
    xd(&["key", "ctrl+bracketleft"])?;
    title(&id, "Documents")?;
    xd(&["key", "ctrl+bracketright"])?;
    title(&id, "Trash")?;
    wait_until(
        || HostClient::connect(&state).is_ok(),
        "private desktop host",
    )?;
    let host = HostClient::connect(&state)?;
    only_owned(&host, &[notes.clone(), budget.clone()])?;
    press_row("Field notes.txt")?;
    press("Delete Immediately…")?;
    press("Delete Immediately")?;
    wait_until(
        || listing(&host).is_ok_and(|l| l.total_items == 1),
        "Confirmed delete",
    )?;
    only_owned(&host, std::slice::from_ref(&budget))?;
    press_row("Trip budget.csv")?;
    fs::write(&budget, b"keep me")?;
    press("Put Back")?;
    press("Show")?;
    title(&id, "Documents")?;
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
    open_trash(&id)?;
    title(&id, "Trash")?;
    rows(&[restored
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or("Invalid restored filename")?])?;
    only_owned(&host, std::slice::from_ref(&restored))?;
    press("Empty Trash…")?;
    atspi::wait_for(&bus, "Cancel")?;
    xd(&["key", "Escape"])?;
    only_owned(&host, std::slice::from_ref(&restored))?;
    press("Empty Trash…")?;
    press("Empty Trash")?;
    wait_until(
        || listing(&host).is_ok_and(|l| l.total_items == 0),
        "Empty completed",
    )?;
    empty(&id)?;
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
    press("Try Again")?;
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
    xd(&["mousemove", "--window", &id, "67", "93", "click", "3"])?;
    click_label_in(
        &id,
        ev,
        &["Open", "in", "New", "Tab"],
        None,
        Some((12, 87, 420, 270)),
        "1",
    )?;
    empty(&id)?;
    xd(&["key", "ctrl+w"])?;
    title(&id, "Trash")?;
    xd(&["key", "ctrl+n"])?;
    let other = named("Documents")?;
    assert_ne!(other, id, "New Window used the folder underlying Trash");
    xd(&["windowactivate", "--sync", &other])?;
    // Keyboard commands are routed to the front window; Trash stays in place.
    title(&id, "Trash")?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || xd(&["getwindowname", &other]).is_err(),
        "second window closed",
    )?;
    xd(&["windowactivate", "--sync", &id])?;
    empty(&id)?;

    xd(&["key", "ctrl+q"])?;
    wait_until(|| app.0.try_wait().is_ok_and(|s| s.is_some()), "Quit")?;
    let _ = reg.kill();
    let _ = reg.wait();
    let proof = json!({"sameMainWindow":true,"inspectorSelection":true,"keyboardMultiselection":true,"search":true,"duplicateTrashTab":true,"restoredSelectionAndQuery":true,"backAndForward":true,"deleteCancelledThenConfirmed":true,"putBackPreservedConflictAndShow":true,"emptyCancelledThenConfirmed":true,"privateListingCheckedBeforeDestruction":true,"readErrorAndRetry":true,"openInNewTabMenu":true,"secondWindowIndependent":true,"fileShortcutsIsolated":true});
    fs::write(
        ev.join("trash-journey.json"),
        serde_json::to_vec_pretty(&proof)?,
    )?;
    println!("{proof}");
    Ok(())
}
