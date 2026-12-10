use super::*;
mod results;
use amplefile_core::{SearchOptions, SearchPage};
use gpui::{SharedString, Task};
use gpui_component::input::{InputEvent, InputState};
use std::{
    collections::{HashSet, VecDeque},
    io,
    time::Duration,
};

const RESULTS_PER_RUN: usize = 10_000;
const BEST_MATCH_LIMIT: usize = 8;

#[derive(
    Clone, Copy, Debug, Default, Hash, PartialEq, Eq, serde::Deserialize, serde::Serialize,
)]
#[serde(rename_all = "camelCase")]
pub(super) enum Scope {
    #[default]
    Here,
    AllConnectedFolders,
}

#[cfg(test)]
mod tests {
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
            assert_eq!(search_status(count, selected, running, paused), expected);
        }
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
        assert!(
            ordinary.chats.is_empty() && ordinary.names.is_empty() && ordinary.files.is_empty()
        );
        Ok(())
    }

    #[test]
    fn all_connected_folders_reaches_other_roots_and_outside_the_current_subfolder()
    -> io::Result<()> {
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
    fn unavailable_folder_leaves_other_matches_visible_and_marks_search_incomplete()
    -> io::Result<()> {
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
}

impl Scope {
    pub(super) fn label(self, place: &str) -> String {
        match self {
            Self::Here => format!("“{place}”"),
            Self::AllConnectedFolders => "All Connected Folders".into(),
        }
    }
}

#[derive(Clone)]
enum SearchTarget {
    Plain(PathBuf),
    Connected {
        folder: ConnectedFolder,
        within: Option<PathBuf>,
    },
}

impl SearchTarget {
    fn for_scope(
        scope: Scope,
        path: &Path,
        current: Option<&ConnectedFolder>,
        registered: &[ConnectedFolder],
    ) -> VecDeque<SearchRequest> {
        if scope == Scope::AllConnectedFolders && !registered.is_empty() {
            return registered
                .iter()
                .map(|folder| SearchRequest {
                    target: Self::Connected {
                        folder: folder.clone(),
                        within: None,
                    },
                    cursor: None,
                })
                .collect();
        }
        let target = if let Some(folder) = current {
            Self::Connected {
                folder: folder.clone(),
                within: path.strip_prefix(&folder.root).ok().map(Path::to_owned),
            }
        } else {
            Self::Plain(path.to_owned())
        };
        VecDeque::from([SearchRequest {
            target,
            cursor: None,
        }])
    }

    fn root(&self) -> &Path {
        match self {
            Self::Plain(path) => path,
            Self::Connected { folder, .. } => &folder.root,
        }
    }
}

#[derive(Clone)]
struct SearchRequest {
    target: SearchTarget,
    cursor: Option<String>,
}

impl SearchRequest {
    fn read(
        &self,
        state: &Path,
        query: &str,
        hidden: bool,
        remaining: usize,
    ) -> io::Result<SearchPage> {
        let mut options = SearchOptions {
            show_hidden: hidden,
            cursor: self.cursor.clone(),
            ..if matches!(self.target, SearchTarget::Plain(_)) {
                SearchOptions::standard()
            } else {
                SearchOptions::default()
            }
        };
        options.max_matches = options.max_matches.min(remaining);
        match &self.target {
            SearchTarget::Plain(path) => {
                amplefile_core::search_standard_folder(state, path, query, &options)
            }
            SearchTarget::Connected { folder, within } => {
                options.path.clone_from(within);
                amplefile_core::search_connected_folder(state, folder, query, &options, true, false)
            }
        }
    }
}

actions!(
    folder_search,
    [FindFiles, CloseSearch, NextMatch, PreviousMatch, OpenMatch]
);
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum HitTarget {
    File(PathBuf),
    Folder(PathBuf),
    Chat { folder: String, id: String },
}
pub struct Hit {
    id: u64,
    pub target: HitTarget,
    pub title: String,
    pub detail: String,
    pub folder: Option<SharedString>,
    rank: Option<RankedMatch>,
}

struct RankedMatch {
    strong: bool,
    fresh: bool,
    score: f64,
    location: Option<String>,
    excerpt: String,
}
fn next_hit_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

struct ChosenHit {
    id: u64,
    target: HitTarget,
}

#[derive(Default)]
struct OrdinaryResults {
    names: Vec<Hit>,
    texts: Vec<Hit>,
    names_by_path: HashSet<HitTarget>,
    texts_by_path: HashMap<HitTarget, u64>,
}

impl OrdinaryResults {
    fn len(&self) -> usize {
        self.names.len() + self.texts.len()
    }

    fn hit(&self, index: usize) -> &Hit {
        if index < self.names.len() {
            &self.names[index]
        } else {
            &self.texts[index - self.names.len()]
        }
    }

    fn append_names(&mut self, names: impl Iterator<Item = Hit>) {
        let mut promoted = false;
        for mut hit in names {
            if !self.names_by_path.insert(hit.target.clone()) {
                continue;
            }
            if let Some(id) = self.texts_by_path.remove(&hit.target) {
                hit.id = id;
                promoted = true;
            }
            self.names.push(hit);
        }
        if promoted {
            self.texts
                .retain(|hit| self.texts_by_path.contains_key(&hit.target));
        }
    }

    fn append_texts(&mut self, texts: impl Iterator<Item = Hit>) {
        use std::collections::hash_map::Entry;
        for hit in texts {
            if !self.names_by_path.contains(&hit.target)
                && let Entry::Vacant(entry) = self.texts_by_path.entry(hit.target.clone())
            {
                entry.insert(hit.id);
                self.texts.push(hit);
            }
        }
    }
}

pub struct FileSearch {
    pub input: Entity<InputState>,
    pub open: bool,
    pub running: bool,
    pub stopped: bool,
    pub(super) has_query: bool,
    focus_motion: crate::motion::Track,
    ordinary: OrdinaryResults,
    pub(super) scope: Scope,
    pages: Pages,
    chosen: Option<ChosenHit>,
    scroll: gpui::ListState,
    ranked_list_rows: usize,
    results_focus: FocusHandle,
    limited: bool,
    work: SearchWork,
    pending_worker_search: Option<PendingWorkerSearch>,
}

struct PendingWorkerSearch {
    revision: u64,
    folder: String,
    prompt: String,
}

impl PendingWorkerSearch {
    fn into_prompt(self, revision: u64, folder: Option<&str>, front: bool) -> Option<String> {
        (front && self.revision == revision && folder == Some(self.folder.as_str()))
            .then_some(self.prompt)
    }
}

#[derive(Default)]
struct SearchWork {
    generation: u64,
    page: Option<Task<()>>,
    rankings: HashMap<String, Ranking>,
    ranked: Vec<Hit>,
}

impl SearchWork {
    fn stop(&mut self) {
        self.generation += 1;
        self.page = None;
        for ranking in self.rankings.values_mut() {
            ranking.work = None;
        }
    }

    fn clear(&mut self) {
        self.stop();
        self.rankings.clear();
        self.ranked.clear();
    }

    fn accept_ranking(
        &mut self,
        generation: u64,
        folder: &str,
        result: io::Result<Vec<Hit>>,
    ) -> bool {
        if self.generation != generation {
            return false;
        }
        let Some(ranking) = self.rankings.get_mut(folder) else {
            return false;
        };
        if ranking.work.take().is_none() {
            return false;
        }
        ranking.complete = true;
        if let Ok(hits) = result {
            self.ranked.extend(hits);
            self.ranked.sort_by(|a, b| {
                let (a_strong, a_score) = a
                    .rank
                    .as_ref()
                    .map(|rank| (rank.strong, rank.score))
                    .unwrap_or_default();
                let (b_strong, b_score) = b
                    .rank
                    .as_ref()
                    .map(|rank| (rank.strong, rank.score))
                    .unwrap_or_default();
                b_strong
                    .cmp(&a_strong)
                    .then_with(|| b_score.total_cmp(&a_score))
            });
            self.ranked.truncate(BEST_MATCH_LIMIT);
        }
        true
    }
}

struct Ranking {
    folder: ConnectedFolder,
    within: Option<PathBuf>,
    work: Option<Task<()>>,
    complete: bool,
}

impl FileSearch {
    pub(super) fn cancel_worker_search(&mut self) {
        self.pending_worker_search = None;
    }

    pub fn new(w: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Search Names and File Text"));
        let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
        cx.on_focus_in(&focus, w, |_, _, cx| cx.notify()).detach();
        cx.on_focus_out(&focus, w, |_, _, _, cx| cx.notify())
            .detach();
        cx.subscribe_in(&input, w, |this, _, e, _, cx| {
            if matches!(e, InputEvent::Change) && this.search.open {
                this.search_files(false, cx)
            }
        })
        .detach();
        Self {
            input,
            open: false,
            running: false,
            stopped: false,
            has_query: false,
            focus_motion: crate::motion::Track::settled(false),
            ordinary: OrdinaryResults::default(),
            scope: Scope::default(),
            pages: Default::default(),
            chosen: None,
            scroll: gpui::ListState::new(
                0,
                gpui::ListAlignment::Top,
                amplefile_desktop::ui::tokens::SEARCH_LIST_OVERDRAW,
            ),
            ranked_list_rows: 0,
            results_focus: cx.focus_handle(),
            limited: false,
            work: SearchWork::default(),
            pending_worker_search: None,
        }
    }
    pub fn close(&mut self, w: &mut Window, cx: &mut Context<FileManager>) {
        self.work.clear();
        self.open = false;
        self.has_query = false;
        self.focus_motion = crate::motion::Track::settled(false);
        self.running = false;
        self.stopped = false;
        self.limited = false;
        self.ordinary = OrdinaryResults::default();
        self.cancel_worker_search();
        self.pages = Default::default();
        self.chosen = None;
        if self.input.read(cx).text().len() > 0 {
            self.input.update(cx, |s, cx| s.set_value("", w, cx));
        }
    }
    fn ranked_header_rows(&self) -> usize {
        usize::from(!self.work.ranked.is_empty())
    }

    fn ordinary_header_row(&self) -> usize {
        self.ranked_header_rows() + self.work.ranked.len()
    }

    fn list_row(&self, index: usize) -> usize {
        self.ranked_header_rows() + index + usize::from(index >= self.work.ranked.len())
    }

    fn is_name_match(&self, index: usize) -> bool {
        index
            .checked_sub(self.work.ranked.len())
            .is_some_and(|i| i < self.ordinary.names.len())
    }

    pub(super) fn can_resume(&self) -> bool {
        self.limited || (self.stopped && !self.pages.pending.is_empty())
    }

    fn is_searching(&self) -> bool {
        self.running || self.work.rankings.values().any(|rank| rank.work.is_some())
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.running = false;
        self.work.stop();
    }

    fn ordinary_count(&self) -> usize {
        self.ordinary.len()
    }

    fn hit(&self, index: usize) -> &Hit {
        let Some(index) = index.checked_sub(self.work.ranked.len()) else {
            return &self.work.ranked[index];
        };
        self.ordinary.hit(index)
    }

    pub(super) fn status(&self) -> String {
        search_status(
            self.ordinary_count(),
            self.chosen.is_some(),
            self.running,
            self.limited || self.stopped,
        )
    }

    pub(super) fn inspected_path(&self) -> Option<(&Path, amplefile_core::EntryKind)> {
        if !self.open {
            return None;
        }
        match &self.chosen.as_ref()?.target {
            HitTarget::File(path) => Some((path, amplefile_core::EntryKind::File)),
            HitTarget::Folder(path) => Some((path, amplefile_core::EntryKind::Folder)),
            HitTarget::Chat { .. } => None,
        }
    }
}

fn grouped_count(count: usize) -> String {
    if count < 1000 {
        count.to_string()
    } else {
        format!("{},{:03}", grouped_count(count / 1000), count % 1000)
    }
}

fn search_status(count: usize, selected: bool, running: bool, paused: bool) -> String {
    let formatted = grouped_count(count);
    match (running, paused, count, selected) {
        (true, _, 0, _) => "Searching…".into(),
        (true, _, _, _) => format!("Searching… {formatted} found"),
        (_, true, 0, _) => "Search stopped".into(),
        (_, true, _, true) => format!("1 of {formatted}+ selected"),
        (_, true, _, false) => format!("{formatted}+ items"),
        (_, _, _, true) => format!("1 of {formatted} selected"),
        (_, _, 1, false) => "1 item".into(),
        _ => format!("{formatted} items"),
    }
}

impl FileManager {
    pub(super) fn set_search_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.search.scope != scope {
            self.search.scope = scope;
            self.search_files(false, cx);
            cx.emit(tabs::TabEvent::Navigated);
        }
    }
    pub(super) fn choose_search_result(
        &mut self,
        forward: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.search.work.ranked.len() + self.search.ordinary_count();
        let current = self
            .search
            .chosen
            .as_ref()
            .and_then(|chosen| (0..count).find(|&i| self.search.hit(i).id == chosen.id));
        let index = match current {
            Some(i) if forward => i + 1,
            Some(i) => i.saturating_sub(1),
            None if forward => 0,
            None => count.saturating_sub(1),
        };
        if index < count {
            let next = self.search.hit(index);
            self.select_search_result(next.id, next.target.clone(), cx);
            self.search
                .scroll
                .scroll_to_reveal_item(self.search.list_row(index));
            self.search.results_focus.focus(w);
            cx.notify();
        }
    }

    fn select_search_result(&mut self, id: u64, target: HitTarget, cx: &mut Context<Self>) {
        if self.search.chosen.as_ref().is_some_and(|hit| hit.id == id) {
            return;
        }
        self.search.chosen = Some(ChosenHit { id, target });
        self.refresh_search_inspector(cx);
    }

    fn refresh_search_inspector(&mut self, cx: &mut Context<Self>) {
        self.refresh_item_info(cx);
        if self.chat.tab == crate::chat::PanelTab::History {
            self.show_history(cx);
        }
        cx.notify();
    }

    fn open_chosen_hit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = self.search.chosen.as_ref().map(|hit| hit.target.clone()) {
            self.open_search_result(target, w, cx);
        } else {
            self.ask_to_find(w, cx);
        }
    }

    pub(super) fn remember_connected_folder(&self) {
        if self.front_tab
            && self.special.is_none()
            && let Some(folder) = &self.folder
        {
            self.active_connected_folder
                .replace(Some(folder.id.clone()));
        }
    }

    fn worker_for_search(&self) -> Option<&ConnectedFolder> {
        if self.special.is_some() {
            return None;
        }
        self.folder.as_ref().or_else(|| {
            if self.search.scope != Scope::AllConnectedFolders {
                return None;
            }
            let active = self.active_connected_folder.borrow();
            self.folders
                .iter()
                .find(|folder| Some(&folder.id) == active.as_ref())
                .or_else(|| self.folders.first())
        })
    }

    fn ask_to_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.input.read(cx).value();
        let query = query.trim();
        if query.is_empty() {
            return;
        }
        let Some(folder) = self.worker_for_search() else {
            return;
        };
        let folder_id = folder.id.clone();
        let root = folder.root.clone();
        let context = if self.search.scope == Scope::AllConnectedFolders {
            "here".into()
        } else {
            self.path
                .strip_prefix(&folder.root)
                .ok()
                .filter(|path| !path.as_os_str().is_empty())
                .map_or_else(|| "here".into(), |path| format!("in {}", path.display()))
        };
        let mut prompt = format!(
            "Find this for me: “{query}”. Look through the files {context} (names and contents, including subfolders) and tell me which files match, with their paths."
        );
        if self.search.scope == Scope::AllConnectedFolders {
            prompt.push_str(" If it might be in another Connected Folder, say which.");
        }
        self.toggle_search(w, cx);
        if self
            .folder
            .as_ref()
            .is_some_and(|folder| folder.id == folder_id)
        {
            self.start_worker_search(prompt, w, cx);
        } else {
            if self.path == root && self.special.is_none() {
                if !self.loading {
                    self.load(w, cx);
                }
            } else {
                self.go(root, w, cx);
            }
            self.search.pending_worker_search = Some(PendingWorkerSearch {
                revision: self.revision,
                folder: folder_id,
                prompt,
            });
        }
    }

    pub(super) fn finish_worker_search(
        &mut self,
        revision: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pending) = self.search.pending_worker_search.take()
            && let Some(prompt) = pending.into_prompt(
                revision,
                self.folder.as_ref().map(|folder| folder.id.as_str()),
                self.front_tab,
            )
        {
            self.start_worker_search(prompt, w, cx);
        }
    }

    fn start_worker_search(&mut self, prompt: String, w: &mut Window, cx: &mut Context<Self>) {
        self.stash_draft(cx);
        self.chat.clear_conversation(w, cx);
        self.chat.id = format!("conversation-{}", Uuid::new_v4());
        self.panel = true;
        self.enter_chat(w, cx);
        self.send_suggestion(prompt, w, cx);
    }

    pub(super) fn open_search_result(
        &mut self,
        target: HitTarget,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            HitTarget::Folder(path) => self.go(path, w, cx),
            HitTarget::File(path) => cx.open_with_system(&path),
            HitTarget::Chat { folder, id } => {
                if let Some(owner) = self.folders.iter().find(|f| f.id == folder).cloned() {
                    self.visit_chat(owner, id, w, cx);
                }
            }
        }
    }

    fn clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.search.input.update(cx, |input, cx| {
            input.set_value("", w, cx);
            input.focus(w, cx);
        });
    }

    pub(super) fn clear_search_control(
        &self,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        (!self.search.input.read(cx).value().is_empty()).then(|| {
            crate::semantics::Description::new(
                "clear-search-control",
                accesskit::Role::Button,
                "Clear search",
            )
            .press(
                amplefile_desktop::ui::SearchField::clear(crate::appearance::ui(), "clear-search"),
                cx.listener(|view, _, w, cx| view.clear_search(w, cx)),
            )
        })
    }

    pub fn toggle_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.search.open {
            let was_inspecting = self.search.chosen.is_some();
            if self.search.has_query {
                self.settle_file_contents();
            }
            self.search.close(w, cx);
            if was_inspecting {
                self.refresh_search_inspector(cx);
            }
            if self.is_trash() {
                self.trash.filter("");
            }
            self.focus.focus(w)
        } else {
            self.search.open = true;
            let hint = if self.is_trash() {
                "Search Trash"
            } else if self.special == Some(SpecialPlace::Recents) {
                "Search Recents"
            } else if self.folder.is_some() {
                "Search Files"
            } else {
                "Search Names and File Text"
            };
            self.search.input.update(cx, |s, cx| {
                s.set_placeholder(hint, w, cx);
                s.focus(w, cx)
            });
        }
        cx.notify()
    }
    pub fn search_files(&mut self, resume: bool, cx: &mut Context<Self>) {
        if self.is_trash() {
            self.trash
                .filter(self.search.input.read(cx).value().as_ref());
            cx.notify();
            return;
        }
        let query = self.search.input.read(cx).value().trim().to_owned();
        let has_query = !query.is_empty();
        if self.search.has_query != has_query {
            self.search.has_query = has_query;
            self.settle_file_contents();
        }
        if !resume {
            let was_inspecting = self.search.chosen.take().is_some();
            self.search.work.clear();
            self.search.ordinary = OrdinaryResults::default();
            self.search.pages = Default::default();
            self.search.scroll.reset(0);
            self.search.ranked_list_rows = 0;
            if was_inspecting {
                self.refresh_search_inspector(cx);
            }
        }
        self.search.stopped = false;
        self.search.limited = false;
        self.search.running = !query.is_empty();
        cx.notify();
        if query.is_empty() {
            return;
        }
        if self.special == Some(SpecialPlace::Recents) {
            self.search.running = false;
            let query = query.to_lowercase();
            let matches = self
                .entries
                .iter()
                .filter(|entry| entry.name.to_lowercase().contains(&query))
                .map(|entry| Hit {
                    id: next_hit_id(),
                    target: HitTarget::File(entry.path.clone()),
                    title: entry.name.clone(),
                    detail: entry.modified.map(places::date).unwrap_or_default(),
                    folder: Some(SharedString::from(self.recent_location(&entry.path))),
                    rank: None,
                })
                .collect::<Vec<_>>();
            self.search.ordinary.append_names(matches.into_iter());
            return;
        }
        let hidden = self.hidden;
        let generation = self.search.work.generation;
        let state = self.state.clone();
        if !resume {
            self.search.pages.pending = SearchTarget::for_scope(
                self.search.scope,
                &self.path,
                self.folder.as_ref(),
                &self.folders,
            );
        }
        if resume {
            let owed: Vec<_> = self
                .search
                .work
                .rankings
                .values()
                .filter(|rank| !rank.complete)
                .map(|rank| (rank.folder.clone(), rank.within.clone()))
                .collect();
            for (folder, within) in owed {
                self.rank_search(folder, within, query.clone(), generation, cx);
            }
        }
        self.search.running = !self.search.pages.pending.is_empty();
        if !self.search.running {
            return;
        }
        let limit = self.search.ordinary_count().saturating_add(RESULTS_PER_RUN);
        self.search.work.page = Some(cx.spawn(async move |this, cx| {
            if !resume {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
            }
            loop {
                let request = this.update(cx, |this, cx| {
                    if this.search.work.generation != generation || !this.search.running {
                        return None;
                    }
                    let request = this.search.pages.pending.front().cloned()?;
                    if request.cursor.is_none()
                        && let SearchTarget::Connected { folder, within, .. } = &request.target
                    {
                        this.rank_search(
                            folder.clone(),
                            within.clone(),
                            query.clone(),
                            generation,
                            cx,
                        );
                    }
                    Some((request, limit - this.search.ordinary_count()))
                });
                let Ok(Some((request, remaining))) = request else {
                    break;
                };
                let (state, query) = (state.clone(), query.clone());
                let read = request.clone();
                let page = cx
                    .background_executor()
                    .spawn(async move { read.read(&state, &query, hidden, remaining) })
                    .await;
                let keep = this.update(cx, |this, cx| {
                    if this.search.work.generation != generation || !this.search.running {
                        return false;
                    }
                    if let Some((target, page)) = this.search.pages.finish(page, this.search.scope)
                    {
                        this.accept_page(page, &target);
                    }
                    this.search.limited = !this.search.pages.pending.is_empty()
                        && this.search.ordinary_count() >= limit;
                    this.search.running =
                        !this.search.pages.pending.is_empty() && !this.search.limited;
                    cx.notify();
                    this.search.running
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }
    fn accept_page(&mut self, page: SearchPage, target: &SearchTarget) {
        let root = target.root();
        let location = |path: &str| match target {
            SearchTarget::Connected { folder, .. } => Some(SharedString::from(folder.name.clone())),
            SearchTarget::Plain(root) => {
                let parent = Path::new(path).parent().unwrap_or(Path::new(""));
                let parts = std::iter::once(places::folder_name(root))
                    .chain(
                        parent
                            .iter()
                            .map(|component| component.to_string_lossy().into_owned()),
                    )
                    .collect::<Vec<_>>()
                    .join(" › ");
                Some(SharedString::from(parts))
            }
        };
        self.search
            .ordinary
            .append_names(page.names.into_iter().map(|m| Hit {
                id: next_hit_id(),
                target: if m.kind == "folder" {
                    HitTarget::Folder(root.join(&m.path))
                } else {
                    HitTarget::File(root.join(&m.path))
                },
                title: m.name,
                detail: m.path.clone(),
                folder: location(&m.path),
                rank: None,
            }));
        self.search
            .ordinary
            .append_texts(page.files.into_iter().map(|m| Hit {
                id: next_hit_id(),
                target: HitTarget::File(root.join(&m.path)),
                title: places::folder_name(Path::new(&m.path)),
                detail: m.preview,
                folder: location(&m.path),
                rank: None,
            }));
    }

    fn rank_search(
        &mut self,
        folder: ConnectedFolder,
        within: Option<PathBuf>,
        query: String,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let id = folder.id.clone();
        let ranking = self
            .search
            .work
            .rankings
            .entry(id.clone())
            .or_insert_with(|| Ranking {
                folder: folder.clone(),
                within: within.clone(),
                work: None,
                complete: false,
            });
        if ranking.complete || ranking.work.is_some() {
            return;
        }
        let state = self.state.clone();
        let show_folder = self.search.scope == Scope::AllConnectedFolders;
        let work = cx.background_executor().spawn(async move {
            let status = amplefile_core::smart_search_status(&state, &folder)?;
            if !status.enabled {
                return Ok(Vec::new());
            }
            let options = amplefile_core::RecallOptions {
                limit: BEST_MATCH_LIMIT,
                path: within,
                ..Default::default()
            };
            let results = amplefile_core::smart_search_scoped(&state, &folder, &query, &options)?;
            let folder_label = show_folder.then(|| SharedString::from(folder.name));
            Ok::<_, io::Error>(
                results
                    .hits
                    .into_iter()
                    .filter_map(|h| {
                        let (title, target) = if let Some(id) = h.conversation_id {
                            (
                                h.title.unwrap_or_else(|| "Chat".into()),
                                HitTarget::Chat {
                                    folder: folder.id.clone(),
                                    id,
                                },
                            )
                        } else {
                            let path = h.path?;
                            let absolute = folder.root.join(&path);
                            (path, HitTarget::File(absolute))
                        };
                        let strong = h.strength == "strong";
                        let location = ranked_location(&h.location);
                        let detail = match &location {
                            Some(location) if !h.excerpt.is_empty() => {
                                format!("{location} · {}", h.excerpt)
                            }
                            Some(location) => location.clone(),
                            None => h.excerpt.clone(),
                        };
                        Some(Hit {
                            id: next_hit_id(),
                            title,
                            target,
                            detail,
                            folder: folder_label.clone(),
                            rank: Some(RankedMatch {
                                strong,
                                fresh: h.fresh,
                                score: h.score,
                                location,
                                excerpt: h.excerpt,
                            }),
                        })
                    })
                    .collect(),
            )
        });
        ranking.work = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.search.work.accept_ranking(generation, &id, result) {
                    cx.notify();
                }
            });
        }));
    }
}

