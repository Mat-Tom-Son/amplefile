use amplefile_core::{
    ChatMessage, Registry, append_chat_message_pinned, refresh_smart_search,
    set_smart_search_enabled, smart_search, smart_search_status,
};
use serde_json::Value;
use std::{fs, io, os::unix::fs::symlink, path::Path};
#[test]
fn words_index_reads_changes_and_respects_ownership_and_live_exclusions() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(
        root.join("notes.md"),
        "Earlier note\nA dog needs its rabies vaccination",
    )?;
    fs::write(
        root.join("copy.md"),
        "Earlier note\nA dog needs its rabies vaccination",
    )?;
    append_chat_message_pinned(
        &root,
        &folder.id,
        "chat-1",
        &ChatMessage::turn(
            "msg-1".into(),
            "user",
            "Rabies vaccination follow-up".into(),
            1700000000000,
        ),
    )?;
    assert!(!smart_search_status(&state, &folder)?.enabled);
    let disabled = smart_search(&state, &folder, "vaccination", 10)?;
    assert!(disabled.hits.is_empty());
    assert_eq!(
        disabled.coverage["disabledReason"],
        "Smart Search is off for this Connected Folder."
    );
    set_smart_search_enabled(&state, &folder, true)?;
    let s = refresh_smart_search(&state, &folder)?;
    assert_eq!(s.files, Some(2));
    assert_eq!(s.chat_messages, Some(1));
    let r = smart_search(&state, &folder, "rabies vaccination", 10)?;
    assert_eq!(r.hits.len(), 2);
    let hit = r.hits.iter().find(|h| h.source == "file").unwrap();
    assert!(hit.fresh);
    assert_eq!(hit.duplicates.len(), 1);
    assert_eq!(hit.strength, "strong");
    fs::write(root.join("copy.md"), "Different")?;
    fs::write(root.join("notes.md"), "Different")?;
    assert!(
        !smart_search(&state, &folder, "rabies", 10)?
            .hits
            .iter()
            .find(|h| h.source == "file")
            .unwrap()
            .fresh
    );
    refresh_smart_search(&state, &folder)?;
    assert_eq!(smart_search(&state, &folder, "rabies", 10)?.hits.len(), 1);
    let sub = root.join("new");
    fs::create_dir(&sub)?;
    fs::write(sub.join("private.txt"), "privatecapability")?;
    refresh_smart_search(&state, &folder)?;
    assert_eq!(
        smart_search(&state, &folder, "privatecapability", 10)?
            .hits
            .len(),
        1
    );
    Registry::connect(&state, &sub)?;
    assert!(
        smart_search(&state, &folder, "privatecapability", 10)?
            .hits
            .is_empty()
    );
    fs::create_dir(root.join("ignored"))?;
    fs::write(root.join("ignored/a"), "hiddenreference")?;
    refresh_smart_search(&state, &folder)?;
    fs::write(root.join(".gitignore"), "ignored/\n")?;
    assert!(
        smart_search(&state, &folder, "hiddenreference", 10)?
            .hits
            .is_empty()
    );
    fs::rename(root.join("ignored"), root.join("moved"))?;
    symlink(root.join("moved"), root.join("ignored"))?;
    assert!(
        smart_search(&state, &folder, "hiddenreference", 10)?
            .hits
            .is_empty()
    );
    set_smart_search_enabled(&state, &folder, false)?;
    assert!(smart_search(&state, &folder, "rabies", 10)?.hits.is_empty());
    Ok(())
}

#[test]
fn ranked_search_from_the_folder_root_honors_the_window_limit() -> io::Result<()> {
    use amplefile_core::{RecallOptions, smart_search_scoped};

    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("profile");
    let root = fixture.path().join("work");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    for number in 0..12 {
        fs::write(
            root.join(format!("note-{number:02}.txt")),
            format!("Kingfisher report section {number}."),
        )?;
    }
    set_smart_search_enabled(&state, &folder, true)?;
    refresh_smart_search(&state, &folder)?;
    let global = smart_search(&state, &folder, "kingfisher", 12)?;
    assert_eq!(global.hits.len(), 12);
    let options = RecallOptions {
        limit: 8,
        path: Some(std::path::PathBuf::new()),
        ..Default::default()
    };
    let at_root = smart_search_scoped(&state, &folder, "kingfisher", &options)?;
    assert_eq!(
        at_root.hits.iter().map(|h| &h.path).collect::<Vec<_>>(),
        global.hits[..8].iter().map(|h| &h.path).collect::<Vec<_>>()
    );
    Ok(())
}

