//! File-window parity with a private profile and an opener that records paths.
use super::*;
use std::os::unix::fs::PermissionsExt;

const SIDEBAR: Option<(u32, u32, u32, u32)> = Some((0, 40, 228, 750));
const TITLEBAR: Option<(u32, u32, u32, u32)> = Some((0, 0, 410, 39));
const RESULTS: Option<(u32, u32, u32, u32)> = Some((229, 100, 922, 680));
const BOTTOM: Option<(u32, u32, u32, u32)> = Some((230, 650, 960, 798));
const CONTENT: Option<(u32, u32, u32, u32)> = Some((230, 65, 925, 750));

pub(super) fn scenario(evidence: &Path) -> Result<()> {
    let _manager = questions::private_manager(evidence)?;
    let accessibility = atspi::Session::start()?;
    let home = evidence.join("home");
    let docs = home.join("Documents");
    let workspace = home.join("Workspace");
    let nested = workspace.join("Nested Project");
    let budget = workspace.join("Budget");
    let grouping = workspace.join("Grouping");
    let config = evidence.join("config");
    let commands = evidence.join("commands");
    let opened = evidence.join("opened");
    for folder in [&docs, &nested, &budget, &grouping, &config, &commands] {
        fs::create_dir_all(folder)?;
    }
    fs::write(
        config.join("user-dirs.dirs"),
        "XDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n",
    )?;
    let opener = commands.join("xdg-open");
    fs::write(
        &opener,
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$AMPLEFILE_TEST_OPENED\"\n",
    )?;
    fs::set_permissions(&opener, fs::Permissions::from_mode(0o700))?;
    let path = env::join_paths(
        std::iter::once(commands)
            .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>()),
    )?;
    let profile = evidence.join("profile");
    previously_onboarded(&profile)?;
    let folder = amplefile_core::Registry::connect(&profile, &nested)?;
    let driver = env::current_exe()?;
    let exe = driver.with_file_name("../amplefile-desktop");
    let app = WindowProcess(
        Command::new(exe)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_HOME", evidence.join("data"))
            .env("XDG_CACHE_HOME", evidence.join("cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env("AMPLEFILE_TEST_OPENED", &opened)
            .env("PATH", path)
            .env_remove("WAYLAND_DISPLAY")
            .arg(&workspace)
            .spawn()?,
        profile.clone(),
    );

    let id = app.file_window("^AmpleFile$")?;
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    window_place(&id, evidence, "Workspace")?;
    let find = |label: &[&str], region| label_position(&id, evidence, label, region);
    let click = |label: &[&str], region| click_label_in(&id, evidence, label, None, region, "1");
    let search = |query| {
        xd(&["key", "ctrl+f", "type", query])?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };

    click(&["Recents"], SIDEBAR)?;
    find(
        &[
            "Nothing", "has", "changed", "in", "the", "last", "30", "days",
        ],
        CONTENT,
    )?;
    let target = docs.join("RecentsTarget.txt");
    fs::write(&target, b"recent fixture")?;
    fs::write(docs.join("AnotherFile.txt"), b"different name")?;
    xd(&["key", "ctrl+r"])?;
    click(&["RecentsTarget.txt"], RESULTS)?;
    xd(&["key", "Return"])?;
    wait_until(
        || {
            fs::read_to_string(&opened)
                .is_ok_and(|s| s.lines().eq([target.to_string_lossy().as_ref()]))
        },
        "Return opened the unfiltered Recents file",
    )?;

    search("RecentsTarget")?;
    find(&["RecentsTarget.txt"], RESULTS)?;
    accessibility.find(atspi::Role::ColumnHeader, "Date Modified")?;
    assert!(!window_words(&id, evidence)?.contains("AnotherFile.txt"));
    xd(&["key", "ctrl+a", "ctrl+c"])?;
    click(&["Edit"], TITLEBAR)?;
    find(&["Paste", "and", "Match", "Style"], None)?;
    click(&["Select", "All"], None)?;
    xd(&["type", "AnotherFile"])?;
    accessibility.find(atspi::Role::ListItem, "AnotherFile.txt")?;
    click(&["Edit"], TITLEBAR)?;
    click(&["Select", "All"], None)?;
    click(&["Edit"], TITLEBAR)?;
    click(&["Paste", "and", "Match", "Style"], None)?;
    find(&["RecentsTarget.txt"], RESULTS)?;
    assert!(!window_words(&id, evidence)?.contains("AnotherFile.txt"));
    xd(&["key", "Down", "Return"])?;
    wait_until(
        || {
            fs::read_to_string(&opened).is_ok_and(|s| {
                s.lines()
                    .eq(std::iter::repeat_n(target.to_string_lossy().as_ref(), 2))
            })
        },
        "Return opened the filtered Recents file",
    )?;
    capture(&id, evidence, "recents-search.png")?;
    xd(&["key", "Escape", "ctrl+bracketleft"])?;

    fs::write(nested.join("NeedleWitness.txt"), b"fixture")?;
    search("needlewitness")?;
    find(&["No", "names", "or", "text", "match"], CONTENT)?;
    find(
        &["A", "Connected", "Folder", "inside", "is", "searched"],
        BOTTOM,
    )?;
    click(&["Search", "All", "Connected", "Folders"], BOTTOM)?;
    find(&["NeedleWitness.txt"], RESULTS)?;
    find(&["Connected", "Folder"], RESULTS)?;
    accessibility.find(atspi::Role::StatusBar, "1 item")?;
    capture(&id, evidence, "nested-search.png")?;
    xd(&["key", "Escape"])?;
    click(&["Nested", "Project"], SIDEBAR)?;
    click(&["NeedleWitness.txt"], RESULTS)?;
    xd(&["key", "ctrl+l", "ctrl+Down"])?;
    wait_until(
        || {
            fs::read_to_string(&opened).is_ok_and(|s| {
                s.lines().last()
                    == Some(nested.join("NeedleWitness.txt").to_string_lossy().as_ref())
            })
        },
        "Ctrl+L left keyboard focus in the files",
    )?;
    symlink(&driver, evidence.join("commands/claude"))?;
    let engine = amplefile_host::HostClient::connect(&profile)?;
    let catalog = engine.model_catalog(true)?;
    let fixture = catalog
        .iter()
        .find(|app| app.status.harness == amplefile_engine::Harness::ClaudeCode && app.ready())
        .ok_or("Local Worker fixture did not start")?;
    engine.choose_model(
        Some(&folder.id),
        None,
        Some(amplefile_engine::ModelChoice {
            id: fixture.status.harness,
            model: fixture
                .models
                .first()
                .ok_or("Fixture has no model")?
                .id
                .clone(),
            thinking: None,
        }),
    )?;
    search("silver lighthouse")?;
    accessibility.find(
        atspi::Role::Button,
        "Ask the Worker to find “silver lighthouse”",
    )?;
    xd(&["key", "Return"])?;
    let prompt = "Find this for me: “silver lighthouse”.";
    wait_until(
        || {
            engine.list(None).is_ok_and(|turns| {
                turns
                    .iter()
                    .filter(|turn| turn.request.prompt.starts_with(prompt))
                    .count()
                    == 1
            })
        },
        "Return sent the Search query to a new Worker Chat",
    )?;
    xd(&["key", "ctrl+bracketleft"])?;

    click(&["Budget"], RESULTS)?;
    xd(&["key", "ctrl+Down"])?;
    find(&["Budget"], Some((229, 39, 600, 78)))?;
    for i in 0..10_003 {
        fs::write(budget.join(format!("budget-{i:05}.txt")), "")?;
    }
    search("budget")?;
    // Search scope belongs to the tab. Switch back from All Connected Folders.
    // The current-folder scope is the pill immediately to the right of All Connected Folders.
    accessibility.activate(atspi::Role::ToggleButton, "“Budget”")?;
    accessibility.find(atspi::Role::StatusBar, "10,000+ items")?;
    capture(&id, evidence, "search-paused.png")?;
    accessibility.activate(atspi::Role::Button, "Keep Searching")?;
    accessibility.find(atspi::Role::StatusBar, "10,003 items")?;
    xd(&["key", "Escape", "ctrl+bracketleft"])?;

    click(&["Grouping"], RESULTS)?;
    xd(&["key", "ctrl+Down"])?;
    for name in ["First.txt", "Second.txt", "Third.txt"] {
        fs::write(grouping.join(name), name)?;
    }
    let (file_x, file_y) = find(&["First.txt"], Some((239, 119, 470, 150)))?;
    let first_row = |button| {
        xd(&[
            "mousemove",
            "--window",
            &id,
            &file_x.to_string(),
            &file_y.to_string(),
            "click",
            button,
        ])
    };
    first_row("1")?;
    xd(&["key", "Delete", "F2", "alt+Left", "alt+Up"])?;
    window_place(&id, evidence, "Grouping")?;
    assert!(grouping.join("First.txt").is_file());
    assert!(!window_words(&id, evidence)?.contains("Rename"));
    xd(&["key", "ctrl+a"])?;
    first_row("3")?;
    click(
        &["New", "Folder", "with"],
        Some((file_x, file_y, file_x + 340, file_y + 230)),
    )?;
    let grouped = grouping.join("New Folder With Items");
    wait_until(
        || grouped.join("Third.txt").exists(),
        "all selected files were grouped",
    )?;
    let tabs_file = profile.join("native-window/tabs.json");
    let selected = json!(grouped.as_os_str().as_encoded_bytes());
    wait_until(
        || {
            fs::read(&tabs_file)
                .ok()
                .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                .is_some_and(|tabs| tabs["tabs"][0]["view"]["selected"][0] == selected)
        },
        "the grouped folder was selected in its row",
    )?;
    find(&["Rename"], Some((390, 240, 890, 530)))?;
    capture(&id, evidence, "group-rename-dialog.png")?;
    xd(&["type", "Collected"])?;
    xd(&["key", "Return"])?;
    let renamed = wait_until(
        || {
            !grouped.exists()
                && fs::read_to_string(grouping.join("Collected/Third.txt"))
                    .is_ok_and(|s| s == "Third.txt")
        },
        "the Rename dialog changed the grouping folder name",
    );
    if let Err(error) = renamed {
        capture(&id, evidence, "group-rename-failure.png")?;
        return Err(error);
    }
    for name in ["First.txt", "Second.txt", "Third.txt"] {
        assert_eq!(
            fs::read_to_string(grouping.join("Collected").join(name))?,
            name
        );
        assert!(!grouping.join(name).exists());
    }
    let tab_count = |count, active| {
        fs::read(&tabs_file)
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .is_some_and(|tabs| {
                tabs["active"] == json!(active)
                    && tabs["tabs"]
                        .as_array()
                        .is_some_and(|rows| rows.len() == count)
            })
    };
    find(&["Collected"], Some((975, 48, 1248, 110)))?;
    first_row("2")?;
    wait_until(
        || tab_count(2, 0),
        "middle-click opened a background folder tab",
    )?;
    window_place(&id, evidence, "Grouping")?;
    let (row_x, row_y, _, row_height) =
        accessibility.bounds_when(atspi::Role::TableRow, "Collected", atspi::in_active_window)?;
    xd(&[
        "mousemove",
        &(row_x + 42).to_string(),
        &(row_y + row_height / 2).to_string(),
        "keydown",
        "Control_L",
        "click",
        "--repeat",
        "2",
        "--delay",
        "65",
        "1",
        "keyup",
        "Control_L",
    ])?;
    wait_until(
        || tab_count(3, 1),
        "Ctrl-double-click opened an adjacent foreground tab",
    )?;
    window_place(&id, evidence, "Collected")?;
    let (tab_x, tab_y, tab_width, tab_height) =
        accessibility.bounds_when(atspi::Role::PageTab, "Grouping", atspi::in_active_window)?;
    xd(&[
        "mousemove",
        &(tab_x + tab_width / 2).to_string(),
        &(tab_y + tab_height / 2).to_string(),
        "click",
        "3",
    ])?;
    accessibility.find_when(atspi::Role::MenuItem, "Close Tab", |item| {
        atspi::inside(item, "Context Menu")
    })?;
    xd(&["key", "Escape"])?;
    let fullscreen = || {
        Command::new("xprop")
            .args(["-id", &id, "_NET_WM_STATE"])
            .output()
            .is_ok_and(|out| {
                String::from_utf8_lossy(&out.stdout).contains("_NET_WM_STATE_FULLSCREEN")
            })
    };
    let toggle_fullscreen = || -> Result<()> {
        accessibility
            .find_when(atspi::Role::MenuItem, "View", |item| {
                atspi::inside(item, "Application Menu")
            })?
            .activate(&accessibility.bus)?;
        accessibility.activate(atspi::Role::MenuItem, "Toggle Full Screen")
    };
    toggle_fullscreen()?;
    wait_until(fullscreen, "View toggled the window to full screen")?;
    xd(&["windowfocus", &id])?;
    toggle_fullscreen()?;
    wait_until(
        || !fullscreen(),
        "View returned the window from full screen",
    )?;
    xd(&["key", "ctrl+q"])?;
    println!(
        "Recents, focused Edit roles, paging, nested Search and grouping with the Rename dialog passed"
    );
    Ok(())
}
