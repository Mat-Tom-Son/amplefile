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
    d.first_frame(window, "painted window")?;
    d.point_at(window, 1200, 470)?;
    sleep(Duration::from_millis(140));
    let neutral = d.cursor_image()?;
    let (x, y, width, height) = d.control_bounds(window, "table row", "Item-0002.txt")?;
    let sample_x = x + width / 3;
    let sample = || d.pixel(window, sample_x, y + height / 2);
    // Use the resting color after the initial folder motion has settled.
    let mut rest = sample()?;
    let mut rest_since = Instant::now();
    wait(
        || {
            let pixel = sample()?;
            if pixel != rest {
                rest = pixel;
                rest_since = Instant::now();
            }
            Ok(rest_since.elapsed() >= Duration::from_millis(180))
        },
        "settled file row color",
    )?;
    d.point_at(window, sample_x, y + height - 2)?;
    sleep(Duration::from_millis(180));
    let hover = sample()?;
    if hover != rest || d.cursor_image()? != neutral {
        return Err(format!("File row changed on hover in {mode}").into());
    }
    d.press(true)?;
    sleep(Duration::from_millis(180));
    let pressed = sample()?;
    // Release just beyond the row while staying below the four-pixel
    // threshold for an intentional selection rectangle.
    d.point_at(window, sample_x, y + height + 1)?;
    d.press(false)?;
    d.point_at(window, 1200, 470)?;
    sleep(Duration::from_millis(180));
    let released = sample()?;
    if pressed != rest || released != rest {
        return Err(format!(
            "File row changed on press or cancellation in {mode}: rest={rest:06x}, pressed={pressed:06x}, released={released:06x}"
        )
        .into());
    }
    d.point_at(window, sample_x, y + height / 2)?;
    d.press(true)?;
    d.press(false)?;
    wait(|| Ok(sample()? != rest), "selected row fill")?;
    let selected = sample()?;
    d.point_at(window, 959, 490)?;
    wait(|| Ok(d.cursor_image()? != neutral), "resize cursor")?;
    let resize = d.cursor_image()?;
    let (x, y) = d.control_center(window, "entry", "Work on this file")?;
    d.point_at(window, x, y)?;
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
        "appearance":mode, "rowRgb":{"rest":rest,"hover":hover,"press":pressed,"selected":selected},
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
