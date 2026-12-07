//! Measure just the public Settings and window surfaces, from a private display.
use super::*;
fn focus(id: u32) -> Result<()> {
    xd(&["windowactivate", "--sync", &id.to_string()])
}
pub(super) fn window(pid: u32, pattern: &str, exclude: Option<u32>) -> Result<u32> {
    let mut found = None;
    wait(
        || {
            let search = Command::new("xdotool")
                .args([
                    "search",
                    "--onlyvisible",
                    "--all",
                    "--pid",
                    &pid.to_string(),
                    "--name",
                    pattern,
                ])
                .output()?;
            found = String::from_utf8_lossy(&search.stdout)
                .lines()
                .filter_map(|l| l.parse::<u32>().ok())
                .find(|id| Some(*id) != exclude);
            Ok(found.is_some())
        },
        pattern,
    )?;
    Ok(found.unwrap())
}
fn capture(id: u32, out: &Path, label: &str) -> Result<Value> {
    let image = out.join(format!("{label}.png"));
    if !Command::new("import")
        .args(["-window", &id.to_string()])
        .arg(&image)
        .status()?
        .success()
    {
        return Err("Could not capture native client".into());
    }
    Ok(json!({"image":image.file_name().unwrap().to_string_lossy(),"sha256":sha(&image)?}))
}
fn observed(d: &Display, id: u32, colors: [u32; 2], out: &Path, label: &str) -> Result<Value> {
    focus(id)?;
    let sample = || -> Result<[u32; 2]> { Ok([d.pixel(id, 565, 609)?, d.pixel(id, 1100, 490)?]) };
    if let Err(err) = wait(|| Ok(sample()? == colors), label) {
        let _ = capture(id, out, &format!("failed-{label}"));
        return Err(format!(
            "{err}. Expected {:06x?}, observed {:06x?}",
            colors,
            sample()?
        )
        .into());
    }
    let mut record = capture(id, out, label)?;
    record["surfaceAndPanel"] = json!(colors.map(|p| format!("#{p:06x}")));
    Ok(record)
}
fn row_pitch(d: &Display, id: u32, background: u32) -> Result<u16> {
    // Measure the painted gap from stripe start to stripe start. All four rows
    // are synthetic regular files, and this x falls between the columns.
    let mut starts = Vec::new();
    let mut previous = false;
    for y in 119..235 {
        let striped = d.pixel(id, 462, y)? != background;
        if striped && !previous {
            starts.push(y);
        }
        previous = striped;
    }
    if starts.len() < 2 {
        return Err(format!("Missing alternating file stripes {starts:?}").into());
    }
    Ok(((starts[1] - starts[0]) / 2) as u16)
}
fn setting(
    d: &Display,
    id: u32,
    x: i16,
    y: i16,
    state: &Path,
    check: impl Fn(&Value) -> bool,
) -> Result<()> {
    focus(id)?;
    sleep(Duration::from_millis(180));
    d.click(id, x, y)?;
    wait(
        || {
            Ok(fs::read(state.join("native-window/appearance.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .is_some_and(|p| check(&p)))
        },
        "Settings persisted the requested choice",
    )
}
pub fn measure(binary: &Path, out: &Path) -> Result<()> {
    let d = Display::open()?;
    let wm = d
        .manager()?
        .ok_or("Appearance trial requires the managed private display")?;
    let t = TempDir::new()?;
    let folder = fixture(t.path())?;
    for n in 5..=1000 {
        fs::remove_file(folder.join(format!("Item-{n:04}.txt")))?;
    }
    profile(t.path(), &folder)?;
    let state = t.path().join("state");
    let run = launch(binary, false, t.path(), &folder, "appearance")?;
    let first = window(run.child.id(), "Window Trial", None)?;
    wait(|| d.painted(first), "first native file window")?;
    d.prepare(first)?;
    let mut frames = vec![observed(&d, first, [0x202024, 0x19191d], out, "original")?];
    let standard_pitch = row_pitch(&d, first, 0x202024)?;
    xd(&["key", "ctrl+n"])?;
    let second = window(
        run.child.id(),
        "^(AmpleFile|Window Trial|home)( .*)?$",
        Some(first),
    )?;
    wait(|| d.painted(second), "second native file window")?;
    d.prepare(second)?;
    xd(&["key", "ctrl+comma"])?;
    let settings = window(run.child.id(), "Settings", None)?;
    wait(|| d.painted(settings), "native Appearance Settings")?;
    sleep(Duration::from_millis(350));
    d.click(settings, 65, 23)?;
    sleep(Duration::from_millis(350));
    frames.push(capture(settings, out, "settings-original")?);
    setting(&d, settings, 280, 275, &state, |v| v["palette"] == "paper")?;
    frames.push(observed(
        &d,
        first,
        [0x24211d, 0x1c1a17],
        out,
        "paper-dark-first",
    )?);
    frames.push(observed(
        &d,
        second,
        [0x24211d, 0x1c1a17],
        out,
        "paper-dark-second",
    )?);
    setting(&d, settings, 320, 386, &state, |v| v["mode"] == "light")?;
    frames.push(observed(
        &d,
        first,
        [0xfaf7f0, 0xf0ebe0],
        out,
        "paper-light-first",
    )?);
    frames.push(observed(
        &d,
        second,
        [0xfaf7f0, 0xf0ebe0],
        out,
        "paper-light-second",
    )?);
    focus(settings)?;
    frames.push(capture(settings, out, "settings-paper")?);
    setting(&d, settings, 247, 72, &state, |v| v["mode"] == "dark")?;
    setting(&d, settings, 247, 72, &state, |v| {
        v["palette"] == "original"
    })?;
    frames.push(observed(
        &d,
        first,
        [0x202024, 0x19191d],
        out,
        "undo-first",
    )?);
    frames.push(observed(
        &d,
        second,
        [0x202024, 0x19191d],
        out,
        "undo-second",
    )?);
    setting(&d, settings, 352, 275, &state, |v| {
        v["palette"] == "neutral" && v["density"] == "compact"
    })?;
    frames.push(observed(
        &d,
        first,
        [0x202020, 0x171717],
        out,
        "neutral-compact",
    )?);
    let compact_pitch = row_pitch(&d, first, 0x202020)?;
    if standard_pitch != 26 || compact_pitch != 22 {
        return Err(
            format!("Observed file row pitches {standard_pitch} and {compact_pitch}").into(),
        );
    }
    let report = json!({"schemaVersion":1,"desktopSha256":sha(binary)?,"windowManager":wm,"fileClientPixels":[1280,800],"sampleCoordinates":[[565,609],[1100,490]],"standardRowPitch":standard_pitch,"compactRowPitch":compact_pitch,"frames":frames});
    fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&report)?)?;
    focus(first)?;
    xd(&["key", "ctrl+q"])?;
    Ok(())
}
