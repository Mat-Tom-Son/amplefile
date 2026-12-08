use super::*;
use amplefile_engine::{Harness, TurnRequest};
use amplefile_host::{ConversationAct, HostClient, Surface};
use std::os::unix::ffi::OsStrExt;

pub(super) struct Manager(Option<Child>);
impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(wm) = self.0.as_mut() {
            let _ = wm.kill();
            let _ = wm.wait();
        }
    }
}
pub(super) fn private_manager(evidence: &Path) -> Result<Manager> {
    let display = env::var("DISPLAY")?;
    let display = display.split('.').next().unwrap_or("");
    if !display
        .strip_prefix(':')
        .is_some_and(|id| !id.is_empty() && id.chars().all(|d| d.is_ascii_digit()))
        || !fs::read_dir("/proc")?
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .chars()
                    .all(|c| c.is_ascii_digit())
            })
            .any(|e| {
                fs::read(e.path().join("cmdline")).is_ok_and(|b| {
                    let mut argv = b.split(|c| *c == 0);
                    argv.next().is_some_and(|cmd| cmd.ends_with(b"Xvfb"))
                        && argv.any(|a| a == display.as_bytes())
                })
            })
    {
        return Err("The question journey requires a private Xvfb display.".into());
    }
    let managed = || {
        Command::new("xprop")
            .args(["-root", "_NET_SUPPORTING_WM_CHECK"])
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("window id"))
    };
    if managed() {
        return Ok(Manager(None));
    }
    let profile = evidence.join("manager");
    fs::create_dir_all(&profile)?;
    let command = env::var_os("AMPLEFILE_PILOT_OPENBOX").unwrap_or_else(|| "openbox".into());
    let child = Command::new(command)
        .arg("--sm-disable")
        .env("HOME", &profile)
        .env("XDG_CONFIG_HOME", profile.join(".config"))
        .stderr(fs::File::create(profile.join("openbox.log"))?)
        .spawn()?;
    let wm = Manager(Some(child));
    wait_until(managed, "the private window manager")?;
    Ok(wm)
}
fn option_ink(w: &str) -> usize {
    Command::new("import")
        .args([
            "-window",
            w,
            "-crop",
            "125x16+984+635",
            "-depth",
            "8",
            "rgb:-",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or(0, |o| {
            o.stdout
                .chunks_exact(3)
                .filter(|p| p.iter().map(|v| u16::from(*v)).sum::<u16>() > 550)
                .count()
        })
}
pub fn scenario(evidence: &Path, accessible: bool) -> Result<()> {
    let _manager = private_manager(evidence)?;
    let exe = env::current_exe()?;
    let desktop = exe
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop")?
        .join("amplefile-desktop");
    let home = evidence.join("home");
    let profile = evidence.join("profile");
    previously_onboarded(&profile)?;
    let owner = evidence.join("Questions Folder");
    let bin = evidence.join("bin");
    for dir in [&home, &owner, &bin] {
        fs::create_dir(dir)?;
    }
    symlink(&exe, bin.join("claude"))?;
    let folder = amplefile_core::Registry::connect(&profile, &owner)?;
    let chat = "conversation-two-windows";
    amplefile_core::append_chat_message_pinned(
        &owner,
        &folder.id,
        chat,
        &amplefile_core::ChatMessage::turn(
            "seed".into(),
            "assistant",
            "Open Chat for the question test.".into(),
            1,
        ),
    )?;
    let win = profile.join("native-window");
    fs::create_dir_all(&win)?;
    let second_id = Uuid::new_v4().to_string();
    let windows = ["primary", &second_id]
        .map(|id| json!({"id":id,"bounds":[0,0,1280,800],"maximized":false}));
    fs::write(
        win.join("windows.json"),
        json!({"windows":windows,"front":"primary"}).to_string(),
    )?;
    let tab = json!({"version":1,"active":0,"show_bar":false,"tabs":[{"location":owner.as_os_str().as_bytes(),"back":[],"forward":[],"recents":false,"view":{"panel":true,"selected":[],"offset":[0.,0.],"chat":[folder.id,chat],"query":null,"history":false}}]});
    for name in ["tabs.json".into(), format!("tabs-{second_id}.json")] {
        fs::write(win.join(name), tab.to_string())?;
    }
    #[cfg(target_os = "linux")]
    let mut accessibility = if accessible {
        use zbus::blocking::{Connection, Proxy, connection::Builder};
        let session = Connection::session()?;
        Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status")?
            .set_property("IsEnabled", true)?;
        let address: String =
            Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?
                .call("GetAddress", &())?;
        let registry = Command::new("/usr/libexec/at-spi2-registryd")
            .env("AT_SPI_BUS_ADDRESS", &address)
            .spawn()?;
        Some((
            Builder::address(address.as_str())?.build()?,
            Manager(Some(registry)),
        ))
    } else {
        None
    };
    let child = Command::new(&desktop)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
        .env(
            "PATH",
            env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
        )
        .stderr(fs::File::create(evidence.join("window.log"))?)
        .spawn()?;
    let _window = WindowProcess(child, profile.clone());
    let mut wins = vec![];
    wait_until(
        || {
            wins = xd(&["search", "--onlyvisible", "--name", "^Questions Folder"])
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
            wins.len() == 2
        },
        "two windows restored to the same Worker",
    )?;
    let host = HostClient::connect(&profile)?;
    let fresh = Uuid::new_v4();
    let request = TurnRequest {
        id: fresh,
        chat_id: chat.into(),
        cwd: owner.clone(),
        harness: Harness::ClaudeCode,
        model: Some("smoke-model".into()),
        prompt: "Wait across closed windows".into(),
    };
    host.start_worker(request, &folder.id)?;
    let ask = host.conversation(
        Uuid::new_v4(),
        Some(&folder.id),
        ConversationAct::Ask {
            task: fresh,
            question: "Choose a color for the fixture.".into(),
            options: vec!["Choose Amber".into(), "Choose Indigo".into()],
            respondent: "person".into(),
            asynchronous: true,
        },
        Surface::Cli,
    )?;
    let qid = ask["question"]["questionId"]
        .as_str()
        .ok_or("No question id on the CLI receipt")?;
    assert_eq!(
        host.person_questions(Some(&folder.id), chat)?[0].question_id,
        qid
    );
    assert!(host.person_questions(None, chat)?.is_empty());
    assert!(
        host.person_questions(Some(&folder.id), "other-chat")?
            .is_empty()
    );
    thread::sleep(Duration::from_millis(550));
    for (i, w) in wins.iter().enumerate() {
        xd(&["windowactivate", "--sync", w])?;
        wait_until(
            || option_ink(w) > 160,
            "the same durable answer options visible in both windows",
        )
        .inspect_err(|_| {
            eprintln!(
                "Window {} {:?} option ink {}",
                i + 1,
                xd(&["getwindowgeometry", w]),
                option_ink(w)
            );
            let _ = capture(w, evidence, &format!("failed-question-{}.png", i + 1));
        })?;
        capture(w, evidence, &format!("durable-question-{}.png", i + 1))?;
    }
    let second = &wins[1];
    let answer = if accessible {
        "Amber with indigo details"
    } else {
        "Choose Amber"
    };
    if accessible {
        #[cfg(target_os = "linux")]
        {
            use zbus::blocking::Proxy;
            let bus = &mut accessibility.as_mut().unwrap().0;
            let prompt = "Your answer to Choose a color for the fixture.";
            atspi::wait_for(bus, prompt)?;
            for name in ["Choose Amber", "Choose Indigo", "Send Answer"] {
                atspi::wait_for(bus, name)?;
            }
            let inputs: Vec<_> = atspi::flat(bus)?
                .into_iter()
                .filter(|n| n.name == prompt)
                .collect();
            assert_eq!(inputs.len(), 2, "One answer field in each window");
            for item in inputs {
                let component = Proxy::new(
                    bus,
                    item.bus.as_str(),
                    item.path.as_str(),
                    "org.a11y.atspi.Component",
                )?;
                let focused: bool = component.call("GrabFocus", &())?;
                if !focused {
                    return Err("AT-SPI refused focus for the answer input".into());
                }
            }
            xd(&["windowactivate", "--sync", second])?;
            thread::sleep(Duration::from_millis(125));
            xd(&["type", "--clearmodifiers", answer])?;
            xd(&["key", "Return"])?;
        }
        #[cfg(not(target_os = "linux"))]
        return Err("AT-SPI requires Linux".into());
    } else {
        xd(&["mousemove", "--window", second, "1040", "644", "click", "1"])?;
    }
    wait_until(
        || {
            host.person_questions(Some(&folder.id), chat)
                .is_ok_and(|q| q.is_empty())
        },
        "the option clicked in the second Chat",
    )?;
    let history = || -> Result<Vec<Value>> {
        let raw = fs::read_to_string(profile.join("requests/questions.jsonl"))?;
        Ok(raw
            .lines()
            .map(serde_json::from_str)
            .collect::<std::result::Result<_, _>>()?)
    };
    let answered = history()?
        .into_iter()
        .filter(|q| q["questionId"] == qid)
        .last()
        .ok_or("Missing answer")?;
    assert_eq!(answered["answer"], answer);
    assert!(answered["continuationTaskId"].is_null());
    xd(&["windowactivate", "--sync", &wins[0]])?;
    wait_until(
        || option_ink(&wins[0]) < 60,
        "the answered question removed from the other window",
    )?;
    capture(&wins[0], evidence, "after-answer-other-window.png")?;
    fs::write(home.join("release-turn"), "Continue")?;
    wait_until(
        || {
            host.list(Some(chat))
                .is_ok_and(|r| r.len() == 2 && r.iter().all(|t| t.status.is_terminal()))
        },
        "exactly one continuation after releasing the active turn",
    )?;
    let answered = history()?
        .into_iter()
        .filter(|q| q["questionId"] == qid)
        .last()
        .ok_or("Missing continuation")?;
    assert!(answered["continuationTaskId"].as_str().is_some());
    println!(
        "{}",
        json!({"evidence":evidence,"twoWindows":true,"otherScopesEmpty":true,"removedFromBothWindows":true,"queuedDuringActiveTurn":true,"userAnswer":answer,"atspiFocusedTextInput":accessible,"exactlyOneContinuation":true})
    );
    Ok(())
}