/// Uses the independent built release for both FTS candidate ranking and SQLite interchange.
#[test]
#[ignore = "requires released JavaScript modules and the original relevance set"]
fn release_relevance_corpus() -> io::Result<()> {
    let modules = std::env::var_os("AMPLEFILE_RELEASE_LOCAL_JS").unwrap();
    let source = std::env::var_os("AMPLEFILE_RELEASE_RELEVANCE_SET").unwrap();
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let corpus: Value = serde_json::from_slice(&fs::read(&source)?)?;
    for (path, value) in corpus["documents"].as_object().unwrap() {
        fs::write(root.join(path), value.as_str().unwrap())?;
    }
    set_smart_search_enabled(&state, &folder, true)?;
    let reference = |write: bool| -> io::Result<Value> {
        let out=std::process::Command::new("node").args(["--input-type=module","-e",r#"
 import fs from 'node:fs/promises';import {pathToFileURL} from 'node:url';const [base,root,id,corpus,write]=process.argv.slice(1);
 process.execArgv.length=0; const load=file=>import(pathToFileURL(base+'/'+file));const {recallConnectedFolder}=await load('index/recall.js');
 const {ConnectedFolderIndexService}=await load('index/indexer.js');const {noEmbedder,LlamaIndexEmbedder}=await load('index/embedder.js');const embedder=process.env.AMPLEFILE_INDEX_MODEL?new LlamaIndexEmbedder({gpu:false,threads:2}):noEmbedder; if(embedder!==noEmbedder){const [probe]=await embedder.embed([{text:'vaccine'}],undefined,{priority:'background'});if(!probe?.vector)throw Error('Release embedding missing: '+(embedder.unavailableReason()??JSON.stringify(probe)));}
 if(write==='true'){const folder={id,connectedFolderRoot:root};const index=new ConnectedFolderIndexService({embedder,resolve:async()=>folder,delays:{shownMs:600000,changedMs:600000,turnMs:600000,retryMs:600000},extract:{pdf:null}});await index.configure(folder,{mode:'on'});await index.sync(folder);globalThis.index=index;}
 const queries=JSON.parse(await fs.readFile(corpus)).queries; const results=[];const timings=[];
 for(const {query} of queries){let r=await recallConnectedFolder(root,query,{limit:10,embedder});results.push(r.hits.map(h=>({path:h.path,strength:h.strength,reasons:h.reasons})));}
 if(process.env.AMPLEFILE_SEARCH_TIMING_RECEIPT) for(let round=0;round<3;round++) for(let i=0;i<queries.length;i++){const id=(i*17+round*7)%queries.length;const at=process.hrtime.bigint();await recallConnectedFolder(root,queries[id].query,{limit:10,embedder});timings.push({round,id,us:Number(process.hrtime.bigint()-at)/1000});}
 await globalThis.index?.close();await embedder.close?.();console.log(JSON.stringify({results,timings,node:process.version}));
 "#]).arg(&modules).arg(&root).arg(&folder.id).arg(&source).arg(write.to_string()).env("AMPLEFILE_STATE_DIR",&state).env("HOME",temp.path()).output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(serde_json::from_slice(&out.stdout)?)
    };
    let mut profiles = Vec::new();
    let mut timing_profiles = Vec::new();
    let timing_path = std::env::var_os("AMPLEFILE_SEARCH_TIMING_RECEIPT");
    let mut compare = |phase: &str, expected: &Value| -> io::Result<()> {
        let mut per_query = Vec::new();
        let mut top1 = 0;
        let mut exact = 0;
        let mut answerable = 0;
        let mut relevant3 = 0;
        let mut overlap = 0;
        let mut total = 0;
        for (q, old) in corpus["queries"]
            .as_array()
            .unwrap()
            .iter()
            .zip(expected["results"].as_array().unwrap())
        {
            let response = smart_search(&state, &folder, q["query"].as_str().unwrap(), 10)?;
            let native: Vec<_> = response
                .hits
                .iter()
                .map(|h| {
                    serde_json::json!({
                        "path": h.path,
                        "strength": h.strength,
                        "reasons": h.reasons
                    })
                })
                .collect();
            let hits: Vec<_> = response
                .hits
                .iter()
                .filter_map(|h| h.path.clone())
                .collect();
            let was: Vec<_> = old
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| v["path"].as_str())
                .collect();
            per_query.push(serde_json::json!({
                "query": q["query"],
                "kind": q["kind"],
                "relevant": q["relevant"],
                "release": old,
                "rust": native
            }));
            if std::env::var_os("AMPLEFILE_INDEX_MODEL").is_some() {
                assert_eq!(
                    response.coverage["ranking"],
                    "hybrid",
                    "{phase}, query #{}: {}",
                    per_query.len(),
                    response.coverage
                );
                let relevant = q["relevant"].as_array().unwrap();
                if relevant.is_empty() {
                    assert_eq!(
                        response.hits.iter().any(|h| h.strength == "strong"),
                        q["knownStrong"] == true,
                        "{}",
                        q["query"]
                    )
                }
                for v in relevant {
                    if !q["mayBeWeak"]
                        .as_array()
                        .is_some_and(|exceptions| exceptions.contains(v))
                    {
                        assert!(hits.iter().any(|p| v == p), "{} missing {v}", q["query"])
                    }
                }
            }
            top1 += usize::from(hits.first().map(String::as_str) == was.first().copied());
            exact += usize::from(hits == was);
            overlap += hits.iter().filter(|s| was.contains(&s.as_str())).count();
            total += was.len();
            let relevant = q["relevant"].as_array().unwrap();
            if !relevant.is_empty() {
                answerable += 1;
                relevant3 +=
                    usize::from(hits.iter().take(3).any(|s| relevant.iter().any(|v| v == s)));
            }
        }
        if timing_path.is_some() {
            assert!(
                !std::hint::black_box(cfg!(debug_assertions)),
                "Use cargo test --release for timings."
            );
            let qs = corpus["queries"].as_array().unwrap();
            let mut raw = Vec::new();
            for round in 0..3 {
                for i in 0..qs.len() {
                    let id = (i * 17 + round * 7) % qs.len();
                    let start = std::time::Instant::now();
                    let result =
                        smart_search(&state, &folder, qs[id]["query"].as_str().unwrap(), 10)?;
                    let us = start.elapsed().as_secs_f64() * 1e6;
                    std::hint::black_box(result);
                    raw.push(serde_json::json!({"round":round,"id":id,"us":us}));
                }
            }
            timing_profiles.push(serde_json::json!({
                "phase": phase,
                "release": expected["timings"],
                "rust": raw,
                "node": expected["node"]
            }));
        }
        eprintln!(
            "{phase}: release top-result agreement {top1}/64, identical lists {exact}/64, hit overlap {overlap}/{total}, relevant in top three {relevant3}/{answerable}"
        );
        profiles.push(serde_json::json!({
            "phase": phase,
            "top1Agreement": top1,
            "identicalOrderedLists": exact,
            "hitOverlap": overlap,
            "releaseHits": total,
            "relevantTop3": relevant3,
            "answerable": answerable,
            "queries": per_query
        }));
        if std::env::var_os("AMPLEFILE_INDEX_MODEL").is_some() {
            assert!(relevant3 == answerable && top1 >= 63 && overlap * 100 >= 98 * total);
        } else {
            assert!(top1 >= 60 && overlap * 100 >= 95 * total);
        }
        Ok(())
    };
    let from_release = reference(true)?;
    compare("release-produced index", &from_release)?;
    refresh_smart_search(&state, &folder)?;
    compare("incrementally refreshed release index", &reference(false)?)?;
    let other = temp.path().join("native");
    fs::create_dir(&other)?;
    let db = state.join("state/connected-folders");
    let dbdir = fs::read_dir(&db)?.next().unwrap()?.path().join("index");
    fs::rename(&dbdir, other.join("release-index"))?;
    refresh_smart_search(&state, &folder)?;
    compare("Rust-produced index", &reference(false)?)?;
    if let Some(output) = std::env::var_os("AMPLEFILE_SEARCH_RECEIPT") {
        use sha2::{Digest, Sha256};
        fn digest(p: &Path) -> io::Result<String> {
            let mut f = fs::File::open(p)?;
            let mut sha = Sha256::new();
            io::copy(&mut f, &mut sha)?;
            Ok(format!("{:x}", sha.finalize()))
        }
        let mut hashes = serde_json::Map::new();
        for (name, path) in [
            ("relevance.json", Path::new(&source).to_owned()),
            (
                "release-recall.js",
                Path::new(&modules).join("index/recall.js"),
            ),
            (
                "release-store.js",
                Path::new(&modules).join("index/store.js"),
            ),
        ] {
            hashes.insert(name.into(), digest(&path)?.into());
        }
        // Bind the native hashes to the sources compiled into this benchmark.
        const INPUTS: &[(&str, &[u8])] = &[
            (
                "native-rank.rs",
                include_bytes!("../src/checkpoint/smart_search/rank.rs"),
            ),
            (
                "native-index_sync.rs",
                include_bytes!("../src/checkpoint/smart_search/sync.rs"),
            ),
            (
                "native-semantic.rs",
                include_bytes!("../src/checkpoint/smart_search/semantic.rs"),
            ),
        ];
        for &(name, content) in INPUTS {
            hashes.insert(name.into(), format!("{:x}", Sha256::digest(content)).into());
        }
        for (key, var) in [
            ("Granite.gguf", "AMPLEFILE_INDEX_MODEL"),
            ("native-index-worker", "AMPLEFILE_INDEX_WORKER"),
        ] {
            if let Some(p) = std::env::var_os(var) {
                hashes.insert(key.into(), digest(Path::new(&p))?.into());
            }
        }
        let mut f = fs::File::create(output)?;
        serde_json::to_writer(
            &mut f,
            &serde_json::json!({
                "schemaVersion": 1,
                "platform": std::env::consts::OS,
                "architecture": std::env::consts::ARCH,
                "documents": corpus["documents"].as_object().unwrap().len(),
                "hashes": hashes,
                "profiles": profiles
            }),
        )?;
        std::io::Write::write_all(&mut f, b"\n")?;
    }
    if let Some(output) = timing_path {
        use sha2::{Digest, Sha256};
        let mut source_hash = Sha256::new();
        io::copy(&mut fs::File::open(&source)?, &mut source_hash)?;
        let mut binary_hash = Sha256::new();
        io::copy(
            &mut fs::File::open(std::env::current_exe()?)?,
            &mut binary_hash,
        )?;
        let model = if std::env::var_os("AMPLEFILE_INDEX_MODEL").is_some() {
            "hybrid"
        } else {
            "lexical"
        };
        let f = fs::File::create(output)?;
        serde_json::to_writer(
            f,
            &serde_json::json!({
                "schemaVersion": 1,
                "ranking": model,
                "platform": std::env::consts::OS,
                "architecture": std::env::consts::ARCH,
                "rustBuild": "release",
                "timing": "warm full query, microseconds, 3 permutations after 64 untimed queries",
                "queries": 64,
                "documents": 30,
                "relevanceSha256": format!("{:x}",source_hash.finalize()),
                "rustTestBinarySha256": format!("{:x}",binary_hash.finalize()),
                "profiles": timing_profiles
            }),
        )?;
    }
    assert!(Path::new(&dbdir).join("index.sqlite").exists());
    Ok(())
}

#[test]
fn scoped_types_and_paths_are_applied_before_ranking_and_everywhere_groups_follow_strength()
-> io::Result<()> {
    use amplefile_core::{
        RecallOptions, list_recents, smart_search_everywhere, smart_search_scoped,
    };
    let tmp = tempfile::tempdir()?;
    let state = tmp.path().join("state");
    let mut folders = Vec::new();
    for name in ["one", "two", "off"] {
        let root = tmp.path().join(name);
        fs::create_dir(&root)?;
        let f = Registry::connect(&state, &root)?;
        if name != "off" {
            fs::create_dir(root.join("work"))?;
            fs::write(root.join("work/book.txt"), "File study material")?;
            fs::write(root.join("unrelated.txt"), "study material")?;
            append_chat_message_pinned(
                &root,
                &f.id,
                "chat-1",
                &ChatMessage::turn("1".into(), "user", "study material from a Chat".into(), 1),
            )?;
            set_smart_search_enabled(&state, &f, true)?;
            refresh_smart_search(&state, &f)?;
        }
        folders.push(f);
    }
    let opt = RecallOptions {
        path: Some("work".into()),
        limit: 1,
        ..Default::default()
    };
    let scoped = smart_search_scoped(&state, &folders[0], "study material", &opt)?;
    assert_eq!(scoped.hits[0].path.as_deref(), Some("work/book.txt"));
    let across = smart_search_everywhere(
        &state,
        "study material",
        &RecallOptions {
            files: false,
            ..Default::default()
        },
    )?;
    assert_eq!(across.disabled_folders.len(), 1);
    assert_eq!(across.groups.len(), 2);
    assert!(
        across
            .groups
            .iter()
            .all(|g| g.hits.iter().all(|h| h.source == "chat"))
    );
    let standard = tmp.path().join("standard");
    fs::create_dir(&standard)?;
    fs::create_dir(standard.join("sub"))?;
    fs::write(standard.join("top.txt"), "visible")?;
    fs::write(standard.join("sub/deeper.txt"), "invisible")?;
    let names = list_recents(&state, &[standard])?
        .into_iter()
        .map(|e| e.name)
        .collect::<Vec<_>>();
    assert!(names.iter().any(|n| n == "top.txt"));
    assert_eq!(names.iter().filter(|n| *n == "book.txt").count(), 2);
    assert!(
        !names
            .iter()
            .any(|n| n == "deeper.txt" || n == "connected-folder.json")
    );
    Ok(())
}

#[test]
fn enabled_indexes_follow_content_chat_and_registry_changes_across_two_services() -> io::Result<()>
{
    use amplefile_core::SmartSearchService;
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    fs::create_dir(&state)?;
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let service = SmartSearchService::start(&state)?;
    let second = SmartSearchService::start(&state)?;
    let contains = |q: &str| -> bool {
        smart_search(&state, &folder, q, 5).is_ok_and(|r| r.hits.iter().any(|h| h.fresh))
    };
    let wait = |change: &str, predicate: &dyn Fn() -> bool| -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !predicate() {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("Timed out waiting for automatic index update after {change}."),
                ));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    };
    fs::write(root.join("first.txt"), "telescope prototype")?;
    std::thread::sleep(Duration::from_millis(450));
    assert!(
        !state
            .join("state/connected-folders")
            .read_dir()
            .ok()
            .is_some_and(|dirs| dirs.flatten().any(|d| d.path().join("index").exists()))
    );
    set_smart_search_enabled(&state, &folder, true)?;
    wait("enabling Smart Search", &|| contains("telescope"))?;
    let sub = root.join("nested");
    fs::create_dir(&sub)?;
    fs::write(sub.join("draft.txt"), "heliotropic")?;
    wait("adding a nested folder", &|| contains("heliotropic"))?;
    fs::write(sub.join("draft.txt"), "cumulonimbus")?;
    wait("editing a nested file", &|| contains("cumulonimbus"))?;
    append_chat_message_pinned(
        &root,
        &folder.id,
        "chat-watch",
        &ChatMessage::turn("observed".into(), "user", "narwhal".into(), 1700000000000),
    )?;
    wait("appending a Chat message", &|| contains("narwhal"))?;
    let nested = Registry::connect(&state, &sub)?;
    wait("connecting the nested folder", &|| {
        !contains("cumulonimbus")
    })?;
    assert!(!smart_search_status(&state, &nested)?.enabled);
    set_smart_search_enabled(&state, &nested, true)?;
    let child_contains =
        |q: &str| smart_search(&state, &nested, q, 5).is_ok_and(|r| r.hits.iter().any(|h| h.fresh));
    wait("enabling the nested Connected Folder", &|| {
        child_contains("cumulonimbus")
    })?;
    set_smart_search_enabled(&state, &folder, false)?;
    fs::write(root.join("off.txt"), "blackberry")?;
    wait("turning off the parent", &|| {
        smart_search_status(&state, &folder).is_ok_and(|s| !s.enabled)
    })?;
    // Grow the tree after the parent's subscription is removed. No client
    // pokes the service between the write and the automatic refresh.
    let branch = sub.join("deep/first/second");
    fs::create_dir_all(&branch)?;
    fs::write(branch.join("new.txt"), "jacaranda")?;
    wait("writing below a nested Connected Folder", &|| {
        child_contains("jacaranda")
    })?;
    fs::write(branch.join("new.txt"), "laburnum")?;
    wait("editing after the parent is off", &|| {
        child_contains("laburnum")
    })?;
    assert!(!contains("blackberry"));
    service.shutdown();
    second.shutdown();
    Ok(())
}

