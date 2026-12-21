use super::*;

pub(super) fn product_tools() {
    use amplefile_core::{
        ChatMessage, Registry, append_chat_message_pinned, refresh_smart_search,
        set_smart_search_enabled,
    };
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let root = temp.path().join("docs");
    let child = root.join("nested");
    let other = temp.path().join("other");
    fs::create_dir_all(&child).unwrap();
    fs::create_dir(&other).unwrap();
    let reg = |p: &Path| Registry::connect(&state, p).unwrap();
    let own = reg(&root);
    let nested = reg(&child);
    let unrelated = reg(&other);
    let (older, newer) = if own.id < nested.id {
        (&own, &nested)
    } else {
        (&nested, &own)
    };
    for folder in [older, newer] {
        fs::write(
            folder.root.join("recall-order.txt"),
            "chartreuse ranks here",
        )
        .unwrap();
    }
    fs::File::open(older.root.join("recall-order.txt"))
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    for f in [&own, &nested, &unrelated] {
        fs::write(
            f.root.join("indigo.txt"),
            format!("indigo-{} product fixture", f.name),
        )
        .unwrap();
        append_chat_message_pinned(
            &f.root,
            &f.id,
            "private-chat",
            &ChatMessage::turn(
                "msg".into(),
                "user",
                format!("indigo-{}-private-chat", f.name),
                1000,
            ),
        )
        .unwrap();
        set_smart_search_enabled(&state, f, true).unwrap();
        refresh_smart_search(&state, f).unwrap();
    }
    let e = Engine::open_with_programs(
        &state,
        Harness::ALL
            .into_iter()
            .map(|h| (h, env::current_exe().unwrap()))
            .collect(),
    )
    .unwrap();
    let parent = e
        .start_worker(request(&root, Harness::Codex, "wait"), &own.id)
        .unwrap();
    let outsider = e
        .start_worker(request(&other, Harness::Codex, "wait"), &unrelated.id)
        .unwrap();
    wait(&e, parent.request.id, |r| r.reply == "Hel");
    let call = |task: Uuid, id: Uuid, name: &str, args: Value| {
        e.harness_tool(task, id, name.into(), args)
            .map(|v| v["structuredContent"].clone())
    };
    let act =
        |name: &str, args: Value| call(parent.request.id, Uuid::new_v4(), name, args).unwrap();
    let unknown_field = call(
        parent.request.id,
        Uuid::new_v4(),
        "find_roots",
        json!({"maxResults": 1}),
    )
    .unwrap_err();
    assert_eq!(
        unknown_field.to_string(),
        "The tool arguments do not match its schema."
    );
    let tree = act(
        "recall",
        json!({"query":"indigo","scope":"tree","exact":true}),
    );
    let detail = tree.to_string();
    assert!(
        detail.contains("nested/indigo.txt")
            && !detail.contains("nested-private-chat")
            && !detail.contains("indigo-other")
            && !detail.contains(&unrelated.id),
        "{tree}"
    );
    let ranked = act(
        "recall",
        json!({"query":"chartreuse","scope":"tree","kinds":["files"]}),
    );
    let groups = ranked["folders"].as_array().unwrap();
    assert_eq!(groups.len(), 2, "{ranked}");
    assert_eq!(groups[0]["connectedFolder"], newer.id, "{ranked}");
    assert_eq!(groups[1]["connectedFolder"], older.id, "{ranked}");
    assert!(
        call(
            parent.request.id,
            Uuid::new_v4(),
            "recall",
            json!({"query":"indigo","scope":"everywhere"})
        )
        .is_err()
    );
    let list = act(
        "checklist",
        json!({"items":[{"text":"Check the picture","status":"doing"}]}),
    );
    assert!(list.to_string().contains("Check the picture"));
    let checklist = |items| {
        e.harness_tool(
            parent.request.id,
            Uuid::new_v4(),
            "checklist".into(),
            json!({"items":items}),
        )
    };
    let result = checklist(json!([
        {"text":"Checked","status":"done"},{"text":"Preparing","status":"doing"},{"text":"Finish","status":"todo"}
    ])).unwrap();
    assert_eq!(
        result["content"][0]["text"],
        "Checklist saved (1 of 3 done):\n[x] Checked\n[~] Preparing\n[ ] Finish"
    );
    assert!(checklist(json!(vec![json!({"text":"A","status":"todo"}); 201])).is_err());
    assert_eq!(
        checklist(json!([])).unwrap()["content"][0]["text"],
        "Checklist cleared."
    );
    let direct = json!({
        "prompt": "generate-fixture-picture",
        "path": "Pictures/orchid.png",
        "shape": "wide",
        "model": {
            "provider": "codex",
            "id": "codex"
        }
    });
    let refusal = call(
        parent.request.id,
        Uuid::new_v4(),
        "generate_image",
        direct.clone(),
    )
    .unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "This Chat runs on Codex: make the picture with your own image tool. It shows in the Chat under the step that made it."
    );
    assert!(
        e.direct_children(parent.request.id, Some(&own.id))
            .unwrap()
            .children
            .is_empty()
    );

    let fixture_picture = |prompt| {
        json!({
            "prompt":prompt, "shape":"wide", "model":{"provider":"codex","id":"codex"}
        })
    };
    let mut native_picture = request(&root, Harness::Codex, "native picture step");
    native_picture.chat_id = "codex-native-picture".into();
    let native = e.start_worker(native_picture, &own.id).unwrap();
    let native = wait(&e, native.request.id, |turn| turn.status.is_terminal());
    assert_eq!(native.status, TurnStatus::Succeeded, "{native:?}");
    assert_eq!(native.tools.len(), 1);
    assert_eq!(native.tools[0].name, "generate_image");
    assert!(native.tools[0].image.is_some());

    let mut late_picture = request(&root, Harness::Pi, "late picture result fixture");
    late_picture.chat_id = "late-picture-result".into();
    let late_picture = e.start_worker(late_picture, &own.id).unwrap().request.id;
    wait(&e, late_picture, |turn| {
        turn.tools.iter().any(|step| step.id == "late-picture")
    });
    let produced = call(
        late_picture,
        Uuid::new_v4(),
        "generate_image",
        fixture_picture("generate-fixture-picture"),
    )
    .unwrap();
    let pending = e.get(late_picture).unwrap();
    assert_eq!(pending.tools.len(), 1, "{pending:?}");
    assert!(pending.tools[0].image.is_none());
    let image_id = produced["imageId"].as_str().unwrap();
    let marker = root.join("picture-result.json");
    fs::write(marker.with_extension("tmp"), image_id).unwrap();
    fs::rename(marker.with_extension("tmp"), marker).unwrap();
    let completed = wait(&e, late_picture, |turn| turn.status.is_terminal());
    assert_eq!(completed.status, TurnStatus::Succeeded, "{completed:?}");
    assert_eq!(completed.tools.len(), 1, "{completed:?}");
    assert_eq!(completed.tools[0].image.as_ref().unwrap().id, image_id);

    let mut request_image = request(&root, Harness::Pi, "");
    let picture_call = {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"amplefile-harness-call\0");
        hash.update(request_image.id.as_bytes());
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&hash.finalize()[..16]);
        let template = uuid::Builder::from_random_bytes(bytes)
            .into_uuid()
            .to_string();
        format!("{}000001", &template[..template.len() - 6])
            .parse::<Uuid>()
            .unwrap()
    };
    request_image.prompt = format!("picture step fixture {picture_call} wait to steer");
    request_image.chat_id = "picture-owner".into();
    let image_turn = e.start_worker(request_image, &own.id).unwrap();
    let picture_task = image_turn.request.id;
    wait(&e, picture_task, |r| {
        r.can_steer && r.tools.iter().any(|step| step.name == "generate_image")
    });
    let image = |args| call(picture_task, Uuid::new_v4(), "generate_image", args);
    #[cfg(target_os = "linux")]
    let (original, meta) = {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        fs::create_dir(root.join("Pictures")).unwrap();
        let file = root.join("Pictures/orchid.png");
        fs::write(&file, b"original").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let original = fs::File::open(&file).unwrap();
        rustix::fs::fsetxattr(
            &original,
            "user.fixture",
            b"keep",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        let meta = original.metadata().unwrap();
        assert_eq!(meta.nlink(), 1);
        (original, meta)
    };
    let path_checked = root.join("Picture refs");
    fs::create_dir(&path_checked).unwrap();
    image::RgbImage::new(1, 1)
        .save(path_checked.join("reference.png"))
        .unwrap();
    let alias = temp.path().join("reference alias");
    std::os::unix::fs::symlink(&path_checked, &alias).unwrap();
    let mut refs = direct.clone();
    refs["references"] = json!([alias.join("reference.png")]);
    let result = e
        .harness_tool(picture_task, picture_call, "generate_image".into(), refs)
        .unwrap();
    assert_eq!(
        result["content"][0]["text"],
        "Made the image (2×3) with Codex (codex). It shows in the Chat. Saved it to Pictures/orchid.png in this folder."
    );
    let produced = result["structuredContent"].clone();
    assert_eq!(produced["width"], 2, "{produced}");
    assert_eq!(produced["height"], 3);
    let image_id = produced["imageId"].as_str().unwrap();
    let record = e.get(picture_task).unwrap();
    let steps = record
        .tools
        .iter()
        .filter(|step| step.name == "generate_image")
        .collect::<Vec<_>>();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0].image.as_ref().unwrap().id, image_id);
    let pic = amplefile_engine::read_generated_image(&state, image_id).unwrap();
    assert_eq!(fs::read(root.join("Pictures/orchid.png")).unwrap(), pic.1);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let actual = fs::File::open(root.join("Pictures/orchid.png")).unwrap();
        let info = actual.metadata().unwrap();
        assert_eq!(
            (info.uid(), info.gid(), info.mode()),
            (meta.uid(), meta.gid(), meta.mode())
        );
        assert_eq!(original.metadata().unwrap().nlink(), 0);
        let mut xattr = [0; 16];
        let n = rustix::fs::fgetxattr(&actual, "user.fixture", &mut xattr[..]).unwrap();
        assert_eq!(&xattr[..n], b"keep");
        assert!(!root.join("Pictures/orchid copy.png").exists());
        assert!(
            amplefile_core::list_checkpoints(&state, &root)
                .unwrap()
                .iter()
                .all(|row| !row
                    .label
                    .as_deref()
                    .unwrap_or_default()
                    .contains("Before adding"))
        );
        fs::write(root.join("Pictures/orchid.jpg"), b"existing jpeg name").unwrap();
        let mut returned_jpeg = direct.clone();
        returned_jpeg["prompt"] = "generate-fixture-picture fixture-jpeg".into();
        assert_eq!(
            image(returned_jpeg).unwrap_err().to_string(),
            "Pictures/orchid.jpg already exists. Choose a new image file name."
        );
        assert_eq!(
            fs::read(root.join("Pictures/orchid.jpg")).unwrap(),
            b"existing jpeg name"
        );
        fs::hard_link(
            root.join("Pictures/orchid.png"),
            root.join("Pictures/link.png"),
        )
        .unwrap();
        assert_eq!(
            image(direct.clone()).unwrap_err().to_string(),
            "Choose an ordinary image file with a single link."
        );
    }
    assert!(
        e.child_chats(std::slice::from_ref(&own.id))
            .unwrap()
            .iter()
            .any(|child| child.parent == image_turn.request.chat_id
                && child.title == "Picture"
                && child.status == "Done")
    );
    assert!(image(json!({"prompt":"outside","path":"../outside.png"})).is_err());
    assert_eq!(
        image(json!({"prompt":"outside","path":".git/x.png"}))
            .unwrap_err()
            .to_string(),
        "Choose an image path outside hidden Git folders."
    );
    let named = image(json!({
        "prompt": "A calm teal banner, no text",
        "shape": "wide",
        "model": {
            "provider": "codex",
            "id": "codex"
        }
    }))
    .unwrap();
    assert_eq!(named["name"], "A calm teal banner.png");
    assert_eq!(
        image(fixture_picture("fixture returns no picture"))
            .unwrap_err()
            .to_string(),
        "Codex finished without making a picture. Try again, or describe the picture differently."
    );
    assert_eq!(
        image(fixture_picture("generate-fixture-picture-error"))
            .unwrap_err()
            .to_string(),
        "Codex could not make the picture. Synthetic image service failure."
    );
    let missing = image(json!({"prompt":"none","references":["missing.png"]})).unwrap_err();
    assert_eq!(missing.to_string(), "There is no picture at missing.png.");
    // Pictures/orchid.png exists. A different spelling must not send it.
    let distinct =
        image(json!({"prompt":"none","references":[" Pictures/orchid.png"]})).unwrap_err();
    assert_eq!(
        distinct.to_string(),
        "There is no picture at  Pictures/orchid.png."
    );
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let indexer = amplefile_core::SmartSearchService::start(&state).unwrap();
        amplefile_core::append_agent_chat_message(
            &state,
            "agent-older-chat",
            &ChatMessage::turn(
                "agent-old-message".into(),
                "user",
                "indigo agenda notes".into(),
                1000,
            ),
        )
        .unwrap();
        let deadline = Instant::now() + super::fixture_timeout();
        loop {
            let indexed =
                amplefile_core::smart_search_agent_chats(&state, "indigo", 4, None).unwrap();
            if !indexed.hits.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "{indexed:?}");
            std::thread::sleep(Duration::from_millis(30));
        }
        let mut agent = request(&root, Harness::Pi, "wait to steer");
        agent.chat_id = "agent-picture-fixture".into();
        let agent = e.start_agent(agent, "popover", None).unwrap();
        wait(&e, agent.request.id, |r| r.can_steer);
        let earlier = call(
            agent.request.id,
            Uuid::new_v4(),
            "recall",
            json!({"query":"indigo","scope":"my-chats"}),
        )
        .unwrap();
        assert_eq!(earlier["hits"].as_array().unwrap().len(), 1);
        assert_eq!(earlier["hits"][0]["conversationId"], "agent-older-chat");
        assert_eq!(earlier["hits"][0]["messageId"], "agent-old-message");
        assert!(
            earlier["coverage"]
                .as_str()
                .unwrap()
                .contains("Searched your own earlier Chats")
        );
        indexer.shutdown();
        let agent_picture = |extra: Value| {
            let mut args = direct.clone();
            args.as_object_mut().unwrap().remove("path");
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            e.harness_tool(
                agent.request.id,
                Uuid::new_v4(),
                "generate_image".into(),
                args,
            )
        };
        let chat_images = fs::read_dir(state.join("generated-images"))
            .unwrap()
            .count();
        let temporary =
            agent_picture(json!({"path":"Unneeded/banner.png","temporary":true})).unwrap();
        assert!(temporary["structuredContent"].get("imageId").is_none());
        assert!(temporary["structuredContent"].get("path").is_none());
        assert!(
            !temporary["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("It shows in the Chat.")
        );
        let file = Path::new(temporary["structuredContent"]["file"].as_str().unwrap());
        assert!(file.starts_with(std::env::temp_dir().join("amplefile-images")));
        assert_eq!(fs::read(file).unwrap(), pic.1);
        fs::remove_file(file).unwrap();
        fs::remove_dir(file.parent().unwrap()).unwrap();
        let management = state.join("management");
        assert!(!management.join("Unneeded").exists());
        let relative = "Agent Pictures/banner.png";
        let placed = agent_picture(json!({"path":relative})).unwrap();
        assert_eq!(placed["structuredContent"]["path"], relative);
        assert_eq!(
            placed["structuredContent"]["file"],
            json!(management.join(relative))
        );
        assert_eq!(fs::read(management.join(relative)).unwrap(), pic.1);
        fs::set_permissions(management.join(relative), fs::Permissions::from_mode(0o640)).unwrap();
        fs::write(management.join(relative), b"older image bytes").unwrap();
        agent_picture(json!({"path":relative})).unwrap();
        assert_eq!(fs::read(management.join(relative)).unwrap(), pic.1);
        assert_eq!(
            fs::metadata(management.join(relative))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
        assert_eq!(
            fs::read_dir(state.join("generated-images"))
                .unwrap()
                .count(),
            chat_images
        );
        assert!(agent_picture(json!({"path":"../outside.png"})).is_err());
        assert!(agent_picture(json!({"path":".amplefile/conversations/hidden.png"})).is_err());
        e.stop(agent.request.id).unwrap();
        wait(&e, agent.request.id, |r| r.status.is_terminal());
    }
    let mut delegated = request(&root, Harness::Pi, "wait to steer");
    delegated.chat_id = "delegated-picture-fixture".into();
    let delegated = e
        .start_worker_from(delegated, &own.id, "system", Some(parent.request.id))
        .unwrap();
    let mut delegated_image = direct;
    delegated_image.as_object_mut().unwrap().remove("path");
    let refused = call(
        delegated.request.id,
        Uuid::new_v4(),
        "generate_image",
        delegated_image.clone(),
    )
    .unwrap_err();
    assert!(
        refused
            .to_string()
            .starts_with("Only a Chat's own turn can ask Codex for a picture."),
        "{refused}"
    );
    wait(&e, delegated.request.id, |r| r.can_steer);
    let asked = e
        .ask(
            Uuid::new_v4(),
            Some(&own.id),
            delegated.request.id,
            "Which picture shape?",
            &[],
            "person",
        )
        .unwrap();
    let continued = e
        .answer(
            Uuid::new_v4(),
            Some(&own.id),
            asked["questionId"].as_str().unwrap(),
            "wait to steer",
        )
        .unwrap();
    assert_eq!(continued.request_id, delegated.request_id);
    assert!(continued.parent_agent_task.is_none());
    wait(&e, continued.request.id, |r| r.can_steer);
    let refused = call(
        continued.request.id,
        Uuid::new_v4(),
        "generate_image",
        delegated_image,
    )
    .unwrap_err();
    assert!(
        refused
            .to_string()
            .starts_with("Only a Chat's own turn can ask Codex for a picture.")
    );
    assert!(
        e.child_chats(std::slice::from_ref(&own.id))
            .unwrap()
            .iter()
            .all(|child| { child.parent != continued.request.chat_id || child.title != "Picture" })
    );
    e.stop(continued.request.id).unwrap();
    e.steer(
        Uuid::new_v4(),
        Some(&own.id),
        picture_task,
        "Use the new instructions",
    )
    .unwrap();
    wait(&e, picture_task, |r| r.status.is_terminal());
    let child = act(
        "delegate_task",
        json!({"task":"wait","title":"Independent review","mode":"async"}),
    );
    let child_id = child["taskId"].as_str().unwrap();
    assert_eq!(child["status"], "running");
    let shown = act("chat_children", json!({}));
    assert!(
        shown["children"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["taskId"] == child_id),
        "{shown}"
    );
    assert!(
        call(
            outsider.request.id,
            Uuid::new_v4(),
            "task_cancel",
            json!({"taskId":child_id})
        )
        .is_err()
    );
    let child_chat = child["childThreadId"].as_str().unwrap();
    let thread = act(
        "amplefile_engine_thread_read",
        json!({"threadId":child_chat}),
    );
    assert_eq!(thread["thread"]["threadId"], child_chat, "{thread}");
    assert!(
        call(
            outsider.request.id,
            Uuid::new_v4(),
            "amplefile_engine_thread_read",
            json!({"threadId":child_chat})
        )
        .is_err()
    );
    assert!(
        call(
            parent.request.id,
            Uuid::new_v4(),
            "amplefile_engine_thread_send",
            json!({"threadId":parent.request.chat_id,"message":"loop"})
        )
        .is_err()
    );
    let pending = act(
        "amplefile_engine_pending_request",
        json!({"threadId":child_chat,"action":"list"}),
    );
    assert_eq!(pending["requestIds"], json!([]));
    let stop = act("task_cancel", json!({"taskId":child_id}));
    assert_eq!(stop["status"], "cancel_requested");
    wait(&e, child_id.parse().unwrap(), |r| r.status.is_terminal());
    let delegated = act(
        "delegate_task",
        json!({"task":"ordinary assignment","mode":"wait","timeoutMs":3000}),
    );
    assert_eq!(delegated["status"], "completed", "{delegated}");
    assert_eq!(delegated["summary"], "Hello");
    amplefile_core::set_smart_search_master(&state, false).unwrap();
    let disabled = act("recall", json!({"query":"indigo","scope":"tree"}));
    assert_eq!(
        disabled,
        json!({
            "query":"indigo","scope":"tree","folders":[],
            "coverage":"Smart Search is turned off in Settings → Search."
        })
    );
    e.stop(parent.request.id).unwrap();
    e.stop(outsider.request.id).unwrap();
    e.shutdown();
    assert!(
        call(
            parent.request.id,
            Uuid::new_v4(),
            "checklist",
            json!({"items":[]})
        )
        .is_err()
    );
    let history = amplefile_core::read_chat(&root, &image_turn.request.chat_id).unwrap();
    let delivered = history.iter().find(|m| m.role == "assistant").unwrap();
    assert!(
        delivered.details["workTrail"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["image"]["id"] == image_id)
    );
    fs::write(
        amplefile_engine::generated_image_path(&state, image_id).unwrap(),
        b"changed",
    )
    .unwrap();
    assert!(amplefile_engine::read_generated_image(&state, image_id).is_err());
    println!(
        "PASS named product tools: Worker tree recall found nested files and withheld sibling and nested Chat data; persisted checklist; Codex image child retained real PNG bytes with 2x3 dimensions in Chat and ordinary folder, digest tamper rejected; independent same-folder child, unrelated caller refused, normal wait delivered one result and Stop drained."
    );
}
