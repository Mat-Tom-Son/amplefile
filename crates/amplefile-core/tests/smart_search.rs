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
    assert!(
        smart_search(&state, &folder, "vaccination", 10)?
            .hits
            .is_empty()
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
 const queries=JSON.parse(await fs.readFile(corpus)).queries; const results=[];
 for(const {query} of queries){let r=await recallConnectedFolder(root,query,{limit:10,embedder});results.push(r.hits.map(h=>({path:h.path,strength:h.strength,reasons:h.reasons})));}
 await globalThis.index?.close();await embedder.close?.();console.log(JSON.stringify(results));
 "#]).arg(&modules).arg(&root).arg(&folder.id).arg(&source).arg(write.to_string()).env("AMPLEFILE_STATE_DIR",&state).env("HOME",temp.path()).output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(serde_json::from_slice(&out.stdout)?)
    };
    let mut profiles = Vec::new();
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
            .zip(expected.as_array().unwrap())
        {
            let response = smart_search(&state, &folder, q["query"].as_str().unwrap(), 10)?;
            let native:Vec<_>=response.hits.iter().map(|h|serde_json::json!({"path":h.path,"strength":h.strength,"reasons":h.reasons})).collect();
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
            per_query.push(serde_json::json!({"query":q["query"],"kind":q["kind"],"relevant":q["relevant"],"release":old,"rust":native}));
            if std::env::var_os("AMPLEFILE_INDEX_MODEL").is_some() {
                assert_eq!(response.coverage["ranking"], "hybrid");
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
        eprintln!(
            "{phase}: release top-result agreement {top1}/64, identical lists {exact}/64, hit overlap {overlap}/{total}, relevant in top three {relevant3}/{answerable}"
        );
        profiles.push(serde_json::json!({"phase":phase,"top1Agreement":top1,"identicalOrderedLists":exact,"hitOverlap":overlap,"releaseHits":total,"relevantTop3":relevant3,"answerable":answerable,"queries":per_query}));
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
            (
                "native-rank.rs",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("src/rank.rs"),
            ),
            (
                "native-index_sync.rs",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("src/index_sync.rs"),
            ),
            (
                "native-semantic.rs",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("src/semantic.rs"),
            ),
        ] {
            hashes.insert(name.into(), digest(&path)?.into());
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
            &serde_json::json!({"schemaVersion":1,"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"documents":corpus["documents"].as_object().unwrap().len(),"hashes":hashes,"profiles":profiles}),
        )?;
        std::io::Write::write_all(&mut f, b"\n")?;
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