#[test]
fn master_switch_erases_caches_resumes_interrupted_erase_and_preserves_folder_choices()
-> io::Result<()> {
    use amplefile_core::{
        SmartSearchMode, SmartSearchService, configure_smart_search, set_smart_search_master,
        smart_search_master_enabled, smart_search_status,
    };
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let p = temp.path().join("plans");
    fs::create_dir(&p)?;
    let folder = Registry::connect(&state, &p)?;
    fs::write(p.join("day.md"), "southern sunflower")?;
    assert!(smart_search_master_enabled(&state)?);
    configure_smart_search(&state, &folder, Some(SmartSearchMode::On), Some(false))?;
    refresh_smart_search(&state, &folder)?;
    let original = fs::read(state.join("smart-search.json"))?;
    let all = state.join("state/connected-folders");
    let key = fs::read_dir(&all)?.next().unwrap()?.path();
    assert!(key.join("index/index.sqlite").is_file());
    // The UI offers Pause while a real indexing pass owns this folder's lease.
    let pass = fs::File::open(key.join("index-refresh.lock"))?;
    pass.lock()?;
    assert!(smart_search_status(&state, &folder)?.indexing_now);
    assert_eq!(
        smart_search(&state, &folder, "sunflower", 5)?.coverage["running"],
        true
    );
    assert_eq!(
        amplefile_core::smart_search_everywhere(&state, "sunflower", &Default::default())?.coverage
            ["running"],
        true
    );
    drop(pass);
    assert!(!smart_search_status(&state, &folder)?.indexing_now);
    for record in [
        state.join("state/amplefile-agent"),
        all.join("disconnected"),
    ] {
        fs::create_dir_all(record.join("index"))?;
        fs::write(record.join("index/index.sqlite-wal"), b"stale")?;
        fs::write(record.join("important"), b"retain")?;
    }
    let outside = temp.path().join("external");
    fs::write(&outside, "keep")?;
    std::os::unix::fs::symlink(&outside, all.join("disconnected/index/index.sqlite"))?;
    let service = SmartSearchService::start(&state)?;
    assert!(!set_smart_search_master(&state, false)?);
    assert!(state.join("search-index-off").is_file());
    service.wake();
    assert!(!key.join("index/index.sqlite").exists());
    assert!(!all.join("disconnected/index").exists());
    assert_eq!(fs::read(&outside)?, b"keep");
    assert_eq!(
        fs::read(state.join("state/amplefile-agent/important"))?,
        b"retain"
    );
    assert_eq!(fs::read(state.join("smart-search.json"))?, original);
    assert_eq!(
        smart_search(&state, &folder, "sunflower", 5)?.coverage["disabledReason"],
        "Smart Search is turned off in Settings → Search."
    );
    assert!(refresh_smart_search(&state, &folder).is_err());
    service.shutdown();
    fs::create_dir_all(key.join("index"))?;
    fs::write(key.join("index/index.sqlite-shm"), "incomplete erase")?;
    SmartSearchService::start(&state)?.shutdown();
    assert!(!key.join("index").exists());
    assert!(set_smart_search_master(&state, true)?);
    let st = smart_search_status(&state, &folder)?;
    assert!(st.enabled && st.master_enabled && !st.pictures);
    refresh_smart_search(&state, &folder)?;
    assert_eq!(
        smart_search(&state, &folder, "sunflower", 5)?.hits[0]
            .path
            .as_deref(),
        Some("day.md")
    );
    let st = configure_smart_search(&state, &folder, Some(SmartSearchMode::Paused), None)?;
    assert!(st.enabled && st.mode == "paused");
    assert!(refresh_smart_search(&state, &folder).is_err());
    assert_eq!(smart_search(&state, &folder, "sunflower", 5)?.hits.len(), 1);
    Ok(())
}

