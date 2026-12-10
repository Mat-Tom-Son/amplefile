//! Observe the dialog edge and overlay in the rendered window, including the first frame.
use super::*;

fn watch(
    read: impl Fn() -> Result<Vec<u8>>,
    send: impl FnOnce() -> Result<()> + Send,
) -> Result<Vec<(u128, Vec<u8>)>> {
    let mut frames = vec![(0, settled(&read)?)];
    std::thread::scope(|scope| {
        let start = Instant::now();
        let input = scope.spawn(|| send().map_err(|error| error.to_string()));
        // Sample while the input sender is still waiting for X11. A busy
        // server can already have presented the first frame by the time the
        // sender or xdotool returns.
        let mut next = start;
        let mut last_sample = start;
        let mut longest_gap = Duration::ZERO;
        while start.elapsed() < Duration::from_secs(15) {
            let current = read()?;
            let now = Instant::now();
            longest_gap = longest_gap.max(now - last_sample);
            last_sample = now;
            let elapsed = (now - start).as_millis();
            let (last_change, pixels) = &frames[frames.len() - 1];
            if *pixels != current {
                frames.push((elapsed, current));
            } else if frames.len() > 1 && elapsed - last_change >= 550 {
                break;
            }
            next = (next + Duration::from_millis(5)).max(Instant::now());
            sleep(next.saturating_duration_since(Instant::now()));
        }
        input.join().map_err(|_| "Dialog input sender panicked")??;
        if frames.len() < 3 && longest_gap >= Duration::from_millis(30) {
            eprintln!(
                "Dialog pixel sampling gap was {} ms",
                longest_gap.as_millis()
            );
        }
        Ok(frames)
    })
}

fn summary(frames: &[(u128, Vec<u8>)]) -> Value {
    json!(
        frames
            .iter()
            .map(|(time, pixels)| json!([
                time,
                format!("{:x}", Sha256::digest(pixels))[..12].to_string()
            ]))
            .collect::<Vec<_>>()
    )
}

fn settled(read: impl Fn() -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    let mut previous = read()?;
    let mut last_change = Instant::now();
    wait(
        || {
            let pixels = read()?;
            if pixels != previous {
                previous = pixels;
                last_change = Instant::now();
            }
            Ok(last_change.elapsed() >= Duration::from_millis(300))
        },
        "the baseline dialog sample area to settle",
    )?;
    Ok(previous)
}

fn expect_entrance(
    frames: &[(u128, Vec<u8>)],
    dialog: &str,
    mode: &str,
    reduced: bool,
) -> Result<()> {
    if (reduced && frames.len() != 2) || (!reduced && frames.len() < 3) {
        return Err(format!(
            "Unexpected {dialog} entrance in {mode}, reduced={reduced}: {}. Sample colors: {:?}",
            summary(frames),
            frames
                .iter()
                .map(|(_, pixels)| {
                    pixels
                        .chunks_exact(3)
                        .map(|rgb| [rgb[0], rgb[1], rgb[2]])
                        .collect::<std::collections::BTreeSet<_>>()
                })
                .collect::<Vec<_>>()
        )
        .into());
    }
    Ok(())
}

