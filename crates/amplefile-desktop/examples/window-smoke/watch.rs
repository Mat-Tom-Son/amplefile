use super::*;

fn selected(w: &str, y: usize) -> bool {
    sample_color(w, 515, y, [54, 91, 130])
}

pub fn scenario(evidence: &Path) -> Result<()> {
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop")?
        .join("amplefile-desktop");
    let folder = evidence.join("Watch Fixture");
    fs::create_dir(&folder)?;
    let path = folder.join("Sample.png");
    let image = |color| image::RgbImage::from_pixel(97, 81, image::Rgb(color)).save(&path);
    image([244u8, 24, 33])?;
    let home = evidence.join("home");
    fs::create_dir(&home)?;
    let profile = evidence.join("profile");
    previously_onboarded(&profile)?;
    let launch = || {
        let mut cmd = Command::new(&bin);
        cmd.env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile);
        cmd
    };
    let child = launch()
        .arg(&folder)
        .stderr(fs::File::create(evidence.join("window.log"))?)
        .spawn()?;
    let _app = WindowProcess(child, profile.clone());
    let mut windows = vec![];
    let find = || {
        xd(&["search", "--onlyvisible", "--name", "^Watch Fixture"])
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    wait_until(
        || {
            windows = find();
            windows.len() == 1
        },
        "watch window",
    )?;
    let first = windows[0].clone();
    xd(&["windowfocus", &first])?;
    first_row(&first, evidence)?;
    xd(&["key", "ctrl+n"])?;
    let mut new_window = String::new();
    wait_until(
        || {
            new_window = xd(&[
                "search",
                "--onlyvisible",
                "--class",
                "com.amplefile.desktop.rust-development",
            ])
            .unwrap_or_default()
            .lines()
            .find(|w| *w != first)
            .unwrap_or("")
            .to_owned();
            !new_window.is_empty()
        },
        "new home window",
    )?;
    xd(&["windowfocus", &new_window])?;
    if !launch().arg(&folder).status()?.success() {
        return Err("Could not hand folder to the front window".into());
    }

    wait_until(
        || {
            windows = find();
            windows.len() == 2
        },
        "second window at same folder",
    )?;
    let second = windows
        .into_iter()
        .find(|w| w != &first)
        .ok_or("Missing second window")?;
    xd(&["windowfocus", &second])?;
    first_row(&second, evidence)?;
    let new = folder.join("A folder");
    fs::create_dir(&new)?;
    for w in [&first, &second] {
        xd(&["windowfocus", w])?;
        wait_until(
            || selected(w, 154) && !selected(w, 128),
            "both windows reflect external creation and preserve selected file",
        )?;
    }
    capture(&second, evidence, "external-create.png")?;
    let size_text = || {
        Command::new("import")
            .args([
                "-window",
                &second,
                "-crop",
                "115x19+1155+305",
                "-depth",
                "8",
                "gray:-",
            ])
            .output()
            .map(|o| o.stdout)
    };
    let before = size_text()?;
    image::RgbImage::from_pixel(190, 165, image::Rgb([51u8, 190, 104])).save(&path)?;
    wait_until(
        || size_text().is_ok_and(|p| p != before),
        "visible selected Info size after external edit",
    )?;
    wait_until(
        || fs::metadata(&path).is_ok_and(|m| m.len() > 0),
        "changed image",
    )?;
    xd(&["key", "space"])?;
    wait_until(
        || preview_color(&second, [51, 190, 104]),
        "externally changed preview",
    )
    .inspect_err(|_| {
        let _ = capture(&second, evidence, "changed-preview-failure.png");
    })?;
    xd(&["key", "Escape"])?;
    let renamed = folder.join("Z folder");
    fs::rename(&new, &renamed)?;
    wait_until(
        || selected(&second, 128) && !selected(&second, 154),
        "external rename reorders selection",
    )?;
    fs::remove_dir(&renamed)?;
    // Create in the second window, then open the resulting folder from
    // the first without a refresh. Neither window receives a navigation hint.
    xd(&["key", "ctrl+shift+n"])?;
    thread::sleep(Duration::from_millis(100));
    xd(&["key", "ctrl+a"])?;
    xd(&["type", "A cross-window folder"])?;
    xd(&["key", "Return"])?;
    wait_until(
        || folder.join("A cross-window folder").is_dir(),
        "window creates folder on disk",
    )?;
    xd(&["windowfocus", &first])?;
    wait_until(|| selected(&first, 154), "other window sees the new folder")?;
    xd(&["key", "Home", "Return"])?;
    wait_until(
        || xd(&["getwindowname", &first]).is_ok_and(|n| n.starts_with("A cross-window folder")),
        "open added folder from the other window",
    )?;
    capture(&first, evidence, "cross-window.png")?;
    println!(
        "{}",
        json!({"evidence":evidence,"externalCreate":true,"externalEdit":true,"externalRename":true,"selectionPreserved":true,"secondWindowCreate":true})
    );
    Ok(())
}