#[test]
fn related_files_use_source_content_and_only_live_unique_files_in_scope() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("workshop");
    fs::create_dir_all(root.join("Archive"))?;
    let folder = Registry::connect(&state, &root)?;
    let source = "Tamarack watershed restoration. Tamarack seedlings stabilize riparian terraces.";
    let match_text =
        "The archive records tamarack seedlings, watershed restoration, and riparian terraces.";
    fs::write(root.join("meeting.txt"), source)?;
    fs::write(root.join("identical.txt"), source)?;
    fs::write(root.join("Archive/2022.txt"), match_text)?;
    fs::write(root.join("Archive/copy.txt"), match_text)?;
    fs::write(
        root.join("unrelated.txt"),
        "Budget payroll mileage invoice.",
    )?;
    fs::create_dir(root.join("Generated"))?;
    for name in ["obsolete.txt", "Generated/ignored.txt", "unreadable.txt"] {
        fs::write(
            root.join(name),
            format!("Tamarack watershed survey of riparian terraces. {name}"),
        )?;
    }
    let other = temp.path().join("outside.txt");
    fs::write(&other, match_text)?;
    symlink(&other, root.join("link.txt"))?;
    fs::create_dir(root.join("Nested"))?;
    Registry::connect(&state, &root.join("Nested"))?;
    fs::write(
        root.join("Nested/private.txt"),
        "Tamarack seedlings and riparian watershed",
    )?;
    set_smart_search_enabled(&state, &folder, true)?;
    refresh_smart_search(&state, &folder)?;
    fs::write(
        root.join("obsolete.txt"),
        "This file is now a grocery list.",
    )?;
    fs::write(root.join(".gitignore"), "Generated/\n")?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(
        root.join("unreadable.txt"),
        fs::Permissions::from_mode(0o000),
    )?;
    let hits = amplefile_core::related_files(&state, &folder, Path::new("meeting.txt"), 5)?;
    assert!(hits.iter().all(|h| h.fresh && h.source == "file"));
    if std::env::var_os("AMPLEFILE_VERIFY_RELATED_VECTORS").is_some() {
        assert!(
            hits.iter().any(
                |h| h.path.as_ref().is_some_and(|p| p.starts_with("Archive/"))
                    && h.reasons.contains(&"semantic")
                    && h.cosine.is_some()
            ),
            "expected a calibrated source-vector hit"
        );
    }
    assert_eq!(
        hits.iter()
            .filter(|h| h.path.as_deref().is_some_and(|p| p.starts_with("Archive/")))
            .count(),
        1
    );
    for name in [
        "meeting.txt",
        "identical.txt",
        "obsolete.txt",
        "Generated/ignored.txt",
        "link.txt",
        "Nested/private.txt",
    ] {
        assert!(
            hits.iter().all(|h| h.path.as_deref() != Some(name)),
            "unexpected hit {name}"
        );
    }
    if fs::File::open(root.join("unreadable.txt")).is_err() {
        assert!(
            hits.iter()
                .all(|h| h.path.as_deref() != Some("unreadable.txt"))
        );
    }
    for name in [
        "obsolete.txt",
        "Generated/ignored.txt",
        "link.txt",
        "Nested/private.txt",
    ] {
        assert!(amplefile_core::related_files(&state, &folder, Path::new(name), 5)?.is_empty());
    }
    assert!(amplefile_core::related_files(&state, &folder, &other, 5).is_err());
    assert!(
        amplefile_core::related_files(&state, &folder, Path::new("../outside.txt"), 5).is_err()
    );
    set_smart_search_enabled(&state, &folder, false)?;
    assert!(
        amplefile_core::related_files(&state, &folder, Path::new("meeting.txt"), 5)?.is_empty()
    );
    Ok(())
}