fn chat_dialogs(
    d: &Display,
    id: u32,
    log: &Path,
    mode: &str,
    reduced: bool,
    folder: &str,
) -> Result<Value> {
    // The pixel observer has its own connection so a synchronous XTEST
    // request from the input sender cannot block its reads.
    let pixels = Display::open()?;
    let backdrop = || pixels.dialog_strip(id, 755, 68, 78);
    let open_menu = |title: &str, entry: &str| -> Result<()> {
        d.point_at(id, 24, 24)?;
        let (stride, before_menu) = pixels.window_pixels(id)?;
        activate("push button", &format!("Actions for {title} in {folder}"))?;
        let (x, y, width, height) = d.control_bounds(id, "menu item", entry)?;
        let sample_x = x + 5;
        let sample_y = y + 3;
        let rows = u16::try_from(height - 6)?;
        let mut ordinary = Vec::new();
        for row in sample_y..sample_y + rows as i16 {
            let offset = (usize::try_from(row)? * stride + usize::try_from(sample_x)?) * 4;
            let pair = before_menu
                .get(offset..offset + 8)
                .ok_or("Chat menu item is outside the window")?;
            ordinary.extend_from_slice(&[pair[2], pair[1], pair[0], pair[6], pair[5], pair[4]]);
        }
        wait(
            || Ok(pixels.dialog_strip(id, sample_x, sample_y, rows)? != ordinary),
            "the Chat menu item paint",
        )?;
        d.point_at(id, x + width / 2, y + height / 2)?;
        Ok(())
    };
    open_menu("Original title", "Rename…")?;
    d.press(true)?;
    let rename = watch(backdrop, || d.press(false))?;
    expect_entrance(&rename, "Rename Chat", mode, reduced)?;
    control("--focused", "entry", "Chat Title")?;
    xd(&["key", "--clearmodifiers", "ctrl+a", "BackSpace"])?;
    wait(
        || Ok(control("--text", "entry", "Chat Title")?.is_empty()),
        "the empty Chat Title after Select All and Backspace",
    )?;
    xd(&["key", "Return"])?;
    control("--focused", "entry", "Chat Title")?;
    sleep(Duration::from_millis(100));
    if backdrop()? != rename.last().unwrap().1 {
        return Err("empty rename dismissed the dialog".into());
    }
    xd(&["type", "--clearmodifiers", "New title"])?;
    wait(
        || Ok(control("--text", "entry", "Chat Title")? == "New title"),
        "the exact replacement title before Save",
    )?;
    xd(&["key", "Return"])?;
    wait(
        || {
            let contents = fs::read_to_string(log)
                .map_err(|error| format!("Read renamed Chat at {}: {error}", log.display()))?;
            let last: Value = serde_json::from_str(contents.lines().last().unwrap())?;
            Ok(last["kind"] == "conversation_title" && last["content"] == "New title")
        },
        "saved exact replacement chat title",
    )?;
    wait(|| Ok(backdrop()? == rename[0].1), "dismissed rename")?;
    let bare_window = backdrop()?;
    let renamed_chat = fs::read(log)
        .map_err(|error| format!("Read Chat before Cancel at {}: {error}", log.display()))?;
    open_menu("New title", "Delete…")?;
    d.press(true)?;
    let delete = watch(backdrop, || d.press(false))?;
    expect_entrance(&delete, "Delete Chat", mode, reduced)?;
    d.click(id, 330, 300)?;
    sleep(Duration::from_millis(150));
    if backdrop()? != delete.last().unwrap().1 {
        return Err("outside click dismissed destructive confirmation".into());
    }
    // The destructive confirmation initially focuses Cancel. Verify both
    // directions wrap inside the dialog before accepting focused Cancel.
    if reduced {
        control("--focused", "push button", "Cancel")
            .map_err(|error| format!("Initial Delete confirmation focus: {error}"))?;
        for (key, focused) in [
            ("Tab", "Delete"),
            ("Tab", "Cancel"),
            ("shift+Tab", "Delete"),
            ("shift+Tab", "Cancel"),
        ] {
            xd(&["key", key])?;
            control("--focused", "push button", focused)
                .map_err(|error| format!("After pressing {key}: {error}"))?;
        }
    }
    let (x, y) = d.control_center(id, "push button", "Cancel")?;
    let cancel = watch(backdrop, || {
        if reduced {
            xd(&["key", "Return"])
        } else {
            d.click(id, x, y)
        }
    })?;
    let still_present = fs::read(log)
        .map_err(|error| format!("Read Chat after Cancel at {}: {error}", log.display()))?;
    if (reduced && cancel.len() != 2)
        || (!reduced && cancel.len() < 3)
        || cancel.last().unwrap().1 != bare_window
        || still_present != renamed_chat
    {
        return Err(format!(
            "Cancel failed to return to the unchanged chat: {}",
            summary(&cancel)
        )
        .into());
    }
    Ok(
        json!({"renameOpeningMsAndPixels": summary(&rename), "emptyRenameStayedOpen":true,
        "savedExactReplacementTitle":true, "deleteOpeningMsAndPixels":summary(&delete),
        "outsideClickKeptConfirmation":true,"cancelKeptChat":true,"cancelMethod":if reduced {"Tab traversal and Enter"} else {"pointer"},"cancelMsAndPixels":summary(&cancel)}),
    )
}