fn ranked_location(location: &serde_json::Value) -> Option<String> {
    for (key, label) in [("page", "Page"), ("slide", "Slide"), ("part", "Part")] {
        if let Some(n) = location[key].as_u64() {
            return Some(format!("{label} {n}"));
        }
    }
    for (key, label) in [("lines", "Line"), ("paragraphs", "Paragraph")] {
        if let Some(start) = location[key]["start"].as_u64() {
            let end = location[key]["end"].as_u64().unwrap_or(start);
            return Some(if start == end {
                format!("{label} {start}")
            } else {
                format!("{label}s {start}–{end}")
            });
        }
    }
    None
}

#[derive(Default)]
struct Pages {
    pending: VecDeque<SearchRequest>,
    partial: bool,
    error: Option<String>,
    nested: HashSet<String>,
    files_read: usize,
}

impl Pages {
    fn finish(
        &mut self,
        result: io::Result<SearchPage>,
        scope: Scope,
    ) -> Option<(SearchTarget, SearchPage)> {
        let mut request = self.pending.pop_front()?;
        match result {
            Ok(mut page) => {
                self.files_read = self.files_read.saturating_add(page.scanned_files);
                self.nested.extend(
                    page.connected_folders
                        .take()
                        .into_iter()
                        .flatten()
                        .map(|folder| folder.connected_folder_id),
                );
                request.cursor = page.next_cursor.take();
                let target = request.target.clone();
                if request.cursor.is_some() {
                    self.pending.push_back(request);
                } else {
                    self.partial |= !page.coverage.complete;
                }
                Some((target, page))
            }
            Err(error) => {
                self.partial = true;
                if scope == Scope::Here {
                    self.error = Some(error.to_string());
                }
                None
            }
        }
    }
}
