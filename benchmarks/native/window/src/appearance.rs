//! Measure just the public Settings and window surfaces, from a private display.
use super::*;
const SURFACE_SAMPLE: (i16, i16) = (565, 609);
const PANEL_SAMPLE: (i16, i16) = (1100, 580);
fn focus(id: u32) -> Result<()> {
    xd(&["windowactivate", "--sync", &id.to_string()])
}
pub(super) fn window(pid: u32, pattern: &str, exclude: &[u32]) -> Result<u32> {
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
                .find(|id| !exclude.contains(id));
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
    let sample = || -> Result<[u32; 2]> {
        Ok([
            d.pixel(id, SURFACE_SAMPLE.0, SURFACE_SAMPLE.1)?,
            d.pixel(id, PANEL_SAMPLE.0, PANEL_SAMPLE.1)?,
        ])
    };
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
    let mut stripe_start = None;
    for y in 119..235 {
        let striped = d.pixel(id, 462, y)? != background;
        if striped {
            stripe_start.get_or_insert(y);
        } else if let Some(start) = stripe_start.take()
            && y - start > 1
        {
            starts.push(start);
        }
    }
    if starts.len() < 2 {
        return Err(format!("Missing alternating file stripes {starts:?}").into());
    }
    Ok(((starts[1] - starts[0]) / 2) as u16)
}
fn setting(
    id: u32,
    role: &str,
    name: &str,
    state: &Path,
    check: impl Fn(&Value) -> bool,
) -> Result<()> {
    focus(id)?;
    activate(role, name)?;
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
    fs::write(
        state.join("native-window/appearance.json"),
        br#"{"version":1,"mode":"dark"}"#,
    )?;
    let run = launch(binary, false, t.path(), &folder, "appearance")?;
    let first = window(run.child.id(), "Window Trial", &[])?;
    d.first_frame(first, "first native file window")?;
    d.prepare(first)?;
    let original = [0x1e1e21, 0x19191c];
    let mut frames = vec![observed(&d, first, original, out, "original")?];
    let standard_pitch = row_pitch(&d, first, original[0])?;
    xd(&["key", "ctrl+n"])?;
    let second = window(
        run.child.id(),
        "^(AmpleFile|Window Trial|home)( .*)?$",
        &[first],
    )?;
    d.first_frame(second, "second native file window")?;
    d.prepare(second)?;
    // Keep the two comparison clients visible while the third owns the modal
    // and its undo history.
    xd(&["key", "ctrl+n"])?;
    let settings = window(run.child.id(), "AmpleFile", &[first, second])?;
    d.first_frame(settings, "Settings owner first frame")?;
    xd(&["key", "ctrl+comma"])?;
    activate("page tab", "Appearance")?;
    sleep(Duration::from_millis(350));
    frames.push(capture(settings, out, "settings-original")?);
    setting(settings, "push button", "Preset, Paper", &state, |v| {
        v["palette"] == "paper"
    })?;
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
    focus(settings)?;
    activate("push button", "Color Mode")?;
    setting(settings, "radio menu item", "Light", &state, |v| {
        v["mode"] == "light"
    })?;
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
    setting(settings, "push button", "Undo Appearance", &state, |v| {
        v["mode"] == "dark"
    })?;
    setting(settings, "push button", "Undo Appearance", &state, |v| {
        v["palette"] == "original"
    })?;
    frames.push(observed(&d, first, original, out, "undo-first")?);
    frames.push(observed(&d, second, original, out, "undo-second")?);
    setting(settings, "push button", "Preset, Neutral", &state, |v| {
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
    let report = json!({"schemaVersion":1,"desktopSha256":sha(binary)?,"windowManager":wm,"fileClientPixels":[1280,800],"sampleCoordinates":[SURFACE_SAMPLE,PANEL_SAMPLE],"standardRowPitch":standard_pitch,"compactRowPitch":compact_pitch,"frames":frames});
    fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&report)?)?;
    focus(first)?;
    xd(&["key", "ctrl+q"])?;
    Ok(())
}
