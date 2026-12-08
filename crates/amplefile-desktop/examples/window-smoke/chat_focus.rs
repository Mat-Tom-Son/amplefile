//! Hold this test's own Engine child during initial Chat synchronization to
//! exercise the case where Enter precedes the response, without a timing guess.
use super::*;
fn check_dividers(window: &str, bus: &zbus::blocking::Connection) -> Result<()> {
    let width = |label: &str| -> Result<f64> {
        let node = atspi::wait_for(bus, label)?;
        Ok(zbus::blocking::Proxy::new(
            bus,
            node.bus.as_str(),
            node.path.as_str(),
            "org.a11y.atspi.Value",
        )?
        .get_property("CurrentValue")?)
    };
    for (label, edge, dragged, expected, default) in [
        ("Resize the sidebar", "228", "300", 300., 228.),
        ("Resize the panel", "960", "880", 400., 320.),
    ] {
        assert_eq!(width(label)?, default);
        xd(&[
            "mousemove",
            "--window",
            window,
            edge,
            "415",
            "mousedown",
            "1",
            "mousemove",
            "--window",
            window,
            dragged,
            "415",
            "mouseup",
            "1",
        ])?;
        wait_until(
            || width(label).ok() == Some(expected),
            "pointer resizes the divider",
        )?;
        xd(&[
            "mousemove",
            "--window",
            window,
            dragged,
            "415",
            "click",
            "--repeat",
            "2",
            "--delay",
            "80",
            "1",
        ])?;
        wait_until(
            || width(label).ok() == Some(default),
            "double-click resets the divider",
        )?;
    }
    Ok(())
}

