//! One opt-in live turn in a disposable profile. No prompts are sent by discovery.
use amplefile_engine::{Harness, TurnRequest, TurnStatus, Uuid};
use amplefile_host::{HostClient, Surface};
use serde_json::json;
use std::{
    env, fs, io,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};
fn main() -> io::Result<()> {
    let mode = env::args().nth(1).unwrap_or_default();
    let harness = env::args()
        .nth(2)
        .unwrap_or_else(|| "antigravity".into())
        .parse::<Harness>()
        .map_err(|_| io::Error::other("Choose a supported harness."))?;
    if !matches!(
        mode.as_str(),
        "catalog" | "reply" | "metadata" | "timeout" | "isolated" | "untrusted"
    ) || env::var("AMPLEFILE_DISPOSABLE_SIGNED_IN_TEST").as_deref() != Ok("1")
    {
        return Err(io::Error::other(
            "Run this probe in its disposable profile.",
        ));
    }
    let state = amplefile_core::state_root()?;
    let folder = Path::new("/probe/folder");
    fs::create_dir_all(folder)?;
    let engine = HostClient::launch(&state)?;
    let catalog_started = Instant::now();
    let catalog = engine.model_catalog(true)?;
    let catalog_ms = catalog_started.elapsed().as_millis();
    if mode == "isolated" || mode == "untrusted" {
        if catalog.iter().any(|v| {
            v.status.harness == harness
                && v.status.readiness != amplefile_engine::HarnessReadiness::NotInstalled
        }) {
            return Err(io::Error::other(
                "An isolated profile inherited an unexpected executable.",
            ));
        }
        println!("{}", json!({"mode":mode,"inherited":false}));
        engine.shutdown()?;
        return Ok(());
    }
    let target = catalog
        .into_iter()
        .find(|v| v.status.harness == harness)
        .ok_or_else(|| io::Error::other("Missing harness catalog entry."))?;
    let mut result = json!({
        "discoveryMs": catalog_ms,
        "mode": mode,
        "harness": target.status.harness,
        "readiness": target.status.readiness,
        "models": target.models.iter().map(|m|json!({"id":m.id,"name":m.name})).collect::<Vec<_>>()
    });
    if mode == "timeout" {
        assert_eq!(
            target.status.readiness,
            amplefile_engine::HarnessReadiness::Unavailable
        );
        assert!(
            target
                .status
                .detail
                .as_deref()
                .is_some_and(|e| e.contains("did not finish connecting"))
        );
    }
    if !target.ready() {
        result["detail"] = json!(
            target
                .status
                .detail
                .as_deref()
                .unwrap_or("No available model.")
        );
        println!("{result}");
        engine.shutdown()?;
        return if matches!(mode.as_str(), "catalog" | "timeout") {
            Ok(())
        } else {
            Err(io::Error::other("The harness is unavailable."))
        };
    }
    if mode == "reply" || mode == "metadata" {
        let model = target
            .models
            .iter()
            .find(|m| {
                let n = m.name.to_lowercase();
                n.contains("haiku") || n.contains("mini") || n.contains("flash")
            })
            .unwrap_or(&target.models[0]);
        let registration = engine.register(Uuid::new_v4(), folder, Surface::MainWindow)?;
        let owner = amplefile_core::read_identity(folder)?
            .ok_or_else(|| io::Error::other("Registration did not persist its identity."))?
            .id;
        assert!(registration.to_string().contains(&owner));
        let id = Uuid::new_v4();
        let chat = format!("worker-smoke-{id}");
        let marker = "The orchid is purple.";
        let at = Instant::now();
        let choice = amplefile_engine::ModelChoice {
            id: harness,
            model: model.id.clone(),
            thinking: None,
        };
        engine.choose_model(Some(&owner), None, Some(choice))?;
        let saved = engine.resolve_model(Some(&owner), Some(&chat))?;
        if saved.id != harness {
            return Err(io::Error::other(
                "The saved Chat resolved to a different harness.",
            ));
        }
        engine.start_worker(
            TurnRequest {
                id,
                chat_id: chat.clone(),
                cwd: folder.into(),
                harness: saved.id,
                model: Some(saved.model.clone()),
                prompt: format!("Reply with exactly this sentence. Use no tools. {marker}"),
            },
            &owner,
        )?;
        loop {
            let turn = engine.get(id)?;
            if turn.status.is_terminal() {
                let messages = amplefile_core::read_chat(folder, &chat)?;
                let portable = messages
                    .iter()
                    .any(|m| m.role == "assistant" && m.content.trim() == marker);
                result["turn"] = json!({
                    "status": turn.status,
                    "selectedModel": model.id,
                    "exactReply": turn.reply.trim()==marker,
                    "portableReply": portable,
                    "externalSession": turn.session_id.is_some(),
                    "durationMs": at.elapsed().as_millis(),
                    "reportedUsage": turn.usage
                });
                let persisted = fs::read(
                    amplefile_engine::turn_updates_dir(&state).join(format!("{id}.json")),
                )?;
                let persisted: serde_json::Value = serde_json::from_slice(&persisted)?;
                let actual = &persisted["request"]["harness"];
                if actual != harness.id() {
                    return Err(io::Error::other("The turn persisted with another harness."));
                }
                result["turn"]["persistedHarness"] = actual.clone();
                result["turn"]["savedChatModel"] = json!(saved);
                if turn.status != TurnStatus::Succeeded || turn.reply.trim() != marker || !portable
                {
                    result["turn"]["error"] = json!(turn.error);
                    println!("{result}");
                    return Err(io::Error::other(
                        "The real Worker did not return and persist the expected sentence.",
                    ));
                }
                break;
            }
            if at.elapsed() > Duration::from_secs(100) {
                engine.stop(id)?;
                return Err(io::Error::other(
                    "The real Worker did not finish in 100 seconds.",
                ));
            }
            sleep(Duration::from_millis(100));
        }
        if mode == "metadata" {
            let deadline = Instant::now() + Duration::from_secs(52);
            loop {
                let transcript = amplefile_core::read_chat(folder, &chat)?;
                if let Some(title) = transcript.iter().find(|m| {
                    m.details
                        .get("titleSource")
                        .is_some_and(|v| v == "generated")
                }) {
                    result["chatTitle"] = json!(title.content);
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::other("No generated conversation title arrived."));
                }
                sleep(Duration::from_millis(100));
            }
            fs::write(
                folder.join("orchid-care.txt"),
                "The purple orchid needs watering on Wednesdays.",
            )?;
            let suggestions = engine.folder_suggestions(
                owner.clone(),
                std::path::PathBuf::new(),
                Vec::new(),
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            if suggestions.suggestions.is_empty() {
                return Err(io::Error::other(
                    "The provider returned no suggested requests.",
                ));
            }
            result["folderRecommendations"] = json!(suggestions);
        }
    }
    engine.shutdown()?;
    println!("{result}");
    Ok(())
}