#[test]
fn oversized_and_linked_gitignore_hide_only_their_own_index_subtrees() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("workshop");
    for dir in ["oversized", "linked", "visible"] {
        fs::create_dir_all(root.join(dir))?;
        fs::write(root.join(dir).join("note.txt"), format!("quasar {dir}"))?;
    }
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    refresh_smart_search(&state, &folder)?;
    assert_eq!(smart_search(&state, &folder, "quasar", 10)?.hits.len(), 3);

    let outside = temp.path().join("outside-ignore");
    fs::write(&outside, "*.log\n")?;
    symlink(&outside, root.join("linked/.gitignore"))?;
    let big = root.join("oversized/.gitignore");
    fs::write(&big, "# Invalid index policy.\n".repeat(90_000))?;
    let before = smart_search(&state, &folder, "quasar", 10)?;
    assert_eq!(before.hits[0].path.as_deref(), Some("visible/note.txt"));
    assert_eq!(
        before.hits.len(),
        1,
        "live recall kept an unverified subtree"
    );

    refresh_smart_search(&state, &folder)?;
    let after = smart_search(&state, &folder, "quasar", 10)?;
    assert_eq!(after.coverage["walk"]["complete"], false);
    assert_eq!(after.hits.len(), 1);
    assert_eq!(after.hits[0].path.as_deref(), Some("visible/note.txt"));

    fs::remove_file(big)?;
    fs::remove_file(root.join("linked/.gitignore"))?;
    refresh_smart_search(&state, &folder)?;
    let repaired = smart_search(&state, &folder, "quasar", 10)?;
    assert_eq!(repaired.coverage["walk"]["complete"], true);
    assert_eq!(repaired.hits.len(), 3);
    Ok(())
}

