use super::*;

fn entry_menu(window: &str, y: &str, index: usize, evidence: &Path, name: &str) -> Result<()> {
    xd(&["mousemove", "--window", window, "300", y, "click", "3"])?;
    thread::sleep(Duration::from_millis(120));
    capture(window, evidence, name)?;
    let mut keys = vec!["key"];
    keys.extend(std::iter::repeat_n("Down", index + 1));
    keys.push("Return");
    xd(&keys)?;
    Ok(())
}

pub fn scenario(evidence: &Path) -> Result<()> {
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
    first_row(&w, evidence)?;
    entry_menu(&w, "128", 6, evidence, "compress-menu.png")?;
    let zip = folder.join("blueprint.txt.zip");
    wait_until(
        || fs::read(&zip).is_ok_and(|v| v.starts_with(b"PK")),
        "compressed ZIP bytes",
    )?;
    thread::sleep(Duration::from_millis(250));
    entry_menu(&w, "154", 7, evidence, "extract-menu.png")?;
    let mut dialog = String::new();
    wait_until(
        || {
            dialog = xd(&[
                "search",
                "--onlyvisible",
                "--name",
                "^Resolve File Conflicts",
            ])
            .unwrap_or_default();
            !dialog.is_empty()
        },
        "review archive collision",
    )?;
    xd(&["windowfocus", &dialog])?;
    thread::sleep(Duration::from_millis(120));
    capture(&dialog, evidence, "archive-review.png")?;
    xd(&["mousemove", "--window", &dialog, "531", "400", "click", "1"])?;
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
    let large = folder.join("A large file.bin");
    std::io::copy(
        &mut fs::File::open("/dev/urandom")?.take(96 * 1024 * 1024),
        &mut fs::File::create(&large)?,
    )?;
    xd(&["windowfocus", &w, "key", "ctrl+r"])?;
    thread::sleep(Duration::from_millis(240));
    first_row(&w, evidence)?;
    let client = amplefile_host::HostClient::connect(&state)?;
    entry_menu(&w, "128", 6, evidence, "large-compress-menu.png")?;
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
    thread::sleep(Duration::from_millis(280));
    capture(&w, evidence, "archive-progress.png")?;
    xd(&["mousemove", "--window", &w, "1240", "782", "click", "1"])?;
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
        || fs::metadata(&large)?.len() != 96 * 1024 * 1024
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
