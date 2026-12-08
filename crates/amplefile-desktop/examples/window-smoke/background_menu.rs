//! Context menus are opened with real X11 pointer input. The copied text is real
//! clipboard data and clipboard Paste uses the normal transfer lane.
use super::*;

pub fn scenario(evidence: &Path) -> Result<()> {
    let home = evidence.join("home");
    let docs = home.join("Documents");
    let ordinary = docs.join("Ordinary Folder");
    let profile = evidence.join("profile");
    fs::create_dir_all(&ordinary)?;
    fs::create_dir_all(home.join("config"))?;
    fs::write(
        home.join("config/user-dirs.dirs"),
        "XDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n",
    )?;
    fs::write(docs.join("Source.txt"), b"clipboard bytes\n")?;
    fs::write(home.join("Added.txt"), b"picker bytes\n")?;
    let picked = url::Url::from_file_path(home.join("Added.txt"))
        .map_err(|_| "Could not encode picker fixture")?;
    let _picker = zbus::blocking::connection::Builder::session()?
        .name("org.freedesktop.portal.Desktop")?
        .serve_at(
            "/org/freedesktop/portal/desktop",
            super::open_with::Picker(picked.to_string()),
        )?
        .build()?;
    previously_onboarded(&profile)?;
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing binary directory")?
        .join("amplefile-desktop");
    let _app = WindowProcess(
        Command::new(bin)
            .env_remove("WAYLAND_DISPLAY")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .arg(&docs)
            .spawn()?,
        profile.clone(),
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^Documents"]).unwrap_or_default();
            !id.is_empty()
        },
        "Standard Folder window",
    )?;
    xd(&["windowfocus", &id])?;
    let click = |words: &[&str]| click_label(&id, evidence, words, None);
    let open_background = || xd(&["mousemove", "--window", &id, "370", "430", "click", "3"]);
    let menu_position = |words| label_position(&id, evidence, words, Some((366, 426, 720, 740)));
    open_background()?;
    let labels: &[&[&str]] = &[
        &["Open", "in", "New", "Tab"],
        &["Open", "in", "New", "Window"],
        &["Open", "Terminal", "Here"],
        &["Copy", "Folder", "Path"],
        &["Get", "Info"],
        &["New", "Folder", "Here"],
        &["Add", "Files", "Here"],
        &["Refresh"],
        &["Connect", "This", "Folder"],
    ];
    let mut previous = 0;
    for label in labels {
        let (_, y) = menu_position(label)?;
        assert!(y > previous);
        previous = y;
    }
    capture(&id, evidence, "empty-clipboard.png")?;
    xd(&["key", "Escape"])?;
    click_label_in(
        &id,
        evidence,
        &["Source.txt"],
        None,
        Some((230, 119, 510, 204)),
        "3",
    )?;
    click(&["Get", "Info"])?;
    label_position(&id, evidence, &["Source.txt"], Some((950, 45, 1260, 280)))?;
    xd(&["key", "ctrl+c"])?;
    click_label_in(
        &id,
        evidence,
        &["Ordinary", "Folder"],
        None,
        Some((230, 119, 510, 204)),
        "1",
    )?;
    xd(&["key", "ctrl+Down"])?;
    wait_until(
        || xd(&["getwindowname", &id]).is_ok_and(|s| s == "Ordinary Folder — AmpleFile"),
        "ordinary folder",
    )?;
    label_position(&id, evidence, &["This", "folder", "is", "empty"], None)?;
    click(&["New", "Folder"])?;
    xd(&["type", "Created", "key", "Return"])?;
    wait_until(
        || ordinary.join("Created").is_dir(),
        "new folder from the empty state",
    )?;
    open_background()?;
    let (_, new_y) = menu_position(&["New", "Folder", "Here"])?;
    let (_, paste_y) = menu_position(&["Paste", "Here"])?;
    let (_, add_y) = menu_position(&["Add", "Files", "Here"])?;
    assert!(new_y < paste_y && paste_y < add_y);
    capture(&id, evidence, "file-clipboard.png")?;
    click(&["Paste", "Here"])?;
    wait_until(
        || fs::read(ordinary.join("Source.txt")).is_ok_and(|b| b == b"clipboard bytes\n"),
        "Paste Here copied the file",
    )?;
    open_background()?;
    click(&["Add", "Files", "Here"])?;
    wait_until(
        || fs::read(ordinary.join("Added.txt")).is_ok_and(|b| b == b"picker bytes\n"),
        "Add Files Here copied the picked file",
    )?;
    open_background()?;
    click(&["Connect", "This", "Folder"])?;
    wait_until(
        || {
            amplefile_core::Registry::load(&profile)
                .is_ok_and(|r| r.folders().iter().any(|f| f.root == ordinary))
        },
        "Connect This Folder",
    )?;
    open_background()?;
    menu_position(&["New", "Folder", "Here"])?;
    capture(&id, evidence, "connected.png")?;
    xd(&["key", "Escape"])?;
    click_label_in(
        &id,
        evidence,
        &["Created"],
        None,
        Some((230, 119, 510, 210)),
        "1",
    )?;
    xd(&["key", "ctrl+Down"])?;
    wait_until(
        || xd(&["getwindowname", &id]).is_ok_and(|s| s == "Created — AmpleFile"),
        "subfolder inside a Connected Folder",
    )?;
    open_background()?;
    click(&["Connect", "This", "Folder"])?;
    let nested = ordinary.join("Created");
    wait_until(
        || {
            amplefile_core::Registry::load(&profile)
                .is_ok_and(|r| r.folders().iter().any(|f| f.root == nested))
        },
        "nested Connected Folder registration",
    )?;
    fs::write(
        evidence.join("background-menu.json"),
        serde_json::to_vec_pretty(&json!({
            "standardFolderMenu": true,
            "ordinaryFolderMenu": true,
            "connectedFolderMenu": true,
            "nestedFolderConnectedFromItsBackground": true,
            "entryGetInfo": true,
            "emptyStateCreatesFolder": true,
            "pasteHereCopiedTheFile": true,
            "addFilesHereCopiedTheFile": true
        }))?,
    )?;
    Ok(())
}
