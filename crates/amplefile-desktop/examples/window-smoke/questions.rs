use super::*;
use amplefile_engine::{Harness, TurnRequest, TurnStatus};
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
#[cfg(target_os = "linux")]
fn option_ink((x, y, width, height): (i32, i32, i32, i32)) -> usize {
    let crop = format!("{width}x{height}+{x}+{y}");
    Command::new("import")
        .args(["-window", "root", "-crop", &crop, "-depth", "8", "rgb:-"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or(0, |o| {
            o.stdout
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|p| p.iter().map(|v| u16::from(*v)).sum::<u16>() > 550)
                .count()
        })
}
#[cfg(target_os = "linux")]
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
    let accessibility = atspi::Session::start()?;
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
    let activate_window = |window: &str| -> Result<()> {
        xd(&["windowactivate", "--sync", window, "windowfocus", window])?;
        Ok(())
    };
    for window in &wins {
        activate_window(window)?;
        wait_for_first_paint(window)?;
    }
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
    let bounds =
        |name| accessibility.bounds_when(atspi::Role::Button, name, atspi::in_active_window);
    for (i, window) in wins.iter().enumerate() {
        activate_window(window)?;
        let amber = bounds("Choose Amber")?;
        let indigo = bounds("Choose Indigo")?;
        wait_until(
            || option_ink(amber) > 160 && option_ink(indigo) > 160,
            "the same durable answer options visible in both windows",
        )
        .inspect_err(|_| {
            let _ = capture(window, evidence, &format!("failed-question-{}.png", i + 1));
        })?;
        capture(window, evidence, &format!("durable-question-{}.png", i + 1))?;
    }
    let second = &wins[1];
    let answer = if accessible {
        "Amber with indigo details"
    } else {
        "Choose Amber"
    };
    if accessible {
        let bus = &accessibility.bus;
        let prompt = "Your answer to Choose a color for the fixture.";
        accessibility.find(atspi::Role::Entry, prompt)?;
        for name in ["Choose Amber", "Choose Indigo", "Send Answer"] {
            accessibility.find(atspi::Role::Button, name)?;
        }
        let inputs: Vec<_> = atspi::flat(bus)?
            .into_iter()
            .filter(|item| {
                item.name == prompt && item.has_role(bus, atspi::Role::Entry).unwrap_or(false)
            })
            .collect();
        assert_eq!(inputs.len(), 2, "One answer field in each window");
        activate_window(second)?;
        let input = accessibility.find_when(atspi::Role::Entry, prompt, atspi::in_active_window)?;
        input.grab_focus(bus)?;
        wait_until(
            || input.is_focused(bus).unwrap_or(false),
            "the answer field focused in the second window",
        )?;
        xd(&["type", "--clearmodifiers", answer])?;
        wait_until(
            || input.text(bus).is_ok_and(|text| text == answer),
            "the exact free-text answer before Send",
        )?;
        accessibility.find_when(atspi::Role::Button, "Send Answer", |button| {
            const ENABLED: u32 = 1 << 8;
            let state: Vec<u32> = button.call("GetState", &())?;
            Ok(state.first().is_some_and(|bits| bits & ENABLED != 0)
                && atspi::in_active_window(button)?)
        })?;
        xd(&["key", "Return"])?;
    } else {
        let (x, y, width, height) = bounds("Choose Amber")?;
        xd(&[
            "mousemove",
            &(x + width / 2).to_string(),
            &(y + height / 2).to_string(),
            "click",
            "1",
        ])?;
    }
    wait_until(
        || {
            host.person_questions(Some(&folder.id), chat)
                .is_ok_and(|rows| {
                    rows.iter().any(|row| {
                        row.question_id == qid && row.saved_answer.as_deref() == Some(answer)
                    })
                })
        },
        "the exact saved answer while its turn remains active",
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
        .rfind(|q| q["questionId"] == qid)
        .ok_or("Missing answer")?;
    assert_eq!(answered["answer"], answer);
    assert!(answered["continuationTaskId"].is_null());
    assert_eq!(host.get(fresh)?.status, TurnStatus::Running);
    assert_eq!(host.list(Some(chat))?.len(), 1);
    activate_window(&wins[0])?;
    accessibility.find_when(
        atspi::Role::BlockQuote,
        &format!("Your saved answer, {answer}"),
        atspi::in_active_window,
    )?;
    wait_until(
        || {
            ["Choose Amber", "Choose Indigo"].iter().all(|option| {
                matches!(
                    accessibility.visible(atspi::Role::Button, option),
                    Ok(false)
                )
            })
        },
        "the answer options removed from both windows",
    )?;
    accessibility.find_when(atspi::Role::Button, "Continue with Saved Answer", |proxy| {
        const ENABLED: u32 = 1 << 8;
        let state: Vec<u32> = proxy.call("GetState", &())?;
        Ok(
            atspi::in_active_window(proxy)?
                && state.first().is_some_and(|part| part & ENABLED == 0),
        )
    })?;
    capture(&wins[0], evidence, "after-answer-other-window.png")?;
    fs::write(home.join("release-turn"), "Continue")?;
    wait_until_for(
        Duration::from_secs(45),
        || {
            host.list(Some(chat))
                .is_ok_and(|r| r.len() == 2 && r.iter().all(|t| t.status == TurnStatus::Succeeded))
        },
        "exactly one continuation after releasing the active turn",
    )
    .inspect_err(|_| match host.list(Some(chat)) {
        Ok(turns) => {
            for turn in turns {
                eprintln!(
                    "Question turn {} ended the wait as {:?}",
                    turn.request.id, turn.status
                );
            }
        }
        Err(error) => eprintln!("Could not read the question's turns: {error}"),
    })?;
    let answered = history()?
        .into_iter()
        .rfind(|q| q["questionId"] == qid)
        .ok_or("Missing continuation")?;
    let continuation: Uuid = serde_json::from_value(answered["continuationTaskId"].clone())?;
    assert_ne!(continuation, fresh);
    assert_eq!(host.get(continuation)?.request.prompt, answer);
    assert!(host.person_questions(Some(&folder.id), chat)?.is_empty());
    println!(
        "{}",
        json!({"evidence":evidence,"twoWindows":true,"otherScopesEmpty":true,"optionsRemovedFromBothWindows":true,"savedAnswerVisibleWhileQueued":true,"queuedDuringActiveTurn":true,"userAnswer":answer,"atspiFocusedTextInput":accessible,"exactlyOneContinuation":true})
    );
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn scenario(_evidence: &Path, _accessible: bool) -> Result<()> {
    Err("The two-window question journey requires Linux AT-SPI".into())
}
