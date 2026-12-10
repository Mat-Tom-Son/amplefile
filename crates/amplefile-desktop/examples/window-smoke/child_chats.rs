//! Exercise the real Engine graph, accessible sidebar and child question endpoint.
use super::*;
use amplefile_engine::{Harness, TurnRequest};
use amplefile_host::{ConversationAct, HostClient, Surface};
pub(super) fn scenario(evidence: &Path) -> Result<()> {
    let _wm = questions::private_manager(evidence)?;
    let accessibility = atspi::Session::start()?;
    let bus = accessibility.bus.clone();
    let state = evidence.join("state");
    let home = evidence.join("home");
    let bin = evidence.join("bin");
    let folder = evidence.join("Estimates");
    previously_onboarded(&state)?;
    let paired_capture = env::var_os("AMPLEFILE_CHILD_CHAT_APPEARANCE");
    if let Some(appearance) = &paired_capture {
        let native = state.join("native-window");
        fs::copy(appearance, native.join("appearance.json"))?;
        fs::write(
            native.join("windows.json"),
            json!({
                "windows": [{"id": "primary", "bounds": [0, 0, 1440, 900], "maximized": true}],
                "front": "primary",
            })
            .to_string(),
        )?;
    }
    for dir in [&bin, &home, &folder] {
        fs::create_dir(dir)?;
    }
    let connected = amplefile_core::Registry::connect(&state, &folder)?;
    let exe = env::current_exe()?;
    let bundle = exe.parent().and_then(Path::parent).unwrap();
    symlink(&exe, bin.join("claude"))?;
    let isolated = |name: &str| -> Result<Command> {
        let mut c = Command::new(bundle.join(name));
        c.env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_SESSION_TYPE", "x11")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env(
                "PATH",
                env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
            );
        Ok(c)
    };
    let _engine = WindowProcess(
        isolated("amplefile-engine")?
            .arg("--state-root")
            .arg(&state)
            .spawn()?,
        state.clone(),
    );
    wait_until(
        || HostClient::connect(&state).is_ok(),
        "private child Engine",
    )?;
    let host = HostClient::connect(&state)?;
    host.model_catalog(true)?;
    host.choose_model(
        Some(&connected.id),
        None,
        Some(amplefile_engine::ModelChoice {
            id: Harness::ClaudeCode,
            model: "smoke-model".into(),
            thinking: None,
        }),
    )?;
    let parent = "estimate-review";
    amplefile_core::append_chat_message_pinned(
        &folder,
        &connected.id,
        parent,
        &amplefile_core::ChatMessage::turn(
            "earlier".into(),
            "user",
            "Review the estimates".into(),
            1,
        ),
    )?;
    amplefile_core::append_chat_message_pinned(
        &folder,
        &connected.id,
        parent,
        &amplefile_core::ChatMessage {
            id: "manual-title".into(),
            role: "system".into(),
            content: "Estimate Review".into(),
            created_at: "2026-12-01T01:00:00Z".into(),
            kind: Some("conversation_title".into()),
            details: serde_json::Map::from_iter([("titleSource".into(), json!("manual"))]),
        },
    )?;
    let app = WindowProcess(
        isolated("amplefile-desktop")?
            .arg(&folder)
            .stderr(fs::File::create(evidence.join("window.log"))?)
            .spawn()?,
        state.clone(),
    );
    let press = |label: &str| tour::press_control(&bus, label);
    let open_child = |title: &str| -> Result<()> {
        let prefix = format!("{title}, ");
        let mut row = None;
        wait_until(
            || {
                row = atspi::flat(&bus).ok().and_then(|items| {
                    items.into_iter().find(|item| {
                        item.name.starts_with(&prefix)
                            && item.has_role(&bus, atspi::Role::Button).unwrap_or(false)
                    })
                });
                row.is_some()
            },
            &format!("the sidebar Child Chat {title}"),
        )?;
        let label = row.ok_or("Missing Child Chat")?.name;
        accessibility.activate(atspi::Role::Button, &label)
    };
    let expand = |title: &str| -> Result<()> {
        let show = format!("Show child Chats of {title}");
        let hide = format!("Hide child Chats of {title}");
        let mut collapsed = false;
        wait_until(
            || {
                collapsed = accessibility
                    .visible(atspi::Role::Button, &show)
                    .unwrap_or(false);
                collapsed
                    || accessibility
                        .visible(atspi::Role::Button, &hide)
                        .unwrap_or(false)
            },
            &format!("the sidebar disclosure for {title}"),
        )?;
        if collapsed {
            accessibility.activate(atspi::Role::Button, &show)?;
        }
        Ok(())
    };
    let window = app.file_window("^Estimates")?;
    xd(&["windowactivate", "--sync", &window])?;
    wait_for_first_paint(&window)?;
    press("Estimate Review — Estimates")?;
    let task = Uuid::new_v4();
    host.start_worker(
        TurnRequest {
            id: task,
            chat_id: parent.into(),
            cwd: folder.clone(),
            harness: Harness::ClaudeCode,
            prompt: "Wait across closed windows for estimates".into(),
            model: Some("smoke-model".into()),
        },
        &connected.id,
    )?;
    let delegate = |parent, title: &str| {
        let id = Uuid::new_v4();
        host.harness_tool(parent,id,"delegate_task".into(),json!({"title":title,"task":format!("Wait across closed windows: {title}"),"mode":"async"})).map(|_|id)
    };
    let child = delegate(task, "Compare Prices")?;
    let leaf = delegate(child, "Tax Detail")?;
    let child_chat = host.get(child)?.request.chat_id;
    let leaf_chat = host.get(leaf)?.request.chat_id;
    let rows = host.child_chats(vec![connected.id.clone()])?;
    assert!(
        rows.iter()
            .any(|c| c.chat == child_chat && c.parent == parent)
    );
    assert!(
        rows.iter()
            .any(|c| c.chat == leaf_chat && c.parent == child_chat)
    );
    assert!(host.child_chats(vec!["other-folder".into()])?.is_empty());
    host.conversation(
        Uuid::new_v4(),
        Some(&connected.id),
        ConversationAct::Ask {
            task: leaf,
            question: "Which tax rate should I use?".into(),
            options: vec!["Use eight percent".into()],
            respondent: "person".into(),
            asynchronous: true,
        },
        Surface::Cli,
    )?;
    press("Show child Chats of Estimate Review")?;
    open_child("Compare Prices")?;
    atspi::wait_for(&bus, "Back to Estimate Review")?;
    if paired_capture.is_some() {
        capture(&window, evidence, "child-chat.png")?;
    }
    expand("Compare Prices")?;
    open_child("Tax Detail")?;
    atspi::wait_for(&bus, "Back to Compare Prices")?;
    assert!(
        !atspi::flat(&bus)?
            .iter()
            .any(|n| n.name == "Message Worker" || n.name == "Send Message")
    );
    capture(&window, evidence, "child-question.png")?;
    press("Use eight percent")?;
    fs::write(home.join("release-turn"), b"release")?;
    wait_until(
        || {
            host.person_questions(Some(&connected.id), &leaf_chat)
                .is_ok_and(|q| q.is_empty())
        },
        "question answered",
    )?;
    wait_until(
        || {
            host.list(Some(&leaf_chat))
                .is_ok_and(|ts| ts.len() == 2 && ts.iter().all(|t| t.status.is_terminal()))
        },
        "one settled child continuation",
    )?;
    press("Back to Compare Prices")?;
    atspi::wait_for(&bus, "Back to Estimate Review")?;
    press("Back to Estimate Review")?;
    atspi::wait_for(&bus, "Message Worker")?;
    assert_eq!(host.list(Some(&leaf_chat))?.len(), 2);
    let projection = host.child_chats(vec![connected.id.clone()])?;
    assert!(
        projection
            .iter()
            .any(|r| r.chat == leaf_chat && r.status == "Done"),
        "{projection:?}"
    );
    wait_until(
        || {
            host.list(Some(parent))
                .is_ok_and(|r| r.iter().all(|t| t.status.is_terminal()))
        },
        "parent ready for next turn",
    )?;
    let provider = Uuid::new_v4();
    host.start_worker(
        TurnRequest {
            id: provider,
            chat_id: parent.into(),
            cwd: folder.clone(),
            harness: Harness::ClaudeCode,
            prompt: "Provider child acceptance".into(),
            model: Some("smoke-model".into()),
        },
        &connected.id,
    )?;
    wait_until(
        || {
            host.get(provider).is_ok_and(|t| {
                t.native_question.as_deref() == Some("provider-nested") && t.interaction.is_some()
            })
        },
        "provider question pinned to nested child",
    )?;
    expand("Estimate Review")?;
    open_child("Native researcher")?;
    expand("Native researcher")?;
    open_child("Native reviewer")?;
    atspi::wait_for(&bus, "Back to Native researcher")?;
    accessibility.activate(atspi::Role::CheckBox, "Estimate with tax")?;
    capture(&window, evidence, "provider-question.png")?;
    accessibility.activate(atspi::Role::Button, "Send Answer")?;
    wait_until(
        || {
            host.get(provider)
                .is_ok_and(|t| t.status == amplefile_engine::TurnStatus::Succeeded)
        },
        "provider question answered",
    )?;
    let current = host.get(provider)?;
    let nested = current
        .native_children
        .iter()
        .find(|c| c.id == "provider-nested")
        .ok_or("child missing")?;
    assert_eq!(nested.parent.as_deref(), Some("provider-worker"));
    assert_eq!(nested.status, "Done");
    assert!(
        nested
            .steps
            .iter()
            .any(|step| step.text == "The estimate includes tax.")
    );
    assert!(!current.reply.contains("The estimate includes tax."));
    capture(&window, evidence, "provider-child.png")?;
    press("Back to Native researcher")?;
    press("Back to Estimate Review")?;
    fs::write(
        evidence.join("provider-child.json"),
        serde_json::to_vec_pretty(nested)?,
    )?;
    fs::write(
        evidence.join("child-journey.json"),
        serde_json::to_vec_pretty(
            &json!({"parent":"Estimate Review","child":"Compare Prices","nestedChild":"Tax Detail","otherFolderEmpty":true,"composerAbsentInChild":true,"questionAnswered":"Use eight percent","childTurns":2,"childState":"Done","backReturnedOneLevelTwice":true}),
        )?,
    )?;
    Ok(())
}
