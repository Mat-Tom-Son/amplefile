use super::query::SearchRequest;
use super::*;
use amplefile_core::Registry;

#[test]
fn running_stopped_and_completed_counts_follow_the_path_bar_contract() {
    for (count, selected, running, paused, expected) in [
        (0, false, true, false, "Searching…"),
        (240, false, true, false, "Searching… 240 found"),
        (0, false, false, true, "Search stopped"),
        (10_000, false, false, true, "10,000+ items"),
        (10_001, false, false, false, "10,001 items"),
        (1, false, false, false, "1 item"),
        (240, true, false, true, "1 of 240+ selected"),
    ] {
        assert_eq!(search_status(count, 0, selected, running, paused), expected);
    }
}

#[test]
fn best_matches_count_as_selectable_results() {
    assert_eq!(search_status(0, 1, false, false, false), "1 result");
    assert_eq!(search_status(0, 5, false, false, false), "5 results");
    assert_eq!(search_status(3, 2, true, false, false), "1 of 5 selected");
    assert_eq!(search_status(3, 2, false, false, true), "5+ results");
}

#[test]
fn a_queued_worker_search_only_dispatches_for_the_original_front_tab_load() {
    for (revision, folder, front, dispatches) in [
        (11, Some("target"), true, true),
        (11, None, true, false),
        (11, Some("other"), true, false),
        (12, Some("target"), true, false),
        (11, Some("target"), false, false),
    ] {
        let request = PendingWorkerSearch {
            revision: 11,
            folder: "target".into(),
            prompt: "Find this for me".into(),
        };
        assert_eq!(
            request.into_prompt(revision, folder, front).as_deref(),
            dispatches.then_some("Find this for me")
        );
    }
}

#[test]
fn stop_keeps_published_best_matches_and_rejects_a_late_ranked_reply() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let mut work = SearchWork::default();
    let mut begin_ranking = |name| -> io::Result<String> {
        let path = fixture.path().join(name);
        std::fs::create_dir(&path)?;
        let folder = Registry::connect(&state, &path)?;
        let id = folder.id.clone();
        work.rankings.insert(
            id.clone(),
            Ranking {
                folder,
                within: None,
                work: Some(Task::ready(())),
                complete: false,
            },
        );
        Ok(id)
    };
    let first = begin_ranking("First")?;
    let second = begin_ranking("Second")?;
    let hit = |id, title: &str, score| Hit {
        id,
        target: HitTarget::File(title.into()),
        title: title.into(),
        detail: "Query match".into(),
        folder: None,
        rank: Some(RankedMatch {
            strong: true,
            fresh: true,
            score,
            location: None,
            excerpt: "Query match".into(),
        }),
    };
    let before_stop = work.generation;
    assert!(work.accept_ranking(before_stop, &first, Ok(vec![hit(1, "Already shown", 2.)])));

    work.stop();
    assert!(work.rankings[&first].complete);
    assert!(!work.rankings[&second].complete);
    assert!(work.rankings[&second].work.is_none());
    assert!(!work.accept_ranking(before_stop, &second, Ok(vec![hit(2, "Late", 9.)])));
    assert_eq!(
        work.ranked.iter().map(|hit| hit.id).collect::<Vec<_>>(),
        [1]
    );

    work.rankings.get_mut(&second).unwrap().work = Some(Task::ready(()));
    assert!(!work.accept_ranking(before_stop, &second, Ok(vec![hit(2, "Late", 9.)])));
    assert!(work.accept_ranking(work.generation, &second, Ok(vec![hit(3, "Resumed", 3.)])));
    assert_eq!(
        work.ranked.iter().map(|hit| hit.id).collect::<Vec<_>>(),
        [3, 1]
    );
    Ok(())
}

#[test]
fn names_promote_matching_text_rows_without_losing_selection() {
    let hit = |id, path: &str, detail: &str| Hit {
        id,
        target: HitTarget::File(path.into()),
        title: path.into(),
        detail: detail.into(),
        folder: None,
        rank: None,
    };
    let mut results = OrdinaryResults::default();
    results.append_names([hit(1, "First.txt", "Name")].into_iter());
    results.append_texts(
        [
            hit(2, "Later.txt", "line 1"),
            hit(3, "Later.txt", "line 2"),
            hit(4, "Text only.txt", "line 1"),
        ]
        .into_iter(),
    );
    results.append_names([hit(5, "Later.txt", "Name")].into_iter());
    results.append_texts([hit(6, "First.txt", "line 3")].into_iter());
    assert_eq!(results.len(), 3);
    assert_eq!(
        (results.hit(0).id, results.hit(0).detail.as_str()),
        (1, "Name")
    );
    assert_eq!(
        (results.hit(1).id, results.hit(1).detail.as_str()),
        (2, "Name")
    );
    assert_eq!(
        (results.hit(2).id, results.hit(2).detail.as_str()),
        (4, "line 1")
    );
}

