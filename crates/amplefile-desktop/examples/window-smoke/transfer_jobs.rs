//! Exercise real clipboard transfers and record the visible operations strip.
use super::*;

const ROWS: Option<(u32, u32, u32, u32)> = Some((229, 96, 910, 590));
const FOOT: Option<(u32, u32, u32, u32)> = Some((230, 660, 960, 770));

pub(super) fn scenario(evidence: &Path) -> Result<()> {
    let home = evidence.join("home");
    let source = home.join("Transfer Source");
    let destination = home.join("Transfer Destination");
    let parcel = source.join("Transfer Parcel");
    fs::create_dir_all(&parcel)?;
    fs::create_dir_all(&destination)?;
    fs::write(source.join("QuickCopy.txt"), b"quick transfer")?;
    for i in 0..12_000 {
        fs::write(
            parcel.join(format!("Chunk-{i:05}.txt")),
            b"transfer fixture",
        )?;
    }
    let profile = evidence.join("profile");
    previously_onboarded(&profile)?;
    let accessibility = atspi::Session::start()?;
    let exe = env::current_exe()?.with_file_name("../amplefile-desktop");
    let app = WindowProcess(
        Command::new(exe)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", evidence.join("config"))
            .env("XDG_DATA_HOME", evidence.join("data"))
            .env("XDG_CACHE_HOME", evidence.join("cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env_remove("WAYLAND_DISPLAY")
            .arg(&source)
            .spawn()?,
        profile,
    );
    let id = app.file_window("^AmpleFile$")?;
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    window_place(&id, evidence, "Transfer Source")?;
    let clipboard = clipboard::Clipboard::open()?;
    let quick_copy_uri = url::Url::from_file_path(source.join("QuickCopy.txt"))
        .map_err(|()| "Quick Copy fixture needs an absolute path")?;
    let cut_payload = format!("cut\n{quick_copy_uri}");
    let cut_and_clear_selection = || -> Result<()> {
        xd(&["key", "ctrl+x"])?;
        wait_until(
            || {
                clipboard
                    .read(b"x-special/gnome-copied-files")
                    .is_ok_and(|data| data == cut_payload)
            },
            "Cut publishes QuickCopy.txt to the clipboard",
        )?;
        xd(&["key", "Escape"])?;
        Ok(())
    };
    let click = |label: &[&str], region| click_label_in(&id, evidence, label, None, region, "1");
    let visit = |label: &[&str]| -> Result<()> {
        xd(&["key", "ctrl+Up", "mousemove", "--window", &id, "160", "680"])?;
        click(label, ROWS)?;
        xd(&["key", "ctrl+Down"])?;
        Ok(())
    };

    click(&["QuickCopy.txt"], ROWS)?;
    xd(&["key", "ctrl+c"])?;
    visit(&["Transfer", "Destination"])?;
    xd(&["key", "ctrl+v"])?;
    for _ in 0..4 {
        capture(&id, evidence, "quick-copy.png")?;
        let footer = image_words(&evidence.join("quick-copy.png"), FOOT)?;
        assert!(!footer.iter().any(|(word, ..)| word == "Copying"));
    }
    assert_eq!(
        fs::read(destination.join("QuickCopy.txt"))?,
        b"quick transfer"
    );
    assert!(source.join("QuickCopy.txt").is_file());

    visit(&["Transfer", "Source"])?;
    let (name_x, name_y) = label_position(&id, evidence, &["QuickCopy.txt"], ROWS)?;
    let name_crop = format!("104x16+{}+{}", name_x - 51, name_y - 8);
    let ink = |name: &str, crop: &str| -> Result<f64> {
        let mut command = Command::new("magick");
        command.arg(evidence.join(name)).args([
            "-crop",
            crop,
            "-colorspace",
            "Gray",
            "-format",
            "%[fx:maxima]",
            "info:",
        ]);
        Ok(String::from_utf8(run(command)?.stdout)?.parse()?)
    };
    let painted_ink = |window: &str, name: &str, crop: &str| -> Result<f64> {
        capture(window, evidence, name)?;
        ink(name, crop)
    };
    xd(&["mousemove", "--window", &id, "160", "680", "sleep", "0.1"])?;
    capture(&id, evidence, "uncut-file.png")?;
    xd(&["key", "ctrl+n"])?;
    let pid = app.0.id().to_string();
    let mut second = String::new();
    wait_until(
        || {
            second = xd(&[
                "search",
                "--onlyvisible",
                "--all",
                "--pid",
                &pid,
                "--name",
                "^AmpleFile$",
            ])
            .unwrap_or_default()
            .lines()
            .find(|window| *window != id)
            .unwrap_or_default()
            .to_owned();
            !second.is_empty()
        },
        "second window showing the source folder",
    )?;
    xd(&["windowfocus", &second])?;
    wait_for_first_paint(&second)?;
    window_place(&second, evidence, "Transfer Source")?;
    let (second_x, second_y) = label_position(&second, evidence, &["QuickCopy.txt"], ROWS)?;
    let second_crop = format!("104x16+{}+{}", second_x - 51, second_y - 8);
    capture(&second, evidence, "second-uncut.png")?;
    xd(&["windowfocus", &id])?;
    click(&["QuickCopy.txt"], ROWS)?;
    cut_and_clear_selection()?;
    xd(&["mousemove", "--window", &id, "160", "680"])?;
    let uncut = ink("uncut-file.png", &name_crop)?;
    wait_until(
        || painted_ink(&id, "cut-first-escape.png", &name_crop).is_ok_and(|cut| cut < 0.85 * uncut),
        "Cut row is dimmed after Escape clears its selection",
    )?;
    let cut = ink("cut-first-escape.png", &name_crop)?;
    xd(&["windowfocus", &second])?;
    let second_uncut = ink("second-uncut.png", &second_crop)?;
    wait_until(
        || {
            painted_ink(&second, "second-cut.png", &second_crop)
                .is_ok_and(|cut| cut < 0.85 * second_uncut)
        },
        "the same row is dimmed in the second window",
    )?;
    xd(&["key", "ctrl+shift+w", "windowfocus", &id])?;
    xd(&["key", "Escape"])?;
    wait_until(
        || {
            painted_ink(&id, "cut-second-escape.png", &name_crop)
                .is_ok_and(|restored| restored > cut)
        },
        "second Escape restores the uncut row",
    )?;
    xd(&[
        "mousemove",
        "--window",
        &id,
        &name_x.to_string(),
        &name_y.to_string(),
        "click",
        "1",
    ])?;
    cut_and_clear_selection()?;
    visit(&["Transfer", "Destination"])?;
    fs::rename(
        destination.join("QuickCopy.txt"),
        destination.join("Original Copy.txt"),
    )?;
    xd(&["key", "ctrl+v"])?;
    wait_until(
        || destination.join("QuickCopy.txt").is_file() && !source.join("QuickCopy.txt").exists(),
        "first Escape cleared selection and the clipboard still moved the file",
    )?;

    visit(&["Transfer", "Source"])?;
    click(&["Transfer", "Parcel"], ROWS)?;
    xd(&["key", "ctrl+c"])?;
    visit(&["Transfer", "Destination"])?;
    xd(&["key", "ctrl+v"])?;
    let (_, progress_top, _, progress_height) =
        accessibility.bounds_when(atspi::Role::ProgressBar, "Copying", atspi::in_active_window)?;
    let (stop_left, stop_top, stop_width, stop_height) =
        accessibility.bounds_when(atspi::Role::Button, "Stop: Copying", |button| {
            const ENABLED: u32 = 1 << 8;
            let state: Vec<u32> = button.call("GetState", &())?;
            Ok(state.first().is_some_and(|part| part & ENABLED != 0)
                && atspi::in_active_window(button)?)
        })?;
    let stop_x = stop_left + stop_width / 2;
    let stop_y = stop_top + stop_height / 2;
    assert!((progress_top + progress_height / 2).abs_diff(stop_y) <= 8);
    capture(&id, evidence, "long-copy.png")?;
    xd(&[
        "mousemove",
        &stop_x.to_string(),
        &stop_y.to_string(),
        "click",
        "1",
    ])?;
    let cancellation = [
        format!("{} · File operation stopped.", parcel.display()),
        "File operation · File operation stopped.".to_owned(),
    ];
    let bus = &accessibility.bus;
    wait_until(
        || {
            atspi::flat(bus).is_ok_and(|items| {
                items.iter().any(|item| {
                    cancellation.contains(&item.name)
                        && item
                            .has_role(bus, atspi::Role::Notification)
                            .unwrap_or(false)
                        && item.in_active_window(bus).unwrap_or(false)
                        && item
                            .screen_bounds(bus)
                            .is_ok_and(|(_, _, w, h)| w > 0 && h > 0)
                })
            })
        },
        "the active window's visible File operation stopped notification",
    )?;
    capture(&id, evidence, "stopped-copy.png")?;
    let footer = image_words(&evidence.join("long-copy.png"), FOOT)?;
    assert!(
        footer
            .iter()
            .any(|(word, ..)| word.contains("Chunk") || word.contains("Parcel")),
        "{footer:?}"
    );
    assert!(!destination.join("Transfer Parcel").exists());
    assert_eq!(fs::read_dir(&parcel)?.count(), 12_000);

    let visible = destination.join("OpacityCheck.txt");
    fs::write(&visible, b"visibility fixture")?;
    let opacity_label = |name: &str| -> Result<(u32, u32)> {
        accessibility.find(atspi::Role::TableRow, name)?;
        let frame = evidence.join("locate-control.png");
        let mut point = None;
        wait_until(
            || {
                point = capture(&id, evidence, "locate-control.png")
                    .and_then(|()| image_words(&frame, ROWS))
                    .ok()
                    .and_then(|words| {
                        words.into_iter().find_map(|(word, x, y)| {
                            // OCR can join the adjacent document icon or a leading dot to the name.
                            (word.trim_start_matches(['-', '.']) == "OpacityCheck.txt")
                                .then_some((x, y))
                        })
                    });
                point.is_some()
            },
            "the rendered opacity fixture label",
        )?;
        point.ok_or_else(|| "Opacity fixture label had no position".into())
    };
    let (x, y) = opacity_label("OpacityCheck.txt")?;
    capture(&id, evidence, "ordinary-opacity.png")?;
    let visible_crop = format!("110x16+{}+{}", x - 54, y - 8);
    fs::rename(visible, destination.join(".OpacityCheck.txt"))?;
    xd(&[
        "mousemove",
        "--window",
        &id,
        "410",
        "420",
        "click",
        "1",
        "key",
        "ctrl+h",
    ])?;
    let (x, y) = opacity_label(".OpacityCheck.txt")?;
    capture(&id, evidence, "hidden-opacity.png")?;
    let hidden_crop = format!("110x16+{}+{}", x - 54, y - 8);
    assert!(
        ink("hidden-opacity.png", &hidden_crop)?
            < 0.9 * ink("ordinary-opacity.png", &visible_crop)?
    );

    let mut swatch = Command::new("magick");
    swatch.args(["-size", "48x48", "xc:#ff0000"]);
    swatch.arg(destination.join("Swatch.png"));
    run(swatch)?;
    accessibility.activate(atspi::Role::ToggleButton, "Icons")?;
    let (x, y) = label_position(&id, evidence, &["Swatch.png"], ROWS)?;
    let thumbnail = format!("12x12+{}+{}", x - 6, y - 40);
    let brightness = |name: &str| -> Result<f64> {
        capture(&id, evidence, name)?;
        let mut command = Command::new("magick");
        command.arg(evidence.join(name)).args([
            "-crop", &thumbnail, "+repage", "-resize", "1x1!", "-format", "%[fx:r]", "info:",
        ]);
        Ok(String::from_utf8(run(command)?.stdout)?.parse()?)
    };
    wait_until(
        || brightness("icons-normal.png").is_ok_and(|red| red > 0.95),
        "the full-brightness thumbnail in Icons view",
    )?;
    click(&["Swatch.png"], ROWS)?;
    xd(&[
        "key",
        "ctrl+x",
        "Escape",
        "mousemove",
        "--window",
        &id,
        "160",
        "680",
    ])?;
    wait_until(
        || brightness("icons-cut.png").is_ok_and(|red| (0.25..0.85).contains(&red)),
        "the thumbnail dimmed after Cut in Icons view",
    )?;

    xd(&["key", "ctrl+q"])?;
    println!(
        "Quick copy stayed quiet, Cut survived the first Escape, and the visible Stop cancelled a staged copy."
    );
    Ok(())
}
