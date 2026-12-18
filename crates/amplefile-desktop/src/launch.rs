//! Process entry points, application startup and shutdown.
use super::*;

fn launch_paths(args: impl IntoIterator<Item = std::ffi::OsString>, cwd: &Path) -> Vec<PathBuf> {
    let mut positional_only = false;
    args.into_iter()
        .filter_map(|arg| {
            if !positional_only && arg == "--" {
                positional_only = true;
                return None;
            }
            if !positional_only && arg.as_encoded_bytes().starts_with(b"-") {
                return None;
            }
            if arg.is_empty() {
                return None;
            }
            if let Some(uri) = arg.to_str().filter(|arg| {
                arg.get(..5)
                    .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
            }) {
                let uri = url::Url::parse(uri).ok()?;
                if uri.query().is_some() || uri.fragment().is_some() {
                    return None;
                }
                return uri.to_file_path().ok();
            }
            Some(cwd.join(arg))
        })
        .take(64)
        .collect()
}
enum QuitRequest {
    Quit(Option<Box<dyn FnOnce() + Send>>),
    #[cfg(target_os = "linux")]
    Restart,
}

pub(super) fn run() {
    let state = state_root().unwrap_or_else(|error| {
        eprintln!("AmpleFile could not locate its profile: {error}");
        std::process::exit(1)
    });
    #[cfg(target_os = "linux")]
    if amplefile_platform::appimage::invoked_as_cli()
        && amplefile_platform::appimage::image_for_current_binary().is_some()
    {
        use std::os::unix::process::CommandExt;
        let err = match env::current_exe() {
            Ok(path) => std::process::Command::new(path.with_file_name("amplefile"))
                .args(env::args_os().skip(1))
                .exec(),
            Err(error) => error,
        };
        eprintln!("AmpleFile CLI: {err}");
        std::process::exit(1);
    }

    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--file-picker-portal")) {
        return linux_picker::run();
    }

    let args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(target_os = "linux")]
    if let Some(request) = released_cli::request(&args) {
        if let Err(error) = request.and_then(|id| released_cli::refuse(&state, id)) {
            eprintln!("AmpleFile CLI: {error}");
            std::process::exit(1);
        }
        return;
    }

    let mut argv = args.into_iter();
    let first = argv.next();
    if first.as_deref() == Some(std::ffi::OsStr::new(preview::RENDER_ARGUMENT)) {
        return preview::run_render_worker();
    }
    let intent = match first.as_deref().and_then(|s| s.to_str()) {
        Some("--agent") => {
            let coords = argv
                .map(|s| s.to_str().and_then(|s| s.parse::<i32>().ok()))
                .collect::<Vec<_>>();
            instance::Intent::Agent(match coords.as_slice() {
                [Some(x), Some(y)] => Some((*x, *y)),
                _ => None,
            })
        }
        Some("--new-window") => instance::Intent::NewWindow,
        Some("--quit") => instance::Intent::Quit,
        _ => instance::Intent::folders(&launch_paths(
            first.into_iter().chain(argv),
            &env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
        )),
    };
    let Some((server, requests)) = instance::enter(&state, &intent).unwrap_or_else(|e| {
        eprintln!("Could not reach the AmpleFile window: {e}");
        std::process::exit(1)
    }) else {
        return;
    };
    if matches!(intent, instance::Intent::Quit) {
        let _ = amplefile_host::HostClient::shutdown_desktop(&state);
        return;
    }
    let (quit, quitting) = async_channel::unbounded::<QuitRequest>();
    #[cfg(target_os = "linux")]
    let logout_watch = {
        let termination = quit.clone();
        if let Err(error) = amplefile_host::watch_termination(move || {
            let _ = termination.try_send(QuitRequest::Quit(None));
        }) {
            eprintln!("Could not observe AmpleFile termination: {error}");
        }
        let shutdown = quit.clone();
        let _ = amplefile_platform::linux_power::watch_shutdown(move || {
            let _ = shutdown.try_send(QuitRequest::Quit(None));
        });
        let logout = quit.clone();
        amplefile_platform::linux_power::watch_logout(move |finished| {
            if let Err(async_channel::TrySendError::Closed(QuitRequest::Quit(Some(acknowledge)))) =
                logout.try_send(QuitRequest::Quit(Some(finished)))
            {
                acknowledge();
            }
        })
        .ok()
    };
    amplefile_host::own_desktop_session(&state).unwrap_or_else(|error| {
        eprintln!("Could not own the AmpleFile desktop session: {error}");
        std::process::exit(1)
    });
    #[cfg(target_os = "linux")]
    let engine_needs_restart = amplefile_core::identity::RELEASED_LINUX
        && amplefile_host::HostClient::launch(&state)
            .unwrap_or_else(|error| {
                eprintln!("AmpleFile could not open this profile: {error}");
                std::process::exit(1)
            })
            .engine_needs_restart();
    #[cfg(target_os = "linux")]
    let _ = amplefile_host::HostClient::desktop_backgrounded(&state, false);
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into());
    let application = Application::new().with_assets(assets::Assets);
    #[cfg(target_os = "macos")]
    {
        let events = server.launch_events.clone();
        application.on_open_urls(move |urls| {
            let paths: Vec<_> = urls
                .iter()
                .filter_map(|s| url::Url::parse(s).ok()?.to_file_path().ok())
                .collect();
            if !paths.is_empty() {
                let _ = events.try_send(instance::Intent::folders(&paths));
            }
        });
        let events = server.launch_events.clone();
        application.on_reopen(move |_| {
            let _ = events.try_send(instance::Intent::folders(&[]));
        });
    }
    #[cfg(target_os = "linux")]
    let restart = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(target_os = "linux")]
    let relaunch = restart.clone();
    application.run(move |cx| {
        #[cfg(target_os = "linux")]
        {
            let restart = quit.clone();
            installed_updates::InstalledUpdate::watch(cx, state.clone(), engine_needs_restart, move || {
                let _ = restart.try_send(QuitRequest::Restart);
            });
        }

        gpui_component::init(cx);
        crate::menus::bind_keys(cx);
        dialog::bind_keys(cx);
        transfers::bind(cx);
        path_sheet::bind_keys(cx);
        tabs::bind(cx);
        transcript::bind(cx);
        chat_delivery::bind(cx);
        preview::bind(cx);
        file_actions::bind(cx);
        agent::bind(cx);
        appearance::load(&state, cx);
        crate::folder_suggestions::initialize(&state, cx);
        let cmd = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.bind_keys([
            KeyBinding::new(&format!("{cmd}-n"), NewWindow, None),
            KeyBinding::new(&format!("{cmd}-shift-a"), agent::OpenAgent, None),
            KeyBinding::new(&format!("{cmd}-j"), agent::ToggleAgent, None),
            KeyBinding::new(&format!("{cmd}-o"), ConnectExistingFolder, None),
            KeyBinding::new(&format!("{cmd}-r"), Refresh, None),
            KeyBinding::new(&format!("{cmd}-f"), search::FindFiles, None),
            KeyBinding::new("escape", search::CloseSearch, Some("SearchFiles")),
            KeyBinding::new("down", search::NextMatch, Some("SearchFiles > Input")),
            KeyBinding::new("up", search::PreviousMatch, Some("SearchFiles > Input")),
            KeyBinding::new("enter", search::OpenMatch, Some("SearchFiles > Input")),
            KeyBinding::new("down", search::NextMatch, Some("SearchFiles")),
            KeyBinding::new("up", search::PreviousMatch, Some("SearchFiles")),
            KeyBinding::new("enter", search::OpenMatch, Some("SearchFiles")),
            KeyBinding::new(&format!("{cmd}-q"), Quit, None),
            KeyBinding::new("down", NextRow, Some("Files")),
            KeyBinding::new("up", PreviousRow, Some("Files")),
            KeyBinding::new("shift-down", ExtendDown, Some("Files")),
            KeyBinding::new("shift-up", ExtendUp, Some("Files")),
            KeyBinding::new("home", FirstRow, Some("Files")),
            KeyBinding::new("end", LastRow, Some("Files")),
            KeyBinding::new(&format!("{cmd}-down"), OpenSelection, Some("Files")),
            KeyBinding::new("enter", file_actions::RenameFile, Some("Files")),
            KeyBinding::new(&format!("{cmd}-up"), Up, Some("Files")),
            KeyBinding::new(&format!("{cmd}-["), Back, None),
            KeyBinding::new(&format!("{cmd}-]"), Forward, None),
            KeyBinding::new(&format!("{cmd}-shift-g"), GoToFolder, None),
            KeyBinding::new(&format!("{cmd}-alt-n"), NewConnectedFolder, None),
            KeyBinding::new(&format!("{cmd}-shift-n"), NewWorkerChat, None),
            KeyBinding::new(&format!("{cmd}-."), StopWorker, None),
            KeyBinding::new(&format!("{cmd}-i"), GetInfo, None),
            KeyBinding::new(&format!("{cmd}-/"), settings::ShowShortcuts, None),
            KeyBinding::new("escape", ClearSelection, Some("Files")),
            KeyBinding::new(&format!("{cmd}-a"), SelectAll, Some("Files")),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-shift-."
                } else {
                    "ctrl-h"
                },
                ShowHidden,
                Some("Files"),
            ),
            #[cfg(not(target_os = "linux"))]
            KeyBinding::new(&format!("{cmd}-l"), FocusChat, None),
            KeyBinding::new(&format!("{cmd}-,"), settings::OpenSettings, None),
        ]);
        #[cfg(target_os = "linux")]
        application_menu::bind(&state, cx);
        #[cfg(not(target_os = "linux"))]
        cx.set_menus(vec![
            Menu {
                name: "AmpleFile".into(),
                items: vec![
                    MenuItem::action("Settings…", settings::OpenSettings),
                    #[cfg(not(target_os = "linux"))]
                    MenuItem::action("Quit AmpleFile", Quit),
                ],
            },
            Menu {
                name: "File".into(),
                items: vec![
                    MenuItem::action("New Window", NewWindow),
                    MenuItem::action("New Tab", tabs::NewTab),
                    MenuItem::action("Close Tab", tabs::CloseTab),
                    MenuItem::action("Open Folder…", OpenFolder),
                    MenuItem::action("Connect Folder…", ConnectExistingFolder),
                    MenuItem::action("New Connected Folder…", NewConnectedFolder),
                    MenuItem::action("Go to Folder…", GoToFolder),
                    MenuItem::action("New Chat", NewWorkerChat),
                    MenuItem::action("New Folder…", file_actions::NewFolder),
                    MenuItem::action("Open in New Tab", commands::OpenInNewTab),
                    MenuItem::action("Open in New Window", commands::OpenInNewWindow),
                    MenuItem::action("Open Terminal Here", commands::Terminal),
                    MenuItem::action("Get Info", GetInfo),
                    MenuItem::action(
                        if cfg!(target_os = "macos") {
                            "Show in Finder"
                        } else {
                            "Show in System File Manager"
                        },
                        commands::Reveal,
                    ),
                    MenuItem::action("Connect This Folder", ConnectFolder),
                    MenuItem::action("Save Checkpoint", file_actions::SaveCheckpoint),
                    #[cfg(target_os = "linux")]
                    MenuItem::separator(),
                    #[cfg(target_os = "linux")]
                    MenuItem::action("Quit", Quit),
                ],
            },
            Menu {
                name: "Edit".into(),
                items: vec![
                    MenuItem::action("Undo File Change", file_actions::UndoFile),
                    MenuItem::action("Redo File Change", file_actions::RedoFile),
                    MenuItem::separator(),
                    MenuItem::action("Copy Files", file_actions::CopyFiles),
                    MenuItem::action("Cut Files", file_actions::CutFiles),
                    MenuItem::action("Paste Files", file_actions::PasteFiles),
                    MenuItem::action("Select All", SelectAll),
                    MenuItem::action("Rename…", file_actions::RenameFile),
                    MenuItem::action("Move to Trash", file_actions::TrashFiles),
                ],
            },
            Menu {
                name: "View".into(),
                items: vec![
                    MenuItem::action("Toggle AmpleFile Agent", agent::ToggleAgent),
                    MenuItem::separator(),
                    MenuItem::action("Refresh", Refresh),
                    MenuItem::action("Show Hidden Files", ShowHidden),
                    MenuItem::action("Show Tab Bar", tabs::ToggleTabBar),
                    MenuItem::action("Search", search::FindFiles),
                    MenuItem::action("Show or Hide Panel", TogglePanel),
                ],
            },
            #[cfg(target_os = "linux")]
            Menu {
                name: "Go".into(),
                items: vec![
                    MenuItem::action("Back", Back),
                    MenuItem::action("Forward", Forward),
                    MenuItem::action("Parent Folder", Up),
                    MenuItem::separator(),
                    MenuItem::action("Go to Folder…", GoToFolder),
                    MenuItem::action("Trash", file_actions::OpenTrash),
                ],
            },
            Menu {
                name: "Help".into(),
                items: vec![
                    MenuItem::action("Shortcut Keys", settings::ShowShortcuts),
                    MenuItem::action("About AmpleFile", settings::AboutAmpleFile),
                ],
            },
        ]);
        let settings_state = state.clone();
        cx.on_action(move |_: &settings::OpenSettings, cx| {
            settings::open(
                settings_state.clone(),
                window_book::front_folder(cx),
                settings::Page::Appearance,
                cx,
            )
        });
        let shortcuts_state = state.clone();
        cx.on_action(move |_: &settings::ShowShortcuts, cx| {
            settings::open(
                shortcuts_state.clone(),
                window_book::front_folder(cx),
                settings::Page::Shortcuts,
                cx,
            )
        });
        let about_state = state.clone();
        cx.on_action(move |_: &settings::AboutAmpleFile, cx| {
            settings::open(
                about_state.clone(),
                window_book::front_folder(cx),
                settings::Page::About,
                cx,
            )
        });
        let agent_state = state.clone();
        cx.on_action(move |_: &agent::OpenAgent, cx| agent::open_at(agent_state.clone(), None, cx));
        let agent_state = state.clone();
        cx.on_action(move |_: &agent::ToggleAgent, cx| {
            // Resolve the invoking window after this action has released its borrow.
            let state = agent_state.clone();
            cx.defer(move |cx| agent::toggle(state, None, cx));
        });
        let new_path = home.clone();
        cx.on_action(move |_: &NewWindow, cx| {
            let path = window_book::front_folder_path(cx).unwrap_or_else(|| new_path.clone());
            window_book::new(path, cx);
        });
        cx.on_action(move |_: &Quit, _| {
            let _ = quit.try_send(QuitRequest::Quit(None));
        });
        let quit_state = state.clone();
        cx.spawn(async move |cx| {
            if let Ok(finished) = quitting.recv().await {
                if cx.update(|cx| {
                    #[cfg(target_os = "linux")]
                    if matches!(&finished, QuitRequest::Restart) {
                        restart.store(true, std::sync::atomic::Ordering::Release);
                        installed_updates::InstalledUpdate::restarting(cx);
                    }
                    window_book::before_quit(cx);
                }).is_err() {
                    return;
                }
                let task = cx.background_executor().spawn(async move {
                    let result = match finished {
                        QuitRequest::Quit(acknowledge) => {
                            let result = amplefile_host::HostClient::shutdown_desktop(&quit_state);
                            if let Some(acknowledge) = acknowledge {
                                acknowledge();
                            }
                            result
                        }
                        #[cfg(target_os = "linux")]
                        QuitRequest::Restart => {
                            if let Err(error) = amplefile_host::HostClient::shutdown_desktop_for_restart(&quit_state) {
                                eprintln!("AmpleFile could not shut down cleanly before restarting into the installed update: {error}");
                            }
                            Ok(())
                        }
                    };
                    quitting.close();
                    while let Ok(request) = quitting.recv().await {
                        if let QuitRequest::Quit(Some(acknowledge)) = request {
                            acknowledge();
                        }
                    }
                    if let Err(error) = result {
                        eprintln!("Could not finish quitting AmpleFile: {error}");
                    }
                    #[cfg(target_os = "linux")]
                    if let Some(watch) = logout_watch {
                        watch.unregister();
                    }
                });
                task.await;
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();
        #[cfg(target_os = "linux")]
        linux_integration::start(state.clone(), cx);
        #[cfg(target_os = "macos")]
        status_item::start(state.clone(), cx);
        cx.on_window_closed(window_book::closed).detach();
        let opening_agent = matches!(&intent, instance::Intent::Agent(_));
        window_book::start(state.clone(), intent.targets(), home, !opening_agent, cx);
        if let instance::Intent::Agent(at) = intent {
            agent::open_at(state, at, cx);
        }
        cx.spawn(async move |cx| {
            while let Ok(intent) = requests.recv().await {
                if cx.update(|cx| intent.deliver(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.activate(true);
    });
    drop(server);
    #[cfg(target_os = "linux")]
    if relaunch.load(std::sync::atomic::Ordering::Acquire) {
        use std::os::unix::process::CommandExt;
        let error = std::process::Command::new(amplefile_core::identity::INSTALLED_DESKTOP).exec();
        eprintln!("Could not restart AmpleFile: {error}");
    }
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn launch_resolves_a_relative_filename_with_a_colon() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().canonicalize()?.join("Notes:draft.txt");
        std::fs::write(&path, "draft")?;
        let paths = launch_paths(["Notes:draft.txt".into()], folder.path());
        let targets = instance::Intent::folders(&paths).targets();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].selected.as_ref(), Some(&path));
        Ok(())
    }

    #[test]
    fn launcher_filters_and_caps_resolved_targets() -> std::io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path().canonicalize()?;
        std::fs::create_dir(root.join(".amplefile"))?;
        std::fs::write(root.join("-selected file.txt"), "fixture")?;
        let second = root.join("second");
        std::fs::create_dir(&second)?;
        let target = second.join("-selected file.txt");
        std::fs::rename(root.join("-selected file.txt"), &target)?;
        std::fs::write(root.join("another file.txt"), "fixture")?;
        let other = root.join("uri file.txt");
        std::fs::write(&other, "fixture")?;
        let mut args = vec![
            "--ignored".into(),
            "missing".into(),
            ".amplefile".into(),
            "file://remote.invalid/unavailable".into(),
            url::Url::from_file_path(&other).unwrap().as_str().into(),
            "uri file.txt".into(),
            "another file.txt".into(),
            "--".into(),
            target.clone().into_os_string(),
            second.into_os_string(),
        ];
        for index in 0..10 {
            let folder = format!("folder-{index}");
            std::fs::create_dir(root.join(&folder))?;
            args.push(folder.into());
        }
        let intent = instance::Intent::folders(&launch_paths(args, &root));
        let targets = intent.targets();
        assert_eq!(targets.len(), 8);
        assert_eq!(targets[0].selected.as_ref(), Some(&other));
        assert_eq!(targets[1].selected.as_ref(), Some(&target));
        assert_eq!(targets[2].folder, root.join("folder-0"));
        assert_eq!(targets[7].folder, root.join("folder-5"));
        Ok(())
    }
}
