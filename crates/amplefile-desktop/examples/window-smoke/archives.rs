use super::*;

pub fn scenario(evidence: &Path) -> Result<()> {
    let accessibility = atspi::Session::start()?;
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop executable")?
        .join("amplefile-desktop");
    let folder = evidence.join("Archive Fixture");
    let home = evidence.join("home");
    let state = evidence.join("profile");
    previously_onboarded(&state)?;
    fs::create_dir_all(&folder)?;
    fs::create_dir_all(&home)?;
    let original = folder.join("blueprint.txt");
    let bytes = b"Content carried by the native archive round trip.";
    fs::write(&original, bytes)?;
    let child = Command::new(bin)
        .arg(&folder)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .stderr(fs::File::create(evidence.join("window.log"))?)
        .spawn()?;
    let _process = WindowProcess(child, state.clone());
    let mut w = String::new();
    wait_until(
        || {
            w = xd(&["search", "--onlyvisible", "--name", "^Archive Fixture"]).unwrap_or_default();
            !w.is_empty()
        },
        "native archive fixture",
    )?;
    xd(&["windowfocus", &w])?;
    let entry_menu = |file, command, image| {
        let row = accessibility.find(atspi::Role::ListItem, file)?;
        let (x, y, width, height) = row.screen_bounds(&accessibility.bus)?;
        xd(&[
            "mousemove",
            &(x + width.min(100) / 2).to_string(),
            &(y + height / 2).to_string(),
            "click",
            "3",
        ])?;
        accessibility.find(atspi::Role::MenuItem, command)?;
        capture(&w, evidence, image)?;
        accessibility.activate(atspi::Role::MenuItem, command)
    };
    entry_menu(
        "blueprint.txt",
        "Compress “blueprint.txt”",
        "compress-menu.png",
    )?;
    let zip = folder.join("blueprint.txt.zip");
    wait_until(
        || fs::read(&zip).is_ok_and(|v| v.starts_with(b"PK")),
        "compressed ZIP bytes",
    )?;
    entry_menu(
        "blueprint.txt.zip",
        "Extract “blueprint.txt.zip”",
        "extract-menu.png",
    )?;
    accessibility.find(
        atspi::Role::Dialog,
        "“blueprint.txt” already exists in Archive Fixture",
    )?;
    capture(&w, evidence, "archive-review.png")?;
    accessibility.activate(atspi::Role::Button, "Keep Both")?;
    wait_until(
        || {
            fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| e.path() != original && fs::read(e.path()).is_ok_and(|v| v == bytes))
        },
        "extracted Keep Both copy",
    )?;
    if fs::read(&original)? != bytes {
        return Err("Existing file changed".into());
    }
    capture(&w, evidence, "archive-result.png")?;
    // Produce an ordinary incompressible file to keep the native streaming
    // operation visible long enough to stop through the window.
    use std::io::Read;
    const LARGE_FILE_BYTES: u64 = 384 * 1024 * 1024;
    let large = folder.join("A large file.bin");
    std::io::copy(
        &mut fs::File::open("/dev/urandom")?.take(LARGE_FILE_BYTES),
        &mut fs::File::create(&large)?,
    )?;
    let client = amplefile_host::HostClient::connect(&state)?;
    entry_menu(
        "A large file.bin",
        "Compress “A large file.bin”",
        "large-compress-menu.png",
    )?;
    let records = state.join("cli/receipts/act.jsonl");
    let mut operation = None;
    wait_until(
        || {
            let Some(id) = fs::read_to_string(&records).ok().and_then(|s| {
                s.lines()
                    .rev()
                    .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                    .find(|v| v["command"] == "files.compress" && v["outcome"] == "accepted")
                    .and_then(|v| {
                        v["requestId"]
                            .as_str()
                            .and_then(|s| Uuid::parse_str(s).ok())
                    })
            }) else {
                return false;
            };
            operation = Some(id);
            client
                .file_operation_status(id)
                .is_ok_and(|r| r.is_some_and(|s| s.bytes_done > 0 && s.stage == "compressing"))
        },
        "host reports streaming archive bytes",
    )?;
    let stop = accessibility.find_when(atspi::Role::Button, "Stop Compressing", |node| {
        // ATSPI_STATE_SENSITIVE
        let state: Vec<u32> = node.call("GetState", &())?;
        Ok(state.first().is_some_and(|bits| bits & (1 << 24) != 0))
    })?;
    capture(&w, evidence, "archive-progress.png")?;
    stop.activate(&accessibility.bus)?;
    wait_until(
        || {
            fs::read_to_string(&records)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .any(|v| v["command"] == "files.stop-operation" && v["outcome"] == "ok")
        },
        "native Stop act",
    )?;
    wait_until(
        || {
            client
                .file_operation_status(operation.unwrap())
                .is_ok_and(|s| s.is_none())
        },
        "archive cleanup after Stop",
    )?;
    if folder.join("A large file.bin.zip").exists()
        || fs::metadata(&large)?.len() != LARGE_FILE_BYTES
    {
        return Err(
            "Stopped compression changed the source or placed an incomplete archive".into(),
        );
    }
    println!(
        "{}",
        json!({"evidence":evidence,"compress":true,"extract":true,"keepBothPreservesOriginal":true,"stopStreamingArchive":true})
    );
    Ok(())
}