#[test]
fn smart_search_indexes_gitignored_files_but_skips_gitignored_directories() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("workshop");
    fs::create_dir_all(root.join("generated"))?;
    fs::write(root.join(".gitignore"), "*.txt\ngenerated/\n")?;
    fs::write(root.join("personal.txt"), "Quasar calibration worksheet")?;
    fs::write(
        root.join("generated/generated.txt"),
        "Quasar telescope firmware",
    )?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    refresh_smart_search(&state, &folder)?;
    let report = smart_search(&state, &folder, "quasar", 10)?;
    let paths: Vec<_> = report
        .hits
        .iter()
        .filter_map(|hit| hit.path.as_deref())
        .collect();
    assert_eq!(paths, ["personal.txt"]);
    Ok(())
}

#[test]
fn old_or_unversioned_preferences_do_not_opt_in_a_folder() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("Project");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(root.join("notes.txt"), "private text")?;
    let path = state.join("smart-search.json");
    for raw in [
        serde_json::json!({&folder.id:{"mode":"on"}}),
        serde_json::json!({"version":1,"folders":{&folder.id:{"mode":"on"}}}),
        serde_json::json!({"version":3,"folders":{&folder.id:{"mode":"on"}}}),
    ] {
        fs::write(&path, serde_json::to_vec(&raw)?)?;
        assert!(!smart_search_status(&state, &folder)?.enabled);
        assert!(refresh_smart_search(&state, &folder).is_err());
    }
    Ok(())
}

