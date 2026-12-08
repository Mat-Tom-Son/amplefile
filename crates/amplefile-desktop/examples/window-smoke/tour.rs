use super::*;
pub(super) fn set_accessibility_enabled(enabled: bool) -> Result<()> {
    let session = zbus::blocking::Connection::session()?;
    zbus::blocking::Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status")?
        .set_property("IsEnabled", enabled)?;
    Ok(())
}
pub(super) fn press_control(bus: &zbus::blocking::Connection, label: &str) -> Result<()> {
    let item = atspi::wait_for(bus, label)?;
    press_item(bus, &item)
}
pub(super) fn press_item(bus: &zbus::blocking::Connection, item: &atspi::Item) -> Result<()> {
    let success: bool = zbus::blocking::Proxy::new(
        bus,
        item.bus.as_str(),
        item.path.as_str(),
        "org.a11y.atspi.Action",
    )?
    .call("DoAction", &(0i32,))?;
    assert!(success, "action {}", item.name);
    Ok(())
}

fn click_highlight(window: &str, evidence: &Path, count: &str) -> Result<()> {
    let mut center = None;
    let mut previous = None;
    wait_until(
        || {
            let capture_name = "tour-highlight.png";
            if capture(window, evidence, capture_name).is_err() {
                return false;
            }
            let Ok(frame) = image::open(evidence.join(capture_name)).map(|img| img.to_rgb8())
            else {
                return false;
            };
            // Peek through the dimmed tour backdrop for the default accent's
            // focus ring. The short progress dots don't make a horizontal edge.
            let mut edges = frame.enumerate_rows().filter_map(|(y, row)| {
                let mut matches = row.filter(|(_, _, pixel)| pixel.0 == [30, 160, 255]);
                let left = matches.next()?.0;
                let right = matches.last()?.0;
                (right - left >= 80).then_some((y, left, right))
            });
            if let Some(top) = edges.next()
                && let Some(bottom) = edges.last()
                && bottom.0 - top.0 >= 12
            {
                let position = ((top.1 + top.2) / 2, (top.0 + bottom.0) / 2);
                // The Info summary can move Connect as the folder loads.
                match previous {
                    Some((prior, since)) if prior == position => {
                        if Instant::now().duration_since(since) >= Duration::from_millis(250) {
                            center = Some(position);
                        }
                    }
                    _ => previous = Some((position, Instant::now())),
                }
            } else {
                previous = None;
            }
            center.is_some()
        },
        "the tour's highlighted control",
    )?;
    let (x, y) = center.ok_or("Missing tour highlight")?;
    xd(&[
        "mousemove",
        "--window",
        window,
        &x.to_string(),
        &y.to_string(),
        "click",
        "--repeat",
        count,
        "1",
    ])?;
    Ok(())
}