pub fn scenario(evidence: &Path) -> Result<()> {
    let _wm = questions::private_manager(evidence)?;
    let (bus, mut registry) = tour::accessibility_bus()?;
    let state = evidence.join("profile");
    previously_onboarded(&state)?;
    let home = evidence.join("home");
    let bin = evidence.join("bin");
    let folder = evidence.join("Focus Workshop");
    for p in [&home, &bin, &folder] {
        fs::create_dir(p)?;
    }
    let reference = amplefile_core::Registry::connect(&state, &folder)?;
    let target = "chat-shortcut-target";
    let other = "chat-shortcut-other";
    for (id, title) in [
        (target, "Second Workshop Chat"),
        (other, "First Workshop Chat"),
    ] {
        for (role, kind) in [
            ("user", None),
            ("system", Some("conversation_title".to_string())),
        ] {
            amplefile_core::append_chat_message_pinned(
                &folder,
                &reference.id,
                id,
                &amplefile_core::ChatMessage {
                    id: format!("{id}-{role}"),
                    role: role.into(),
                    content: title.into(),
                    created_at: "2026-12-01T19:44:50Z".into(),
                    kind,
                    details: Default::default(),
                },
            )?;
        }
    }
    let exe = env::current_exe()?;
    let bundle = exe.parent().and_then(Path::parent).unwrap();
    symlink(&exe, bin.join("claude"))?;
    let configure = |cmd: &mut Command| -> Result<()> {
        cmd.env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env(
                "PATH",
                env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
            );
        Ok(())
    };
    let mut engine_cmd = Command::new(bundle.join("amplefile-engine"));
    configure(&mut engine_cmd)?;
    let engine = WindowProcess(
        engine_cmd.arg("--state-root").arg(&state).spawn()?,
        state.clone(),
    );
    wait_until(
        || amplefile_host::HostClient::connect(&state).is_ok(),
        "isolated Engine",
    )?;
    let client = amplefile_host::HostClient::connect(&state)?;
    let catalog = client.model_catalog(true)?;
    let app = catalog
        .iter()
        .find(|h| h.status.harness == amplefile_engine::Harness::ClaudeCode && h.ready())
        .ok_or("fixture app unavailable")?;
    client.choose_model(
        Some(&reference.id),
        None,
        Some(amplefile_engine::ModelChoice {
            id: app.status.harness,
            model: app.models[0].id.clone(),
            thinking: None,
        }),
    )?;
    let mut cmd = Command::new(bundle.join("amplefile-desktop"));
    configure(&mut cmd)?;
    let _app = WindowProcess(
        cmd.arg(&folder)
            .stderr(fs::File::create(evidence.join("window.log"))?)
            .spawn()?,
        state.clone(),
    );
    let mut win = String::new();
    wait_until(
        || {
            win = xd(&["search", "--onlyvisible", "--name", "^Focus Workshop"])
                .unwrap_or_default()
                .lines()
                .last()
                .unwrap_or("")
                .to_owned();
            !win.is_empty()
        },
        "native file window",
    )?;
    xd(&["windowactivate", "--sync", &win])?;
    tour::press_control(&bus, "First Workshop Chat")?;
    atspi::wait_for(&bus, "Back to Info")?;
    let (x, y) = label_position(&win, evidence, &["Second", "Workshop", "Chat"], None)?;
    let (input_x, input_y) = label_position(&win, evidence, &["Message", "Worker"], None)?;
    let focus_composer = || {
        xd(&[
            "mousemove",
            "--window",
            &win,
            &input_x.to_string(),
            &input_y.to_string(),
            "click",
            "1",
        ])
    };
    let pid = engine.0.id().to_string();
    // Only stop the child launched above, and resume before any host assertion.
    assert!(
        Command::new("kill")
            .args(["-STOP", &pid])
            .status()?
            .success()
    );
    struct Resume(String);
    impl Drop for Resume {
        fn drop(&mut self) {
            let _ = Command::new("kill").args(["-CONT", &self.0]).status();
        }
    }
    let resume = Resume(pid.clone());
    xd(&[
        "mousemove",
        "--window",
        &win,
        &x.to_string(),
        &y.to_string(),
        "click",
        "1",
    ])?;
    focus_composer()?;
    xd(&["type", "Shortcut sends once"])?;
    atspi::wait_for(&bus, "Send")?;
    let crop = evidence.join("typed-crop.png");
    wait_until(
        || {
            if capture(&win, evidence, "typed-draft.png").is_err() {
                return false;
            }
            if !Command::new("magick")
                .arg(evidence.join("typed-draft.png"))
                .args([
                    "-crop",
                    "242x32+984+688",
                    "+repage",
                    "-colorspace",
                    "Gray",
                    "-negate",
                    "-resize",
                    "300%",
                    "-auto-level",
                ])
                .arg(&crop)
                .status()
                .is_ok_and(|v| v.success())
            {
                return false;
            }
            Command::new("tesseract")
                .arg(&crop)
                .args(["stdout", "--psm", "7"])
                .output()
                .is_ok_and(|r| String::from_utf8_lossy(&r.stdout).contains("Shortcut sends once"))
        },
        "typed draft visibly painted while the Engine is suspended",
    )?;
    xd(&["key", "Return", "Return"])?;
    capture(&win, evidence, "draft-during-initial-read.png")?;
    drop(resume);
    wait_until(
        || {
            client.list(Some(target)).is_ok_and(|ts| {
                ts.iter().any(|t| {
                    t.request.prompt == "Shortcut sends once"
                        && t.status == amplefile_engine::TurnStatus::Succeeded
                })
            })
        },
        "one accepted and settled shortcut send in second Chat",
    )?;
    assert_eq!(
        client
            .list(None)?
            .iter()
            .filter(|t| t.request.prompt == "Shortcut sends once")
            .count(),
        1
    );
    assert_eq!(
        amplefile_core::read_chat(&folder, target)?
            .iter()
            .filter(|m| m.role == "user" && m.content == "Shortcut sends once")
            .count(),
        1
    );
    assert!(
        !amplefile_core::read_chat(&folder, other)?
            .iter()
            .any(|m| m.content == "Shortcut sends once")
    );
    // After the live reply settles in the window, submit again through the focused Chat.
    wait_until(
        || atspi::flat(&bus).is_ok_and(|nodes| !nodes.iter().any(|n| n.name == "Stop")),
        "window observes the settled reply",
    )?;
    focus_composer()?;
    xd(&["type", "Focus still here"])?;
    xd(&["key", "Return"])?;
    wait_until(
        || {
            client.list(Some(target)).is_ok_and(|ts| {
                ts.iter()
                    .filter(|t| {
                        t.request.prompt == "Focus still here"
                            && t.status == amplefile_engine::TurnStatus::Succeeded
                    })
                    .count()
                    == 1
            })
        },
        "immediate focus and submit on the front Chat",
    )?;
    tour::press_control(&bus, "Back to Info")?;
    tour::press_control(&bus, "History")?;
    tour::press_control(&bus, "Second Workshop Chat")?;
    atspi::wait_for(&bus, "Back to History")?;
    assert!(
        !atspi::flat(&bus)?
            .iter()
            .any(|n| n.name == "Info" || n.name == "History")
    );
    focus_composer()?;
    xd(&["type", "Wait across closed windows during Back"])?;
    xd(&["key", "Return"])?;
    atspi::wait_for(&bus, "Stop")?;
    tour::press_control(&bus, "Back to History")?;
    atspi::wait_for(&bus, "History")?;
    assert!(client.list(Some(target))?.iter().any(|t| t.request.prompt
        == "Wait across closed windows during Back"
        && !t.status.is_terminal()));
    fs::write(home.join("release-turn"), b"continue")?;
    focus_composer()?;
    xd(&["type", "Start a separate Chat from History"])?;
    xd(&["key", "Return"])?;
    wait_until(
        || {
            client.list(None).is_ok_and(|turns| {
                turns.iter().any(|t| {
                    t.request.chat_id != target
                        && t.request.prompt == "Start a separate Chat from History"
                        && t.status == amplefile_engine::TurnStatus::Succeeded
                }) && turns.iter().any(|t| {
                    t.request.chat_id == target
                        && t.request.prompt == "Wait across closed windows during Back"
                        && t.status == amplefile_engine::TurnStatus::Succeeded
                })
            })
        },
        "background reply and separate History Chat both settle",
    )?;
    tour::press_control(&bus, "Back to History")?;
    atspi::wait_for(&bus, "History")?;
    capture(&win, evidence, "returned-to-history.png")?;
    check_dividers(&win, &bus)?;
    let result = json!({"typedDraftVisibleBeforeEnter":true,"enginePausedDuringChatSwitchAndEnter":true,"consecutiveEnterCount":2,"acceptedTurns":1,"correctChat":true,"otherChatUnchanged":true,"frontChatImmediateShortcut":true,"backToHistory":true,"separateChatFromHistory":true,"backgroundReplySettled":true,"dragAndResetBothPanes":true});
    fs::write(
        evidence.join("chat-focus-results.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    println!("{result}");
    let _ = registry.kill();
    let _ = registry.wait();
    Ok(())
}