#[test]
fn ranked_markdown_locations_name_the_enclosing_headings() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("Project");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(
        root.join("notes.md"),
        "# Habitat\n\n## Wetlands\n\n```text\n# This is code\n```\nSedges grow here.\n\n## Forest\n\nMaples grow here.",
    )?;
    set_smart_search_enabled(&state, &folder, true)?;
    refresh_smart_search(&state, &folder)?;
    for (query, section) in [("sedges", "Wetlands"), ("maples", "Forest")] {
        let matches = smart_search(&state, &folder, query, 3)?;
        assert_eq!(
            matches.hits[0].location["headings"],
            serde_json::json!(["Habitat", section])
        );
    }
    Ok(())
}

#[test]
fn large_exports_search_the_prefix_but_keep_distinct_full_file_digests() -> io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("Project");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    for (name, suffix) in [("a.jsonl", "unseen zebra"), ("b.ndjson", "unseen camel")] {
        let mut export = fs::File::create(root.join(name))?;
        export.write_all(b"{\"note\":\"telescope observation\"}\n")?;
        let pad = b" ".repeat(64 * 1024);
        for _ in 0..160 {
            export.write_all(&pad)?;
        }
        export.seek(SeekFrom::End(0))?;
        export.write_all(suffix.as_bytes())?;
    }
    set_smart_search_enabled(&state, &folder, true)?;
    refresh_smart_search(&state, &folder)?;
    let prefix = smart_search(&state, &folder, "telescope", 5)?;
    assert_eq!(prefix.hits.len(), 2, "{:?}", prefix.hits);
    assert_ne!(prefix.hits[0].sha256, prefix.hits[1].sha256);
    assert_eq!(prefix.coverage["partlyIndexed"], 2);
    assert!(smart_search(&state, &folder, "zebra", 5)?.hits.is_empty());
    Ok(())
}

#[test]
fn chat_index_reuses_bounded_prefixes_and_reports_partial_coverage() -> io::Result<()> {
    use std::io::Write;
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("Project");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let logs = root.join(".amplefile/conversations");
    fs::create_dir(&logs)?;
    let write = |file: &mut fs::File, id, text: String| -> io::Result<()> {
        serde_json::to_writer(
            &mut *file,
            &ChatMessage::turn(format!("msg-{id}"), "user", text, 5000),
        )?;
        writeln!(file)
    };
    let mut transcript = fs::File::create(logs.join("large.jsonl"))?;
    write(&mut transcript, 1, "An early porcupine observation".into())?;
    write(
        &mut transcript,
        2,
        format!("skipped pneumonic {}", "a".repeat(512 * 1024)),
    )?;
    write(&mut transcript, 3, "Another visible parakeet report".into())?;
    let line = "pad ".repeat(16 * 1024);
    for id in 4..314 {
        write(&mut transcript, id, line.clone())?;
    }
    write(
        &mut transcript,
        315,
        "Unavailable periwinkle after the byte bound".into(),
    )?;
    let mut many = fs::File::create(logs.join("many.jsonl"))?;
    for id in 0..5_000 {
        write(&mut many, id, "enumerated message".into())?;
    }
    write(
        &mut many,
        5_000,
        "Unavailable wolverine after the message bound".into(),
    )?;
    set_smart_search_enabled(&state, &folder, true)?;
    for _ in 0..2 {
        refresh_smart_search(&state, &folder)?;
        let first = smart_search(&state, &folder, "porcupine", 5)?;
        assert_eq!(first.hits[0].conversation_id.as_deref(), Some("large"));
        assert_eq!(first.coverage["chatsComplete"], false);
        assert_eq!(smart_search(&state, &folder, "parakeet", 5)?.hits.len(), 1);
        for excluded in ["pneumonic", "periwinkle", "wolverine"] {
            assert!(
                smart_search(&state, &folder, excluded, 5)?.hits.is_empty(),
                "{excluded}"
            );
        }
    }
    Ok(())
}

#[test]
fn released_ignore_rules_control_live_and_ranked_results_up_to_the_500_rule_limit() -> io::Result<()>
{
    use amplefile_core::{SearchOptions, search_files};

    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("work");
    fs::create_dir_all(root.join("nested/build"))?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    fs::write(root.join("last.txt"), "albatross retained")?;
    amplefile_core::save_checkpoint(&state, &folder, None)?;
    let folder_state = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .expect("Connected Folder state")?
        .path();
    let mut patterns = vec!["/build".to_owned(), "a[1].txt".to_owned()];
    patterns.extend((0..498).map(|i| format!("never-{i}")));
    patterns.push("last.txt".into());
    fs::write(
        folder_state.join("ignore.json"),
        serde_json::to_vec(&serde_json::json!({"version": 1, "patterns": patterns}))?,
    )?;
    for (name, text) in [
        ("nested/build/generated.txt", "albatross generated"),
        ("a[1].txt", "albatross bracket"),
        ("a1.txt", "albatross note"),
        ("last.txt", "albatross retained"),
    ] {
        fs::write(root.join(name), text)?;
    }

    let page = search_files(&state, &folder, "albatross", &SearchOptions::default())?;
    let mut paths: Vec<_> = page.files.iter().map(|row| row.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(paths, ["a1.txt", "last.txt"]);

    refresh_smart_search(&state, &folder)?;
    let recall = smart_search(&state, &folder, "albatross", 10)?;
    let mut paths: Vec<_> = recall
        .hits
        .iter()
        .filter_map(|hit| hit.path.as_deref())
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, ["a1.txt", "last.txt"]);
    Ok(())
}

