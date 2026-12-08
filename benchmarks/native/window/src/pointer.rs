//! Measure the row's painted background and the cursor delivered to X11.
use super::*;

fn trial(d: &Display, binary: &Path, mode: &str) -> Result<Value> {
    let scratch = TempDir::new()?;
    let folder = fixture(scratch.path())?;
    profile(scratch.path(), &folder)?;
    fs::write(
        scratch.path().join("state/native-window/appearance.json"),
        json!({"version":1,"mode":mode}).to_string(),
    )?;
    let run = launch(binary, false, scratch.path(), &folder, "pointer")?;
    let mut window = None;
    wait(
        || {
            window = d.window(Some(run.child.id()))?;
            Ok(window.is_some())
        },
        "file window",
    )?;
    let window = window.unwrap();
    d.prepare(window)?;
    wait(|| d.painted(window), "painted window")?;
    d.point_at(window, 1200, 470)?;
    sleep(Duration::from_millis(140));
    let neutral = d.cursor_image()?;
    // Sample blank pixels inside the second file row, away from its glyphs.
    let sample = || d.pixel(window, 470, 154);
    let rest = sample()?;
    d.point_at(window, 370, 154)?;
    wait(|| Ok(sample()? != rest), "file row hover")?;
    let hover = sample()?;
    if d.cursor_image()? != neutral {
        return Err("File row changed the native arrow".into());
    }
    d.press(true)?;
    wait(
        || Ok(sample()? != hover && sample()? != rest),
        "file row pressed feedback",
    )?;
    let pressed = sample()?;
    d.point_at(window, 1200, 470)?;
    d.press(false)?;
    wait(
        || Ok(sample()? == rest),
        "row restored after cancelled click",
    )?;
    d.point_at(window, 959, 490)?;
    wait(|| Ok(d.cursor_image()? != neutral), "resize cursor")?;
    let resize = d.cursor_image()?;
    d.point_at(window, 1050, 731)?;
    wait(
        || {
            let shape = d.cursor_image()?;
            Ok(shape != neutral && shape != resize)
        },
        "composer text cursor",
    )?;
    let channel = rest & 0xff;
    if (mode == "light") != (channel > 150) {
        return Err(format!("Unexpected {mode} file-row surface {rest:06x}").into());
    }
    Ok(json!({
        "appearance":mode, "rowRgb":{"rest":rest,"hover":hover,"press":pressed},
        "arrowOnFileRow":true,"cancelRestoredRow":true,"distinctTextAndResizeCursors":true
    }))
}

pub fn verify(binary: &Path) -> Result<()> {
    let display = Display::open()?;
    let dark = trial(&display, binary, "dark")?;
    let light = trial(&display, binary, "light")?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"binarySha256":sha(binary)?,"runs":[dark,light]}))?
    );
    Ok(())
}
