use super::*;

pub fn scenario(evidence: &Path) -> Result<()> {
    let accessibility = atspi::Session::start()?;
    let list = |name: &str| -> Result<Vec<atspi::Item>> {
        Ok(atspi::flat(&accessibility.bus)?
            .into_iter()
            .filter(|item| {
                item.name == name
                    && item
                        .has_role(&accessibility.bus, atspi::Role::ListItem)
                        .unwrap_or(false)
            })
            .collect())
    };
    let selected_image = |expected: usize| {
        list("Sample.png").is_ok_and(|rows| {
            rows.len() == expected
                && rows
                    .iter()
                    .all(|row| row.is_selected(&accessibility.bus).unwrap_or(false))
        })
    };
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
    let first_image = accessibility.find(atspi::Role::ListItem, "Sample.png")?;
    first_image.activate(&accessibility.bus)?;
    wait_until(|| selected_image(1), "first window selected the image")?;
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
    wait_until(
        || list("Sample.png").is_ok_and(|rows| rows.len() == 2),
        "both windows expose the image row",
    )?;
    for row in list("Sample.png")? {
        row.activate(&accessibility.bus)?;
    }
    wait_until(|| selected_image(2), "both windows selected the image")?;
    let new = folder.join("A folder");
    fs::create_dir(&new)?;
    let rows_reordered = |folder_name: &str, folder_first: bool| -> Result<bool> {
        let rows = |name| -> Result<Vec<i32>> {
            list(name)?
                .iter()
                .map(|row| row.screen_bounds(&accessibility.bus).map(|(_, y, _, _)| y))
                .collect()
        };
        let folder = rows(folder_name)?;
        let image = rows("Sample.png")?;
        Ok(folder.len() == 2
            && image.len() == 2
            && folder.into_iter().zip(image).all(|(folder_y, image_y)| {
                if folder_first {
                    folder_y < image_y
                } else {
                    folder_y > image_y
                }
            }))
    };
    wait_until(
        || selected_image(2) && rows_reordered("A folder", true).unwrap_or(false),
        "both windows reflect external creation and preserve selected file",
    )?;
    capture(&second, evidence, "external-create.png")?;
    let wait_for_size = |bytes| {
        let size = if bytes < 1024 {
            format!("Size, {bytes} B")
        } else {
            format!("Size, {:.1} KB", bytes as f64 / 1024.)
        };
        wait_until(
            || {
                atspi::flat(&accessibility.bus).is_ok_and(|items| {
                    items.into_iter().filter(|item| item.name == size).count() == 2
                })
            },
            &format!("both selected file inspectors show {size}"),
        )
    };
    let initial_bytes = fs::metadata(&path)?.len();
    wait_for_size(initial_bytes)?;
    image::RgbImage::from_pixel(190, 165, image::Rgb([51u8, 190, 104])).save(&path)?;
    let updated_bytes = fs::metadata(&path)?.len();
    assert_ne!(initial_bytes, updated_bytes);
    wait_for_size(updated_bytes)?;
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
        || selected_image(2) && rows_reordered("Z folder", false).unwrap_or(false),
        "external rename reorders selection",
    )?;
    fs::remove_dir(&renamed)?;
    // Create in the second window, then open the resulting folder from
    // the first without a refresh. Neither window receives a navigation hint.
    xd(&["windowraise", &second, "windowfocus", &second])?;
    let files = accessibility.find_when(
        atspi::Role::ListBox,
        "Watch Fixture contents",
        atspi::in_active_window,
    )?;
    let (x, y, width, height) = files.screen_bounds(&accessibility.bus)?;
    xd(&[
        "mousemove",
        &(x + width / 2).to_string(),
        &(y + height - 24).to_string(),
        "click",
        "3",
    ])?;
    accessibility.activate(atspi::Role::MenuItem, "New Folder Here…")?;
    accessibility.find_when(atspi::Role::Entry, "Name", |entry| {
        let state: Vec<u32> = entry.call("GetState", &())?;
        Ok(state.first().is_some_and(|bits| bits & (1 << 12) != 0))
    })?;
    xd(&["key", "ctrl+a"])?;
    xd(&["type", "A cross-window folder"])?;
    xd(&["key", "Return"])?;
    wait_until(
        || folder.join("A cross-window folder").is_dir(),
        "window creates folder on disk",
    )?;
    xd(&["windowfocus", &first])?;
    wait_until(
        || {
            first_image.is_selected(&accessibility.bus).unwrap_or(false)
                && rows_reordered("A cross-window folder", true).unwrap_or(false)
        },
        "other window sees the new folder",
    )?;
    xd(&["key", "Home", "ctrl+Down"])?;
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