#[test]
fn agent_index_tracks_chat_changes_and_excludes_the_live_request_before_ranking() -> io::Result<()>
{
    use amplefile_core::{
        ChatExclusion, SmartSearchService, append_agent_chat_message, delete_agent_chat,
        smart_search_agent_chats,
    };
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    fs::create_dir(&state)?;
    let indexer = SmartSearchService::start_with_power(&state, || false)?;
    let add = |chat, id: &str, text: &str, after| {
        append_agent_chat_message(
            &state,
            chat,
            &ChatMessage::turn(
                id.into(),
                "user",
                text.into(),
                if after {
                    1_800_000_000_000
                } else {
                    1_700_000_000_000
                },
            ),
        )
    };
    add(
        "Earlier",
        "archived",
        "The iridescent kingfisher appeared",
        false,
    )?;
    add(
        "Current",
        "past",
        "An iridescent dragonfly flew overhead",
        false,
    )?;
    add(
        "Current",
        "current",
        "Is an iridescent moth nocturnal?",
        true,
    )?;
    // No Connected Folder is opted in. The first Agent recall builds the
    // separate Chat cache when global Smart Search is enabled.
    let first = smart_search_agent_chats(&state, "iridescent", 10, None)?;
    assert_eq!(first.coverage["chatMessages"], 3);
    assert_eq!(first.hits.len(), 3);

    let worker = temp.path().join("Studio");
    fs::create_dir(&worker)?;
    let folder = Registry::connect(&state, &worker)?;
    set_smart_search_enabled(&state, &folder, true)?;
    append_chat_message_pinned(
        &worker,
        &folder.id,
        "worker-chat",
        &ChatMessage::turn(
            "worker".into(),
            "user",
            "Iridescent starlings".into(),
            1_700_000_000_000,
        ),
    )?;

    refresh_smart_search(&state, &folder)?;
    let all = smart_search_agent_chats(&state, "iridescent", 10, None)?;
    assert_eq!(all.hits.len(), 3);
    assert!(
        all.hits
            .iter()
            .all(|h| h.conversation_id.as_deref() != Some("worker-chat"))
    );
    let search = |from| {
        smart_search_agent_chats(
            &state,
            "iridescent",
            10,
            Some(ChatExclusion {
                conversation_id: "Current",
                from,
            }),
        )
    };
    assert_eq!(
        search(None)?.hits[0].message_id.as_deref(),
        Some("archived")
    );
    let hits = search(Some("2027-01-15T08:00:00.000Z"))?.hits;
    assert_eq!(hits.len(), 2);
    assert!(
        !hits
            .iter()
            .any(|hit| hit.message_id.as_deref() == Some("current"))
    );

    delete_agent_chat(&state, "Earlier", "agent-index-journey")?;
    add(
        "Follow-up",
        "new",
        "An iridescent shell was recovered",
        true,
    )?;
    {
        // Observe the background writer without triggering a recall refresh.
        let db = rusqlite::Connection::open_with_flags(
            state.join("state/amplefile-agent/index/index.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(io::Error::other)?;
        db.busy_timeout(Duration::from_secs(2))
            .map_err(io::Error::other)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let ready: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat_messages WHERE message_id='new')
                     AND NOT EXISTS(SELECT 1 FROM chat_messages WHERE message_id='archived')",
                    [],
                    |row| row.get(0),
                )
                .map_err(io::Error::other)?;
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Agent Chat changes were not indexed"
            );
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    let hits = search(None)?.hits;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].message_id.as_deref(), Some("new"));
    indexer.shutdown();
    amplefile_core::set_smart_search_master(&state, false)?;
    assert!(
        !state
            .join("state/amplefile-agent/index/index.sqlite")
            .exists()
    );
    assert!(search(None)?.hits.is_empty());
    Ok(())
}

#[test]
fn recall_reports_the_actual_files_bound_in_the_index_walk() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("Workshop");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let source = root.join("seed.txt");
    let incoming = temp.path().join("incoming");
    fs::create_dir(&incoming)?;
    fs::write(&source, b"common index fixture")?;
    for number in 0..50_000 {
        fs::hard_link(&source, incoming.join(format!("{number}.txt")))?;
    }
    set_smart_search_enabled(&state, &folder, true)?;
    assert_eq!(refresh_smart_search(&state, &folder)?.files, Some(1));

    // Model a previously indexed tree using the live entry's recorded identity.
    // The test exercises the complete 50,001-file walk without 50,000 fsyncs
    // for duplicate content that the normal second pass already has.
    let folder_state = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .expect("Connected Folder state")?
        .path();
    let index = rusqlite::Connection::open(folder_state.join("index/index.sqlite"))
        .map_err(io::Error::other)?;
    index.execute_batch(
        "WITH RECURSIVE paths(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM paths WHERE i < 49999)
         INSERT INTO files(path,size,mtime_ms,identity,sha256,status,indexed_at,reader_version)
         SELECT 'incoming/' || i || '.txt',size,mtime_ms,identity,sha256,status,indexed_at,reader_version
         FROM paths JOIN files ON files.path='seed.txt';",
    ).map_err(io::Error::other)?;
    drop(index);
    fs::rename(&incoming, root.join("incoming"))?;
    refresh_smart_search(&state, &folder)?;
    let result = smart_search(&state, &folder, "fixture", 1)?;
    assert_eq!(result.coverage["walk"]["stoppedBy"], "files");
    assert_eq!(result.coverage["walk"]["complete"], false);
    Ok(())
}
