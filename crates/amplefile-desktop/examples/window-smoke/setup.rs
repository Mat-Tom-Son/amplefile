use super::*;
use amplefile_host::{HostClient, Surface};
use std::os::unix::ffi::OsStrExt;
pub fn scenario(evidence: &Path) -> Result<()> {
    let _wm = super::questions::private_manager(evidence)?;
    #[cfg(target_os = "linux")]
    let accessibility = atspi::Session::start()?;
    #[cfg(target_os = "linux")]
    let activate = |role, name| {
        accessibility
            .find_when(role, name, atspi::in_active_window)?
            .activate(&accessibility.bus)
    };
    let exe = env::current_exe()?;
    let desktop = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("amplefile-desktop");
    let home = evidence.join("home");
    let state = evidence.join("profile");
    previously_onboarded(&state)?;
    let bin = evidence.join("bin");
    let folder = evidence.join("Setup Workshop");
    for dir in [&home, &bin, &folder] {
        fs::create_dir(dir)?;
    }
    symlink(&exe, bin.join("claude"))?;
    fs::write(folder.join("Anchor.txt"), b"Ordinary folder")?;
    let prefs = state.join("native-window");
    fs::create_dir_all(&prefs)?;
    let second = Uuid::new_v4().to_string();
    let wins =
        ["primary", &second].map(|id| json!({"id":id,"bounds":[0,0,1280,800],"maximized":false}));
    fs::write(
        prefs.join("windows.json"),
        json!({"windows":wins,"front":"primary"}).to_string(),
    )?;
    let tab = json!({"version":1,"active":0,"show_bar":false,"tabs":[{"location":folder.as_os_str().as_bytes(),"back":[],"forward":[],"recents":false,"view":{"panel":true,"selected":[],"offset":[0.,0.],"chat":null,"query":null,"history":false}}]});
    for file in ["tabs.json".into(), format!("tabs-{second}.json")] {
        fs::write(prefs.join(file), tab.to_string())?;
    }
    let app = Command::new(&desktop)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .env(
            "PATH",
            env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
        )
        .stderr(fs::File::create(evidence.join("window.log"))?)
        .spawn()?;
    let _app = WindowProcess(app, state.clone());
    let mut windows = Vec::new();
    wait_until(
        || {
            windows = xd(&["search", "--onlyvisible", "--name", "^AmpleFile$"])
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
            windows.len() == 2
        },
        "two restored file manager windows",
    )?;
    let first = &windows[0];
    let second = &windows[1];
    xd(&["windowactivate", "--sync", first])?;
    wait_for_first_paint(first)?;
    xd(&["windowfocus", first])?;
    #[cfg(target_os = "linux")]
    let first_files = accessibility.find_when(
        atspi::Role::ListBox,
        "Setup Workshop contents",
        atspi::in_active_window,
    )?;
    #[cfg(target_os = "linux")]
    activate(atspi::Role::Button, "Connect This Folder")?;
    #[cfg(not(target_os = "linux"))]
    click_label(first, evidence, &["Connect", "This", "Folder"], None)?;
    wait_until(
        || {
            amplefile_core::Registry::load(&state)
                .ok()
                .and_then(|r| r.context(&folder).cloned())
                .is_some()
        },
        "new Connected Folder identity",
    )?;
    let registry = amplefile_core::Registry::load(&state)?;
    let ctx = registry.context(&folder).unwrap();
    #[cfg(target_os = "linux")]
    accessibility.find_when(
        atspi::Role::Button,
        "Set Up for Me",
        atspi::in_active_window,
    )?;
    xd(&["windowactivate", "--sync", second])?;
    wait_for_first_paint(second)?;
    xd(&["windowfocus", second])?;
    #[cfg(target_os = "linux")]
    {
        accessibility.find_when(atspi::Role::ListBox, "Setup Workshop contents", |proxy| {
            Ok(proxy.path().as_str() != first_files.path.as_str()
                && atspi::in_active_window(proxy)?)
        })?;
        activate(atspi::Role::MenuItem, "File")?;
        activate(atspi::Role::MenuItem, "Refresh")?;
        activate(atspi::Role::Button, "Set Up for Me")?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        xd(&["key", "ctrl+r"])?;
        click_label(second, evidence, &["Set", "Up", "for", "Me"], None)?;
    }
    let host = HostClient::connect(&state)?;
    wait_until(
        || {
            host.list(None).is_ok_and(|v| {
                v.iter()
                    .filter(|t| {
                        t.connected_folder_id.as_deref() == Some(&ctx.id)
                            && t.request.prompt == "Set up this Connected Folder for me."
                    })
                    .count()
                    == 1
            })
        },
        "one bound setup turn",
    )?;
    wait_until(
        || amplefile_host::folder_setup::offered(&state, &ctx.id).is_ok_and(|v| !v),
        "consumed setup card",
    )?;
    xd(&["windowactivate", "--sync", first])?;
    #[cfg(target_os = "linux")]
    {
        accessibility.find_when(atspi::Role::ListBox, "Setup Workshop contents", |proxy| {
            Ok(proxy.path().as_str() == first_files.path.as_str()
                && atspi::in_active_window(proxy)?)
        })?;
        accessibility.find_when(
            atspi::Role::ToggleButton,
            "Weekly Tidy-Up",
            atspi::in_active_window,
        )?;
        wait_until(
            || {
                atspi::flat(&accessibility.bus).is_ok_and(|tree| {
                    !tree.iter().any(|item| {
                        matches!(item.name.as_str(), "No Thanks" | "Set Up for Me")
                            && item.in_active_window(&accessibility.bus).unwrap_or(true)
                    })
                })
            },
            "the other window loses the answered setup card",
        )?;
        capture(first, evidence, "after-setup.png")?;
    }
    #[cfg(not(target_os = "linux"))]
    wait_until(
        || {
            if capture(first, evidence, "after-setup.png").is_err() {
                return false;
            }
            Command::new("tesseract")
                .arg(evidence.join("after-setup.png"))
                .args(["stdout", "--psm", "11"])
                .output()
                .is_ok_and(|r| {
                    let text = String::from_utf8_lossy(&r.stdout);
                    text.contains("Weekly Tidy")
                        && !text.contains("No Thanks")
                        && !text.contains("Set Up for Me")
                })
        },
        "other window repaints without the answered setup card",
    )?;
    let clipboard = host.register(Uuid::new_v4(), &folder, Surface::MainWindow)?;
    if clipboard.is_null() || amplefile_host::folder_setup::offered(&state, &ctx.id)? {
        return Err("A repeated registration reopened the offer".into());
    }
    #[cfg(target_os = "linux")]
    {
        let sidebar_folder =
            accessibility.find_when(atspi::Role::Button, "Setup Workshop", |proxy| {
                Ok(atspi::in_active_window(proxy)? && atspi::inside(proxy, "Sidebar")?)
            })?;
        let (x, y, width, height) = sidebar_folder.screen_bounds(&accessibility.bus)?;
        xd(&[
            "mousemove",
            &(x + width / 2).to_string(),
            &(y + height / 2).to_string(),
            "click",
            "3",
        ])?;
        activate(atspi::Role::MenuItem, "Organize")?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        click_label_in(
            first,
            evidence,
            &["Setup", "Workshop"],
            None,
            Some((10, 150, 230, 490)),
            "3",
        )?;
        click_label(first, evidence, &["Organize"], None)?;
    }
    wait_until(
        || {
            host.list(None).is_ok_and(|v| {
                v.iter().any(|t| {
                    t.connected_folder_id.as_deref() == Some(&ctx.id)
                        && t.request.prompt == "Organize this folder."
                })
            })
        },
        "Organize starts a fresh scoped Chat",
    )?;
    let records = host.list(None)?;
    let chats = records
        .iter()
        .filter(|t| t.connected_folder_id.as_deref() == Some(&ctx.id))
        .map(|t| &t.request.chat_id)
        .collect::<std::collections::BTreeSet<_>>();
    if chats.len() != 2 {
        return Err("Expected two independently scoped Chats".into());
    }
    println!(
        "{}",
        json!({"evidence":evidence,"newIdentityOfferedOnce":true,"twoWindowsSharedAnswer":true,"reconnectNoOffer":true,"organizeCreatedSeparateWorkerChat":true})
    );
    Ok(())
}