fn painted(
    window: &str,
    evidence: &Path,
    name: &str,
    crop: &str,
    needle: &str,
    absent: Option<&str>,
) -> Result<()> {
    let normalized = evidence.join("painted-card-ocr.png");
    wait_until(
        || {
            if capture(window, evidence, name).is_err() {
                return false;
            }
            if !Command::new("magick")
                .arg(evidence.join(name))
                .args([
                    "-crop",
                    crop,
                    "+repage",
                    "-colorspace",
                    "Gray",
                    "-negate",
                    "-resize",
                    "200%",
                    "-auto-level",
                ])
                .arg(&normalized)
                .status()
                .is_ok_and(|s| s.success())
            {
                return false;
            }
            Command::new("tesseract")
                .arg(&normalized)
                .args(["stdout", "--psm", "6"])
                .output()
                .is_ok_and(|o| {
                    let s = String::from_utf8_lossy(&o.stdout);
                    s.contains(needle) && absent.is_none_or(|v| !s.contains(v))
                })
        },
        &format!("visible tour card containing {needle}"),
    )
}
pub fn scenario(evidence: &Path) -> Result<()> {
    let _manager = questions::private_manager(evidence)?;
    let accessibility = atspi::Session::start()?;
    let bus = accessibility.bus.clone();
    let expect = |label: &str| -> Result<()> {
        atspi::wait_for(&bus, label)?;
        Ok(())
    };
    let press = |label: &str| press_control(&bus, label);
    let desktop = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("amplefile-desktop");
    let state = evidence.join("tour-profile");
    let home = evidence.join("home");
    let docs = home.join("Documents");
    let bin = evidence.join("bin");
    fs::create_dir(&bin)?;
    use std::os::unix::fs::PermissionsExt;
    let terminal = bin.join("tour-terminal");
    fs::write(
        &terminal,
        r#"#!/bin/sh
cat "$2" >"$HOME/reviewed-install-command"
"#,
    )?;
    fs::set_permissions(&terminal, fs::Permissions::from_mode(0o700))?;
    fs::create_dir_all(&docs)?;
    fs::write(docs.join("Before.txt"), "unchanged")?;
    let launch = || -> Result<WindowProcess> {
        let app = Command::new(&desktop)
            .arg(&home)
            .env("HOME", &home)
            .env("TERMINAL", &terminal)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env(
                "PATH",
                env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
            )
            .stderr(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(evidence.join("tour.log"))?,
            )
            .spawn()?;
        Ok(WindowProcess(app, state.clone()))
    };
    let visible = |pattern: &str| -> Result<String> {
        let mut id = String::new();
        wait_until(
            || {
                id = xd(&["search", "--onlyvisible", "--name", pattern])
                    .unwrap_or_default()
                    .lines()
                    .last()
                    .unwrap_or("")
                    .to_owned();
                !id.is_empty()
            },
            pattern,
        )?;
        Ok(id)
    };
    let mut app = launch()?;
    let first = visible("AmpleFile")?;
    xd(&["windowactivate", "--sync", &first])?;
    expect("Start Tour")?;
    expect(
        "AmpleFile is a file manager that works with the AI agent apps on this computer, such as Claude Code and Codex, through the accounts you already have.",
    )?;
    capture(&first, evidence, "tour-opening.png")?;
    let marker = state.join("native-window/tour-done.json");
    assert!(!marker.exists());
    xd(&["key", "Escape"])?;
    wait_until(
        || fs::read_to_string(&marker).is_ok_and(|v| v == "true"),
        "Escape persists completed tour",
    )?;
    xd(&["key", "ctrl+q"])?;
    wait_until(
        || app.0.try_wait().ok().flatten().is_some(),
        "first process exits",
    )?;
    drop(app);
    let _app = launch()?;
    let win = visible("AmpleFile")?;
    xd(&["windowactivate", "--sync", &win])?;
    accessibility.find(atspi::Role::Button, "Connect This Folder")?;
    capture(&win, evidence, "tour-completed-restart.png")?;
    let replay = |id: &str| -> Result<()> {
        xd(&["windowactivate", "--sync", id, "key", "ctrl+comma"])?;
        expect("Close Settings")?;
        accessibility.activate(atspi::Role::PageTab, "About")?;
        expect("Take the Tour")?;
        capture(id, evidence, "about.png")?;
        press("Take the Tour")?;
        expect("Start Tour")?;
        Ok(())
    };
    replay(&win)?;
    xd(&["key", "Return"])?;
    expect("Connect Any Folder")?;
    xd(&["key", "Return"])?;
    expect("Make the Folder")?;
    xd(&["key", "Return"])?;
    wait_until(
        || docs.join("AmpleFile").is_dir(),
        "real folder was created",
    )?;
    expect("Double-click AmpleFile to open it.")?;
    click_highlight(&win, evidence, "2")?;
    expect("Click Connect This Folder in Info to give this folder a Worker.")?;
    click_highlight(&win, evidence, "1")?;
    let folder = docs.join("AmpleFile");
    wait_until(
        || {
            amplefile_core::Registry::load(&state)
                .is_ok_and(|r| r.folders().iter().any(|f| f.root == folder))
        },
        "tour connected the actual folder",
    )?;
    expect("Connected Folder")?;
    capture(&win, evidence, "tour-connected.png")?;
    xd(&["key", "Return"])?;
    expect("Install Codex")?;
    press("Install Claude Code")?;
    wait_until(
        || {
            fs::read_to_string(home.join("reviewed-install-command"))
                .is_ok_and(|s| s.contains("https://claude.ai/install.sh"))
        },
        "actual documented vendor install handoff (private terminal records the command without executing)",
    )?;
    expect("Claude Code, Not Installed")?;
    press("Other AI Agent Apps")?;
    expect("Install Pi")?;
    press("Other AI Agent Apps")?;
    painted(
        &win,
        evidence,
        "tour-provider-control.png",
        "495x500+765+265",
        "Claude account",
        Some("API key"),
    )?;
    press("Set Up Later")?;
    expect("Message the Worker")?;
    xd(&["key", "Return"])?;
    expect("Chats")?;
    xd(&["key", "Return"])?;
    expect("History")?;
    xd(&["key", "Return"])?;
    expect("Done")?;
    xd(&["key", "Return"])?;
    expect("Sidebar")?;
    assert_eq!(fs::read_to_string(docs.join("Before.txt"))?, "unchanged");
    replay(&win)?;
    xd(&["key", "Return", "Return"])?;
    expect("Connected Folders")?;
    xd(&["key", "Return"])?;
    expect("Set Up Later")?;
    expect("Install Claude Code")?;
    // Change only the fixture profile's PATH. Check Again uses real provider discovery.
    symlink(env::current_exe()?, bin.join("claude"))?;
    press("Check Again")?;
    expect("Claude Code, Ready")?;
    let client = amplefile_host::HostClient::connect(&state)?;
    assert!(client.saved_model(None, None)?.is_none());
    let catalog = client.model_catalog(false)?;
    let models = &catalog
        .iter()
        .find(|h| h.status.harness == amplefile_engine::Harness::ClaudeCode)
        .unwrap()
        .models;
    fs::write(
        evidence.join("fixture-models.json"),
        serde_json::to_vec_pretty(models)?,
    )?;
    accessibility.activate(atspi::Role::Button, "Worker Model, Fixture Model")?;
    expect("Search Models")?;
    xd(&["type", "Fixture"])?;
    accessibility
        .find(atspi::Role::ListItem, "Fixture Model")
        .inspect_err(|_| {
            let _ = capture(&win, evidence, "failed-filter.png");
        })?;
    painted(
        &win,
        evidence,
        "tour-inline-model-chooser.png",
        "500x497+753+208",
        "Fixture Model",
        None,
    )?;
    xd(&["key", "Return"])?;
    wait_until(
        || {
            client.saved_model(None, None).is_ok_and(|m| {
                m.is_some_and(|c| {
                    c.id == amplefile_engine::Harness::ClaudeCode && c.model == "smoke-model"
                })
            })
        },
        "inline choice persisted as Worker Model",
    )?;
    expect("Worker Model, Fixture Model")?;
    xd(&["windowsize", "--sync", &win, "744", "460"])?;
    wait_until(
        || {
            if capture(&win, evidence, "tour-ready-narrow.png").is_err() {
                return false;
            }
            let img = evidence.join("tour-ready-narrow.png");
            let Ok(frame) = image::open(&img).map(|i| i.to_rgb8()) else {
                return false;
            };
            if frame.width() != 744 || frame.height() != 460 {
                return false;
            }
            let source = evidence.join("narrow-card-text.png");
            if !Command::new("magick")
                .arg(img)
                .args([
                    "-crop",
                    "744x426+0+34",
                    "+repage",
                    "-colorspace",
                    "Gray",
                    "-negate",
                    "-resize",
                    "200%",
                    "-auto-level",
                ])
                .arg(&source)
                .status()
                .is_ok_and(|r| r.success())
            {
                return false;
            }
            Command::new("tesseract")
                .arg(source)
                .args(["stdout", "--psm", "6"])
                .output()
                .is_ok_and(|r| String::from_utf8_lossy(&r.stdout).contains("Fixture Model"))
        },
        "centered 744-by-460 card with the saved model visibly painted",
    )?;
    // Next, AI Providers, Worker Model, Skip.
    press("Skip")?;
    expect("Sidebar")?;
    capture(&win, evidence, "tour-replayed-and-skipped.png")?;
    let summary = json!({"firstLaunch":true,"escapePersists":true,"restartWithoutTour":true,"aboutReplay":true,"madeAndConnectedRealFolder":true,"existingSiblingUnchanged":true,"inlineProviderActions":true,"installDispatchedToPrivateTerminal":true,"noModelSendRequired":true,"existingFolderTour":true,"keyboardFinishAndSkip":true,"inlineProviderRefresh":true,"inlineFilteredModelChoiceSaves":true,"savedModelShown":true,"narrowWindow":true});
    fs::write(
        evidence.join("tour-results.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    println!("{summary}");
    Ok(())
}