#[test]
fn ordinary_search_excludes_chat_only_matches() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("Folder");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    amplefile_core::append_chat_message_pinned(
        &root,
        &folder.id,
        "conversation-needle",
        &amplefile_core::ChatMessage {
            id: "message-needle".into(),
            role: "user".into(),
            content: "Needle appears only in this Chat.".into(),
            created_at: "2026-12-01T19:44:50Z".into(),
            kind: None,
            details: Default::default(),
        },
    )?;
    let all = amplefile_core::search_connected_folder(
        &state,
        &folder,
        "needle",
        &SearchOptions::default(),
        true,
        true,
    )?;
    assert_eq!(all.chats.len(), 1);
    let request = SearchRequest {
        target: SearchTarget::Connected {
            folder,
            within: None,
        },
        cursor: None,
    };
    let ordinary = request.read(&state, "needle", false, RESULTS_PER_RUN)?;
    assert!(ordinary.chats.is_empty() && ordinary.names.is_empty() && ordinary.files.is_empty());
    Ok(())
}

#[test]
fn all_connected_folders_reaches_other_roots_and_outside_the_current_subfolder() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let alpha = fixture.path().join("Alpha");
    let beta = fixture.path().join("Beta");
    let here = alpha.join("Inside");
    std::fs::create_dir_all(&here)?;
    std::fs::create_dir(&beta)?;
    std::fs::write(here.join("needle-here.txt"), "")?;
    std::fs::write(alpha.join("needle-above.txt"), "")?;
    std::fs::write(beta.join("needle-elsewhere.txt"), "")?;
    Registry::connect(&state, &alpha)?;
    Registry::connect(&state, &beta)?;

    let registry = Registry::load(&state)?;
    let names = |scope| {
        let mut paths = BTreeSet::new();
        for request in
            SearchTarget::for_scope(scope, &here, registry.context(&here), registry.folders())
        {
            for hit in request
                .read(&state, "needle", false, RESULTS_PER_RUN)?
                .names
            {
                paths.insert(request.target.root().join(hit.path));
            }
        }
        Ok::<_, io::Error>(paths)
    };
    assert_eq!(names(Scope::Here)?, [here.join("needle-here.txt")].into());
    assert_eq!(
        names(Scope::AllConnectedFolders)?,
        [
            here.join("needle-here.txt"),
            alpha.join("needle-above.txt"),
            beta.join("needle-elsewhere.txt")
        ]
        .into(),
    );
    Ok(())
}

#[test]
fn unavailable_folder_leaves_other_matches_visible_and_marks_search_incomplete() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let missing = fixture.path().join("Missing");
    let ready = fixture.path().join("Ready");
    std::fs::create_dir(&missing)?;
    std::fs::create_dir(&ready)?;
    let missing_folder = Registry::connect(&state, &missing)?;
    let ready_folder = Registry::connect(&state, &ready)?;
    std::fs::write(ready.join("needle.txt"), "")?;
    std::fs::rename(&missing, fixture.path().join("Disconnected"))?;
    let scope = Scope::AllConnectedFolders;
    let mut pages = Pages {
        pending: SearchTarget::for_scope(
            scope,
            fixture.path(),
            None,
            &[missing_folder, ready_folder],
        ),
        ..Default::default()
    };
    let mut matches = Vec::new();
    while let Some(request) = pages.pending.front() {
        let result = request.read(&state, "needle", false, RESULTS_PER_RUN);
        if let Some((target, page)) = pages.finish(result, scope) {
            matches.extend(
                page.names
                    .into_iter()
                    .map(|hit| target.root().join(hit.path)),
            );
        }
    }
    assert_eq!(matches, [ready.join("needle.txt")]);
    assert!(pages.partial);
    assert!(pages.error.is_none());
    Ok(())
}
