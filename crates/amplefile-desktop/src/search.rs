//! File search state, result selection and window interaction.
use super::*;
mod query;
mod results;
#[cfg(test)]
mod tests;
mod worker;
use amplefile_core::{SearchOptions, SearchPage};
use gpui::{SharedString, Task};
use gpui_component::input::{InputEvent, InputState};
use query::Pages;
#[cfg(test)]
use query::SearchTarget;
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

impl Scope {
    pub(super) fn label(self, place: &str) -> String {
        match self {
            Self::Here => format!("“{place}”"),
            Self::AllConnectedFolders => "All Connected Folders".into(),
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
    pub(super) smart: smart_search::SmartSearch,
    pub input: Entity<InputState>,
    pub running: bool,
    pub stopped: bool,
    pub(super) has_query: bool,
    pub(super) toolbar_focus: FocusHandle,
    pub(super) focus_motion: crate::motion::Track,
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
        let input = cx.new(|cx| InputState::new(w, cx));
        let toolbar_focus = cx.focus_handle();
        cx.on_focus_in(&toolbar_focus, w, |_, _, cx| cx.notify())
            .detach();
        cx.on_focus_out(&toolbar_focus, w, |_, _, _, cx| cx.notify())
            .detach();
        cx.subscribe_in(&input, w, |this, _, e, _, cx| {
            if matches!(e, InputEvent::Change) {
                this.search_files(false, cx)
            }
        })
        .detach();
        Self {
            smart: Default::default(),
            input,
            running: false,
            stopped: false,
            has_query: false,
            toolbar_focus,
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

    fn result_count(&self) -> usize {
        self.work.ranked.len() + self.ordinary_count()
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
            self.work.ranked.len(),
            self.chosen.is_some(),
            self.is_searching(),
            self.limited || self.stopped,
        )
    }

    pub(super) fn inspected_path(&self) -> Option<(&Path, amplefile_core::EntryKind)> {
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

fn search_status(
    ordinary: usize,
    ranked: usize,
    selected: bool,
    running: bool,
    paused: bool,
) -> String {
    // A file can have a ranked excerpt and an ordinary match. Count the
    // selectable results, without implying they're distinct files.
    let count = ordinary + ranked;
    let formatted = grouped_count(count);
    let plural = if ranked > 0 { "results" } else { "items" };
    match (running, paused, count, selected) {
        (true, _, 0, _) => "Searching…".into(),
        (true, _, _, _) => format!("Searching… {formatted} found"),
        (_, true, 0, _) => "Search stopped".into(),
        (_, true, _, true) => format!("1 of {formatted}+ selected"),
        (_, true, _, false) => format!("{formatted}+ {plural}"),
        (_, _, _, true) => format!("1 of {formatted} selected"),
        (_, _, 1, false) if ranked > 0 => "1 result".into(),
        (_, _, 1, false) => "1 item".into(),
        _ => format!("{formatted} {plural}"),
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
        let count = self.search.result_count();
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

    pub(super) fn open_chosen_hit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = self.search.chosen.as_ref().map(|hit| hit.target.clone()) {
            self.open_search_result(target, w, cx);
        } else {
            self.ask_to_find(w, cx);
        }
    }

    pub(super) fn remember_connected_folder(&self) {
        if self.nav.front_tab
            && self.nav.special.is_none()
            && let Some(folder) = &self.nav.folder
        {
            self.nav
                .active_connected_folder
                .replace(Some(folder.id.clone()));
        }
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
                if let Some(owner) = self
                    .sidebar
                    .folders
                    .iter()
                    .find(|f| f.id == folder)
                    .cloned()
                {
                    self.visit_chat(owner, id, w, cx);
                }
            }
        }
    }

    pub(super) fn clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.search.input.update(cx, |input, cx| {
            input.set_value("", w, cx);
            input.focus(w, cx);
        });
    }

    pub(super) fn focus_search(&self, w: &mut Window, cx: &mut Context<Self>) {
        let focus = self.search.input.read(cx).focus_handle(cx);
        focus.focus(w);
        focus.dispatch_action(&gpui_component::input::SelectAll, w, cx);
    }

    pub(super) fn enter_search_results(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.search.chosen.is_some() {
            self.search.results_focus.focus(w);
        } else {
            self.choose_search_result(true, w, cx);
        }
    }

    pub(super) fn end_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let was_inspecting = self.search.chosen.is_some();
        if self.search.has_query {
            self.settle_file_contents();
        }
        self.search.close(w, cx);
        self.refresh_folder_suggestions(cx);
        if was_inspecting {
            self.refresh_search_inspector(cx);
        }
        if self.nav.is_trash() {
            self.browser.trash.filter("");
        }
        self.focus.focus(w);
        cx.notify();
    }
}
