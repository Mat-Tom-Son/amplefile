// Real keyboard routing and disk results. No product test hooks are involved.
use super::*;
fn edit_name(s: &str) -> Result<()> {
    sleep(Duration::from_millis(185));
    xd(&["key", "ctrl+a"])?;
    xd(&["type", s])?;
    xd(&["key", "Return"])
}
fn click(id: u32, x: i16, y: i16) -> Result<()> {
    xd(&[
        "mousemove",
        "--sync",
        "--window",
        &id.to_string(),
        &x.to_string(),
        &y.to_string(),
        "click",
        "1",
    ])
}
fn key(k: &str) -> Result<()> {
    sleep(Duration::from_millis(220));
    xd(&["key", k])
}
pub fn measure(exe: &Path, out: &Path, burst: bool) -> Result<()> {
    let d = Display::open()?;
    let wm = d.manager()?.ok_or("Use a private window manager.")?;
    let t = TempDir::new()?;
    let folder = fixture(t.path())?;
    profile(t.path(), &folder)?;
    let run = launch(exe, false, t.path(), &folder, "file-undo")?;
    let id = super::appearance::window(run.child.id(), "Window Trial", None)?;
    wait(|| d.painted(id), "first frame")?;
    d.prepare(id)?;
    xd(&["windowmove", "--sync", &id.to_string(), "8", "8"])?;
    xd(&["windowactivate", "--sync", &id.to_string()])?;
    sleep(Duration::from_millis(300));
    Command::new("import")
        .args(["-window", &id.to_string()])
        .arg(out.join("before.png"))
        .status()?;
    click(id, 350, 128)?;
    click(id, 143, 17)?;
    sleep(Duration::from_millis(280));
    if !Command::new("import")
        .args(["-window", &id.to_string()])
        .arg(out.join("file-menu.png"))
        .status()?
        .success()
    {
        return Err("Could not capture the File menu.".into());
    }
    click(id, 218, 275)?;
    edit_name("First Folder")?;
    let created = folder.join("First Folder");
    let renamed = folder.join("Renamed Folder");
    wait(|| Ok(created.is_dir()), "create folder")?;
    sleep(Duration::from_millis(300));
    click(id, 345, 129)?;
    key("F2")?;
    edit_name("Renamed Folder")?;
    wait(
        || Ok(renamed.is_dir() && !created.exists()),
        "rename folder",
    )?;
    if burst {
        sleep(Duration::from_millis(250));
        xd(&["key", "--delay", "1", "ctrl+z", "ctrl+z"])?;
        wait(
            || Ok(!created.exists() && !renamed.exists()),
            "queued Undo Rename then Undo Create",
        )?;
        xd(&["key", "--delay", "1", "ctrl+shift+z", "ctrl+shift+z"])?;
        if let Err(e) = wait(
            || Ok(renamed.is_dir() && !created.exists()),
            "queued Redo Create then Redo Rename",
        ) {
            Command::new("import")
                .args(["-window", &id.to_string()])
                .arg(out.join("failure.png"))
                .status()?;
            return Err(format!(
                "{e}; original exists {}, renamed exists {}",
                created.exists(),
                renamed.exists()
            )
            .into());
        }
    }
    key("ctrl+z")?;
    wait(|| Ok(created.is_dir() && !renamed.exists()), "Undo Rename")?;
    key("ctrl+shift+z")?;
    wait(|| Ok(renamed.is_dir() && !created.exists()), "Redo Rename")?;
    key("ctrl+z")?;
    wait(
        || Ok(created.is_dir() && !renamed.exists()),
        "Undo Rename again",
    )?;
    key("ctrl+t")?;
    sleep(Duration::from_millis(250));
    click(id, 350, 161)?;
    key("ctrl+z")?;
    wait(
        || Ok(!created.exists() && !renamed.exists()),
        "Undo Create from sibling tab",
    )?;
    key("ctrl+shift+z")?;
    wait(|| Ok(created.is_dir()), "Redo Create from sibling tab")?;
    fs::write(created.join("kept-note.txt"), b"personal edit")?;
    key("ctrl+z")?;
    sleep(Duration::from_millis(320));
    if fs::read(created.join("kept-note.txt"))? != b"personal edit" {
        return Err("Newer file contents changed".into());
    }
    let file = out.join("file-window.png");
    if !Command::new("import")
        .args(["-window", &id.to_string()])
        .arg(&file)
        .status()?
        .success()
    {
        return Err("Could not capture the file window.".into());
    }
    let mut receipt = json!({"scenario":"Window file Undo and Redo on Linux","desktopSha256":sha(exe)?,"engineSha256":sha(&exe.with_file_name("amplefile-engine"))?,"windowManager":wm,"screenshotSha256":sha(&file)?,"checks":["keyboard Create, Rename, Undo Rename, Redo Rename","switch tab and undo earlier Create, then redo","reject Undo after later user content appeared"]});
    if burst {
        receipt["checks"]
            .as_array_mut()
            .unwrap()
            .push("two pairs of one-millisecond Undo and Redo keypresses".into());
    }
    fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&receipt)?)?;
    key("ctrl+q")?;
    Ok(())
}