fn trial(d: &Display, app: &Path, mode: &str, reduced: bool) -> Result<Value> {
    let scratch = TempDir::new()?;
    // The motion journey uses three file rows. Large-directory work has its
    // own benchmark and can obscure the frame sequence with unrelated layout.
    let folder = fixture_with_rows(scratch.path(), 3)?;
    profile(scratch.path(), &folder)?;
    let identity: Value =
        serde_json::from_slice(&fs::read(folder.join(".amplefile/connected-folder.json"))?)?;
    let folder_id = identity["id"]
        .as_str()
        .ok_or("The dialog fixture has no folder ID")?;
    fs::write(
        scratch.path().join("state/smart-search.json"),
        json!({"version": 2, "folders": {folder_id: {"mode": "paused"}}}).to_string(),
    )?;
    let logs = folder.join(".amplefile/conversations");
    fs::create_dir_all(&logs)?;
    let chat = logs.join("conversation-12345678-1234-4234-8234-123456789abc.jsonl");
    fs::write(
        &chat,
        format!(
            "{}\n{}\n",
            json!({"id":"seed-title","role":"system","content":"Original title","kind":"conversation_title","titleSource":"manual","createdAt":"2026-01-01T12:00:00Z"}),
            json!({"id":"seed-user","role":"user","content":"Hello","createdAt":"2026-01-01T12:00:02Z"})
        ),
    )?;
    fs::write(
        scratch.path().join("state/native-window/appearance.json"),
        json!({"version":1,"mode":mode,"motion":if reduced {"reduce"} else {"system"}}).to_string(),
    )?;
    let run = launch(app, false, scratch.path(), &folder, "dialog-motion")?;
    let mut id = None;
    wait(
        || {
            id = d.window(Some(run.child.id()))?;
            Ok(id.is_some())
        },
        "file window",
    )?;
    let id = id.unwrap();
    d.first_frame(id, "file window paint")?;
    d.prepare(id)?;
    control("--wait", "list item", "Item-0003.txt")?;
    d.first_frame(id, "resized file window paint")?;
    let open = d.keys(&[0xffe3, 0xffe1, b'g' as u32])?;
    let escape = d.keys(&[0xff1b])?;
    let mut samples = Vec::new();
    // Read the edge above the input and the backdrop in the empty file list. Map the first
    // sheet before recording so software shader compilation cannot consume
    // the transition's presentation interval.
    let display = Display::open()?;
    let sheet_edge = || {
        let mut pixels = display.dialog_strip(id, 410, 52, 34)?;
        pixels.extend(display.dialog_strip(id, 800, 500, 24)?);
        Ok(pixels)
    };
    let before = settled(sheet_edge)?;
    d.chord(&open)?;
    control("--focused", "combo box", "Folder or file path")?;
    wait(|| Ok(sheet_edge()? != before), "first Go to Folder paint")?;
    d.chord(&escape)?;
    control("--wait", "list item", "Item-0003.txt")?;
    wait(
        || Ok(sheet_edge()? == before),
        "first Go to Folder dismissal",
    )?;
    for keyboard in [true, false] {
        let opening = watch(sheet_edge, || d.chord(&open))?;
        expect_entrance(&opening, "Go to Folder", mode, reduced)?;
        let closing = watch(sheet_edge, || {
            if keyboard {
                d.chord(&escape)
            } else {
                d.click(id, 330, 300)
            }
        })?;
        expect_entrance(&closing, "Go to Folder exit", mode, reduced)?;
        if closing.last().unwrap().1 != opening[0].1 {
            return Err(format!(
                "Dialog did not settle back to the file list: {}",
                summary(&closing)
            )
            .into());
        }
        samples.push(
            json!({"dismissal": if keyboard {"Escape"} else {"backdrop click"},
            "openingMsAndPixels":summary(&opening), "closingMsAndPixels":summary(&closing)}),
        );
    }
    let folder_name = identity["name"]
        .as_str()
        .ok_or("The dialog fixture has no folder name")?;
    let confirmations = chat_dialogs(d, id, &chat, mode, reduced, folder_name)
        .map_err(|error| format!("Chat confirmations ({mode}, reduced={reduced}): {error}"))?;
    // Reopening the window-local dialog must focus its field and select the original path.
    let dest = folder.join("Oak");
    fs::create_dir(&dest)?;
    let marker = "Navigation marker.txt";
    fs::write(dest.join(marker), b"")?;
    d.chord(&open)?;
    control("--focused", "combo box", "Folder or file path")?;
    let path = dest.to_str().ok_or("non-UTF8 fixture")?;
    xd(&["type", "--clearmodifiers", path])?;
    wait(
        || Ok(control("--text", "combo box", "Folder or file path")? == path),
        "typing replaced the selected path",
    )?;
    xd(&["key", "Return"])?;
    // The native title follows the Connected Folder even inside a subfolder.
    control("--wait", "list item", marker)?;
    Ok(
        json!({"appearance":mode, "reduceMotion":reduced,"presentations":samples,"confirmations":confirmations,"reopenSelectedInputAndNavigated":true}),
    )
}

pub fn verify(app: &Path) -> Result<()> {
    let d = Display::open()?;
    let mut runs = vec![];
    for mode in ["dark", "light"] {
        for reduced in [true, false] {
            runs.push(
                trial(&d, app, mode, reduced).map_err(|error| {
                    format!("Dialog Motion ({mode}, reduced={reduced}): {error}")
                })?,
            );
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"desktopSha256":sha(app)?,"runs":runs}))?
    );
    Ok(())
}
