use super::*;

fn marker(pixels: &[u8], rgb: [u8; 3]) -> usize {
    pixels
        .chunks_exact(3)
        .filter(|p| p.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) < 4))
        .count()
}
pub fn scenario(evidence: &Path) -> Result<()> {
    let _manager = super::questions::private_manager(evidence)?;
    #[cfg(target_os = "linux")]
    let accessibility = atspi::Session::start()?;
    let exe = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop")?
        .join("amplefile-desktop");
    let state = evidence.join("profile");
    previously_onboarded(&state)?;
    let home = evidence.join("home");
    fs::create_dir(&home)?;
    use crate::picture_fixture::{CHAT, GREEN, PINK, UNVERIFIED};
    crate::picture_fixture::seed(&state, &state.join("management"))?;
    fs::create_dir_all(state.join("native-window"))?;
    fs::write(
        state.join("native-window/agent-chat.json"),
        serde_json::to_vec(CHAT)?,
    )?;
    let child = Command::new(&exe)
        .arg("--agent")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .stderr(fs::File::create(evidence.join("window.log"))?)
        .spawn()?;
    let app = WindowProcess(child, state);
    let mut w = String::new();
    wait_until(
        || {
            w = xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent$"]).unwrap_or_default();
            !w.is_empty()
        },
        "the picture Chat",
    )?;
    xd(&["windowactivate", "--sync", &w])?;
    let mut counts = [0; 3];
    wait_until(
        || {
            let Ok(raw) = Command::new("import")
                .args(["-window", &w, "-depth", "8", "rgb:-"])
                .output()
            else {
                return false;
            };
            counts = [PINK, GREEN, UNVERIFIED].map(|color| marker(&raw.stdout, color));
            counts[0] > 1_200 && counts[1] > 1_200 && counts[2] < 60
        },
        "the generated picture's two distinct color regions and rejection of changed bytes",
    )
    .inspect_err(|_| {
        eprintln!("Picture marker pixel counts: {counts:?}");
        let _ = capture(&w, evidence, "picture-failure.png");
    })?;
    capture(&w, evidence, "generated-pictures.png")?;
    drop(app);
    let worker_state = evidence.join("worker-profile");
    previously_onboarded(&worker_state)?;
    let folder = evidence.join("Picture Workshop");
    fs::create_dir(&folder)?;
    amplefile_core::Registry::connect(&worker_state, &folder)?;
    let bytes = crate::picture_fixture::seed(&worker_state, &folder)?;
    let child = Command::new(exe)
        .arg(&folder)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &worker_state)
        .stderr(fs::File::create(evidence.join("worker.log"))?)
        .spawn()?;
    let _worker = WindowProcess(child, worker_state.clone());
    let mut window = String::new();
    wait_until(
        || {
            window =
                xd(&["search", "--onlyvisible", "--name", "^Picture Workshop"]).unwrap_or_default();
            !window.is_empty()
        },
        "the Worker picture window",
    )?;
    xd(&["windowactivate", "--sync", &window])?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Generated pictures — Picture Workshop")?;
    #[cfg(not(target_os = "linux"))]
    click_label(&window, evidence, &["Generated", "pictures"], None)?;
    let placed = folder.join("Verified fixture.png");
    if placed.exists() {
        return Err("Rendering a picture added it to the folder".into());
    }
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Add to Folder, Verified fixture.png")?;
    #[cfg(not(target_os = "linux"))]
    click_label(&window, evidence, &["Add", "to", "Folder"], None)?;
    wait_until(
        || fs::read(&placed).is_ok_and(|b| b == bytes),
        "exact verified PNG in the Connected Folder",
    )?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Show in Files, Verified fixture.png")?;
    #[cfg(not(target_os = "linux"))]
    click_label(&window, evidence, &["Show", "in", "Files"], None)?;
    #[cfg(target_os = "linux")]
    {
        let file =
            accessibility.find_when(atspi::Role::ListItem, "Verified fixture.png", |file| {
                let state: Vec<u32> = file.call("GetState", &())?;
                Ok(state.first().is_some_and(|bits| bits & (1 << 23) != 0))
            })?;
        file.grab_focus(&accessibility.bus)?;
    }
    xd(&["key", "ctrl+c"])?;
    #[cfg(target_os = "linux")]
    {
        let clip = crate::clipboard::Clipboard::open()?;
        let uri = url::Url::from_file_path(&placed)
            .map_err(|_| "bad file URI")?
            .to_string();
        let expected = format!("{uri}\r\n");
        wait_until(
            || clip.uri_list().ok().as_deref() == Some(expected.as_str()),
            "selected picture path on system clipboard",
        )?;
    }
    capture(&window, evidence, "placed-picture.png")?;
    println!(
        "{}",
        json!({"evidence":evidence,"portableChatRendersVerifiedPicture":true,"tamperedPictureAbsent":true,"userClickAddsExactBytes":true,"showInFilesSelectsPlacedUri":true,"markerPixelCounts":counts})
    );
    Ok(())
}
