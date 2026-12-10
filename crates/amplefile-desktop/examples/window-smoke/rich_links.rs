//! Click real table and prose links, drag across text, and leave fenced source literal.
use super::*;
use clipboard::Clipboard;

pub(super) fn scenario(evidence: &Path) -> Result<()> {
    let _wm = questions::private_manager(evidence)?;
    let accessibility = atspi::Session::start()?;
    let bus = accessibility.bus.clone();
    let state = evidence.join("state");
    let home = evidence.join("home");
    let folder = evidence.join("Link Workshop");
    let reports = folder.join("reports");
    previously_onboarded(&state)?;
    for d in [&home, &reports, &folder.join("archive")] {
        fs::create_dir_all(d)?;
    }
    let scope = amplefile_core::Registry::connect(&state, &folder)?;
    for p in [
        folder.join("minutes.txt"),
        reports.join("Plan Notes.md"),
        reports.join("appendix.md"),
        reports.join("budget.csv"),
        folder.join("archive/old.md"),
        reports.join("old.md"),
    ] {
        fs::write(p, "Private file-link fixture.")?;
    }
    let title = "Project Ledger";
    let reply = "See [Minutes](minutes.txt).\n\n| Document | Details |\n| --- | --- |\n| [Forecast][plan] | `budget.csv` |\n| [Missing](none.txt) | [Ambiguous](old.md) |\n\n```text\nminutes.txt\n  retain  \n\n```\n\n> [Journal](minutes.txt)\n\n| Material | Index | Supplement |\n| --- | --- | ---: |\n| ReferenceDocumentation | PublicationIndex | [Appendix](reports/appendix.md) |\n\n![Diagram](https://example.invalid/diagram.png)\n\n[plan]: reports/Plan%20Notes.md#L2";
    let chat = "rich-document";
    amplefile_core::append_chat_message_pinned(
        &folder,
        &scope.id,
        chat,
        &amplefile_core::ChatMessage {
            id: "rich-title".into(),
            role: "system".into(),
            content: title.into(),
            created_at: "2026-12-01T01:00:00Z".into(),
            kind: Some("conversation_title".into()),
            details: serde_json::Map::from_iter([("titleSource".into(), json!("manual"))]),
        },
    )?;
    amplefile_core::append_chat_message_pinned(
        &folder,
        &scope.id,
        chat,
        &amplefile_core::ChatMessage::turn("fixture".into(), "assistant", reply.into(), 1),
    )?;
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop binary")?
        .join("amplefile-desktop");
    let app = WindowProcess(
        Command::new(bin)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_SESSION_TYPE", "x11")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env("PATH", "/usr/bin:/bin")
            .arg(&folder)
            .stderr(fs::File::create(evidence.join("window.log"))?)
            .spawn()?,
        state.clone(),
    );
    let window = app.file_window("^(AmpleFile|Link Workshop)$")?;
    let w = window.as_str();
    xd(&["windowactivate", "--sync", w])?;
    wait_for_first_paint(w)?;
    accessibility.find(atspi::Role::ListBox, "Link Workshop contents")?;
    xd(&["windowsize", w, "1280", "800"])?;
    tour::press_control(&bus, &format!("{title} — Link Workshop"))?;
    let panel = Some((960, 120, 1277, 691));
    let locate = |word: &str| label_position(w, evidence, &[word], panel);
    let click = |label: &str| click_label_in(w, evidence, &[label], None, panel, "1");
    let click_link = |name: &str| -> Result<()> {
        let (x, y, width, height) =
            accessibility.bounds_when(atspi::Role::Button, name, |_| Ok(true))?;
        xd(&[
            "mousemove",
            &(x + width / 2).to_string(),
            &(y + height / 2).to_string(),
            "click",
            "1",
        ])?;
        Ok(())
    };
    let selected = |file: &str| -> Result<()> {
        let expected = folder.join(file);
        let name = expected
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or("Invalid fixture filename")?;
        let parent = expected.parent().ok_or("Missing fixture parent")?;
        let listing = format!(
            "{} contents",
            parent.file_name().unwrap_or_default().to_string_lossy()
        );
        accessibility
            .find_when(atspi::Role::ListItem, name, |item| {
                let location = fs::read(state.join("native-window/tabs.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                    .and_then(|tabs| {
                        let active = tabs["active"].as_u64()? as usize;
                        serde_json::from_value::<Vec<u8>>(tabs["tabs"][active]["location"].clone())
                            .ok()
                    });
                Ok(
                    location.as_deref() == Some(parent.as_os_str().as_encoded_bytes())
                        && atspi::is_selected(item)?
                        && atspi::inside(item, &listing)?,
                )
            })
            .map_err(|error| format!("Selected {file} in its containing folder: {error}"))?;
        atspi::wait_for(&bus, "Message Worker")?;
        Ok(())
    };
    click_link("Plan Notes.md")?;
    selected("reports/Plan Notes.md")?;
    locate("Journal")?;
    capture(w, evidence, "table-file.png")?;
    click("minutes.txt")?; // The same filename appears as a linked label and as literal code.
    click("Missing")?;
    click("Ambiguous")?;
    thread::sleep(Duration::from_millis(250));
    selected("reports/Plan Notes.md")?;
    click("Journal")?;
    selected("minutes.txt")?;
    click("budget.csv")?;
    selected("reports/budget.csv")?;
    click("Journal")?;
    selected("minutes.txt")?;
    fs::write(folder.join("archive/budget.csv"), "Now ambiguous.")?;
    click("budget.csv")?;
    wait_until(
        || {
            accessibility
                .visible(atspi::Role::Button, "budget.csv")
                .is_ok_and(|present| !present)
        },
        "the ambiguous file target was removed after the click",
    )?;
    selected("minutes.txt")?;
    // A single drag selects text across both table cells without opening either file.
    let (x, y) = locate("Forecast")?;
    let (end, _) = locate("budget.csv")?;
    let drag_copy = |start_x: u32, start_y: u32, end_x: u32, end_y: u32| -> Result<()> {
        xd(&[
            "mousemove",
            "--window",
            w,
            &start_x.to_string(),
            &start_y.to_string(),
            "mousedown",
            "1",
            "sleep",
            "0.08",
            "mousemove",
            "--window",
            w,
            &end_x.to_string(),
            &end_y.to_string(),
            "sleep",
            "0.08",
            "mouseup",
            "1",
            "key",
            "ctrl+c",
        ])?;
        Ok(())
    };
    drag_copy(x - 25, y, end + 47, y)?;
    let clipboard = Clipboard::open()?;
    let mut selection = String::new();
    wait_until(
        || {
            selection = clipboard.read(b"UTF8_STRING").unwrap_or_default();
            selection == "Forecast\tbudget.csv"
        },
        "selected text across both table cells on the clipboard",
    )?;
    selected("minutes.txt")?;
    capture(w, evidence, "table-selection.png")?;
    let (x, y) = locate("minutes.txt")?;
    let (end, bottom) = locate("retain")?;
    drag_copy(x - 34, y, end + 53, bottom)?;
    wait_until(
        || {
            clipboard
                .read(b"UTF8_STRING")
                .is_ok_and(|text| text == "minutes.txt\n  retain  ")
        },
        "two lines of literal fenced source on the clipboard",
    )?;
    label_position(w, evidence, &["Plain", "Text"], panel)?;
    click("Copy")?;
    locate("Copied")?;
    fs::copy(
        evidence.join("locate-control.png"),
        evidence.join("copied-code.png"),
    )?;
    wait_until(
        || {
            clipboard
                .read(b"UTF8_STRING")
                .is_ok_and(|text| text == "minutes.txt\n  retain  \n")
        },
        "full fenced source including its indentation, trailing spaces and final empty line",
    )?;
    // Match the release's original Markdown copy, including the table, fence,
    // image source and reference definition that were transformed for display.
    let (_, last_y) = locate("Diagram")?;
    xd(&[
        "mousemove",
        "--window",
        w,
        "993",
        &(last_y + 29).to_string(),
        "sleep",
        "0.15",
        "click",
        "1",
    ])?;
    wait_until(
        || {
            clipboard
                .read(b"UTF8_STRING")
                .is_ok_and(|text| text == reply)
        },
        "complete original Markdown on the clipboard",
    )?;
    let divider = accessibility.find(atspi::Role::Separator, "Resize the panel")?;
    let (x, y, width, height) = divider.screen_bounds(&bus)?;
    if width <= 0 || height <= 0 {
        return Err(
            format!("No pointer target for panel divider at {x}, {y}, {width}, {height}").into(),
        );
    }
    let start = x + width / 2;
    let end = start + 25;
    let y = (y + height / 2).to_string();
    xd(&[
        "mousemove",
        &start.to_string(),
        &y,
        "mousedown",
        "1",
        "mousemove",
        &end.to_string(),
        &y,
        "mouseup",
        "1",
    ])?;
    let panel_width = || {
        fs::read(state.join("native-window/pane-widths.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|widths| widths["inspector"].as_f64())
    };
    wait_until(
        || panel_width() == Some(295.),
        "the dragged panel width was saved",
    )?;
    wait_until(
        || {
            divider
                .screen_bounds(&bus)
                .is_ok_and(|(new_x, _, _, _)| new_x == x + 25)
        },
        "the dragged panel reached its new bounds",
    )?;
    let (new_x, new_y, new_width, new_height) = accessibility.bounds_when(
        atspi::Role::Separator,
        "Resize the panel",
        atspi::in_active_window,
    )?;
    xd(&[
        "mousemove",
        &(new_x + new_width / 2).to_string(),
        &(new_y + new_height / 2).to_string(),
        "click",
        "1",
    ])?;
    accessibility.find_when(
        atspi::Role::Separator,
        "Resize the panel",
        atspi::is_focused,
    )?;
    xd(&["key", "Home"])?;
    wait_until(
        || panel_width() == Some(270.),
        "the inspector reaches its minimum width",
    )?;
    wait_until(
        || {
            divider
                .screen_bounds(&bus)
                .is_ok_and(|(new_x, _, _, _)| new_x == x + 50)
        },
        "the resized panel reached its new bounds",
    )?;
    click_link("Plan Notes.md")?;
    selected("reports/Plan Notes.md")?;
    locate("Journal")?;
    capture(w, evidence, "table-narrow.png")?;
    // The right-aligned link in the wide table starts outside the narrow viewport.
    let (x, y) = locate("Material")?;
    xd(&[
        "mousemove",
        "--window",
        w,
        &x.to_string(),
        &y.to_string(),
        "click",
        "--repeat",
        "12",
        "--delay",
        "40",
        "7",
    ])?;
    click("Appendix")?;
    selected("reports/appendix.md")?;
    locate("Journal")?;
    capture(w, evidence, "table-scrolled.png")?;
    let record = json!({"tableReference":"reports/Plan Notes.md","tableInlineCode":"reports/budget.csv","quoteLink":"minutes.txt","fencedFilenameInert":true,"missingAndAmbiguousInert":true,"staleTargetRechecked":true,"selection":selection,"multilineFencedSelection":"minutes.txt\n  retain  ","copiedCode":"minutes.txt\n  retain  \n","languageLabel":"Plain Text","narrowScrolledRightAlignedLink":"reports/appendix.md","copiedOriginalMarkdown":true,"narrowPaneClick":true,"chatStayedOpen":true});
    fs::write(
        evidence.join("rich-links.json"),
        serde_json::to_vec_pretty(&record)?,
    )?;
    println!("{record}");
    Ok(())
}
