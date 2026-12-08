use super::*;
use crate::appearance::rgb;
use crate::controls::{ControlFeedback, text_button};
use crate::menus::ContextMenuExt;
use crate::semantics::{self, Description};
use crate::views::{ACTIVE, BLUE, CONTROL, MUTED, button, caption, column, glyph, icon, row};
use accesskit::{Live, Role};
use amplefile_core::{SearchOptions, SearchPage};
use gpui::{Div, FontWeight, SharedString, div, uniform_list};
use gpui_component::input::{Input, InputEvent, InputState};
use std::{collections::VecDeque, io, time::Duration};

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
                for hit in request.read(&state, "needle", false)?.names {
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
            let result = request.read(&state, "needle", false);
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
        include_chats: bool,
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
                        include_chats: false,
                    },
                    cursor: None,
                })
                .collect();
        }
        let target = if let Some(folder) = current {
            Self::Connected {
                folder: folder.clone(),
                within: path.strip_prefix(&folder.root).ok().map(Path::to_owned),
                include_chats: true,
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
    fn read(&self, state: &Path, query: &str, hidden: bool) -> io::Result<SearchPage> {
        let mut options = SearchOptions {
            show_hidden: hidden,
            cursor: self.cursor.clone(),
            ..Default::default()
        };
        match &self.target {
            SearchTarget::Plain(path) => {
                amplefile_core::search_standard_folder(state, path, query, &options)
            }
            SearchTarget::Connected {
                folder,
                within,
                include_chats,
            } => {
                options.path.clone_from(within);
                amplefile_core::search_connected_folder(
                    state,
                    folder,
                    query,
                    &options,
                    true,
                    *include_chats,
                )
            }
        }
    }
}

actions!(
    folder_search,
    [FindFiles, CloseSearch, NextMatch, OpenMatch]
);
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum HitTarget {
    File(PathBuf),
    Folder(PathBuf),
    Chat { folder: String, id: String },
}
pub struct Hit {
    pub target: HitTarget,
    pub title: String,
    pub detail: String,
    pub folder: Option<SharedString>,
    rank: Option<(bool, f64)>,
}
pub struct FileSearch {
    pub input: Entity<InputState>,
    pub open: bool,
    pub running: bool,
    pub stopped: bool,
    pub hits: Vec<Hit>,
    pub ranked: Vec<Hit>,
    pub(super) scope: Scope,
    pages: Pages,
    pub chosen: Option<HitTarget>,
    pub scroll: gpui::UniformListScrollHandle,
    generation: u64,
}
impl FileSearch {
    pub fn new(w: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Search Names and File Text"));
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
            hits: vec![],
            ranked: vec![],
            scope: Scope::default(),
            pages: Default::default(),
            chosen: None,
            scroll: Default::default(),
            generation: 0,
        }
    }
    pub fn close(&mut self, w: &mut Window, cx: &mut Context<FileManager>) {
        self.generation += 1;
        self.open = false;
        self.running = false;
        self.stopped = false;
        self.hits.clear();
        self.ranked.clear();
        self.pages = Default::default();
        self.chosen = None;
        if self.input.read(cx).text().len() > 0 {
            self.input.update(cx, |s, cx| s.set_value("", w, cx));
        }
    }
    fn ranked_header_rows(&self) -> usize {
        usize::from(!self.ranked.is_empty())
    }

    pub(super) fn can_resume(&self) -> bool {
        self.stopped && !self.pages.pending.is_empty()
    }

    pub(super) fn inspected_path(&self) -> Option<(&Path, amplefile_core::EntryKind)> {
        if !self.open {
            return None;
        }
        match self.chosen.as_ref()? {
            HitTarget::File(path) => Some((path, amplefile_core::EntryKind::File)),
            HitTarget::Folder(path) => Some((path, amplefile_core::EntryKind::Folder)),
            HitTarget::Chat { .. } => None,
        }
    }
}
impl FileManager {
    pub(super) fn search_results(&self, cx: &Context<Self>) -> Div {
        let mut controls = row().w_full().gap(px(5.)).px(px(8.)).py(px(5.)).child(
            div().flex_1().min_w_0().relative().child(semantics::input(
                "file-search",
                format!("Search {}", self.place_name()),
                &self.search.input,
                cx,
                Input::new(&self.search.input).w_full(),
            )),
        );
        if self.search.running {
            controls = controls.child(Description::new("stop-search", Role::Button, "Stop").press(
                text_button("search-stop", "Stop"),
                cx.listener(|this, _, _, cx| {
                    this.search.stopped = true;
                    cx.notify();
                }),
            ));
        } else if self.search.can_resume() {
            controls = controls.child(
                Description::new("resume-search", Role::Button, "Keep Searching").press(
                    text_button("search-continue", "Keep Searching"),
                    cx.listener(|this, _, _, cx| this.search_files(true, cx)),
                ),
            );
        }
        controls = controls.child(
            Description::new("close-search-control", Role::Button, "Close Search").press(
                button("close-search", "Close Search", "close", false),
                cx.listener(|this, _, w, cx| this.toggle_search(w, cx)),
            ),
        );
        let mut body = column()
            .key_context("SearchFiles")
            .on_action(cx.listener(|s, _: &NextMatch, _, cx| {
                s.choose_search_result(cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|s, _: &OpenMatch, w, cx| {
                if let Some(target) = s.search.chosen.clone() {
                    s.open_search_result(target, w, cx);
                    cx.stop_propagation();
                }
            }))
            .flex_1()
            .min_h_0()
            .child(controls)
            .child(self.search_scope_bar(cx));
        if self.search.pages.error.is_some()
            || !self.search.input.read(cx).value().trim().is_empty()
        {
            let text = self.search.pages.error.clone().unwrap_or_else(|| {
                format!(
                    "{}{}",
                    {
                        let count = self.search.ranked.len() + self.search.hits.len();
                        format!("{count} {}", if count == 1 { "match" } else { "matches" })
                    },
                    if self.search.running {
                        " · Searching…"
                    } else if self.search.stopped {
                        " · Stopped"
                    } else {
                        ""
                    }
                )
            });
            let error = self.search.pages.error.is_some();
            body = body.child(
                Description::new(
                    "search-status",
                    if error { Role::Alert } else { Role::Status },
                    text.clone(),
                )
                .properties(|node| {
                    node.set_live(if error { Live::Assertive } else { Live::Polite })
                })
                .wrap(caption(text).mx(px(12.)).my(px(5.))),
            );
        }
        body = body.child(
            Description::new("search-results", Role::ListBox, "Search results").wrap(
                uniform_list(
                    "match-list",
                    self.search.ranked_header_rows()
                        + self.search.ranked.len()
                        + self.search.hits.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|row_index| {
                                let Some(i) =
                                    row_index.checked_sub(this.search.ranked_header_rows())
                                else {
                                    return row()
                                        .h(px(44.))
                                        .px(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Best Matches")
                                        .into_any_element();
                                };
                                let hit = this.search.ranked.get(i).unwrap_or_else(|| {
                                    &this.search.hits[i - this.search.ranked.len()]
                                });
                                let target = hit.target.clone();
                                let dir = matches!(target, HitTarget::Folder(_));
                                let chat = matches!(target, HitTarget::Chat { .. });
                                let menu_target = match &target {
                                    HitTarget::Folder(path) | HitTarget::File(path) => {
                                        Some(path.clone())
                                    }
                                    HitTarget::Chat { .. } => None,
                                };
                                let view = cx.weak_entity();
                                let generation = this.search.generation;
                                let active = this.search.chosen.as_ref() == Some(&target);
                                let open_target = target.clone();
                                let row = row()
                                    .id(("hit", i))
                                    .key_context("SearchResult")
                                    .on_action(cx.listener(move |this, _: &OpenMatch, w, cx| {
                                        if this.search.open && this.search.generation == generation
                                        {
                                            this.open_search_result(open_target.clone(), w, cx);
                                        }
                                        cx.stop_propagation();
                                    }))
                                    .h(px(44.))
                                    .gap(px(9.))
                                    .px(px(12.))
                                    .when(i % 2 == 1, |d| d.bg(rgb(CONTROL)))
                                    .when(active, |d| {
                                        d.bg(gpui::rgb(crate::appearance::selection_color(true)))
                                            .text_color(gpui::rgb(
                                                crate::appearance::selection_text(),
                                            ))
                                    })
                                    .control_feedback()
                                    .when(!chat, |d| d.child(glyph(dir, false, 18.)))
                                    .when(chat, |d| d.child(icon("chat", 18., BLUE)))
                                    .child(
                                        column()
                                            .min_w_0()
                                            .child(div().truncate().child(hit.title.clone()))
                                            .child(caption(hit.detail.clone()).truncate()),
                                    )
                                    .when_some(hit.folder.clone(), |row, folder| {
                                        row.child(
                                            caption(folder).ml_auto().max_w(px(180.)).truncate(),
                                        )
                                    });
                                let row = Description::new(
                                    (
                                        "search-hit",
                                        crate::accessibility::id((
                                            generation, &target, &hit.title, i,
                                        ))
                                        .0,
                                    ),
                                    Role::ListBoxOption,
                                    hit.title.clone(),
                                )
                                .properties(|node| {
                                    node.set_selected(active);
                                    node.set_description(hit.detail.clone());
                                })
                                .press(
                                    row,
                                    cx.listener(move |this, event: &gpui::ClickEvent, w, cx| {
                                        if this.search.generation != generation || !this.search.open
                                        {
                                            return;
                                        }
                                        if event.click_count() > 1 || chat {
                                            this.open_search_result(target.clone(), w, cx);
                                        } else {
                                            this.select_search_result(target.clone(), cx);
                                        }
                                    }),
                                );
                                match menu_target {
                                    Some(path) => row
                                        .context_menu(("search-context-menu", i), move |m, _, _| {
                                            super::commands::place_menu(
                                                m,
                                                view.clone(),
                                                path.clone(),
                                                dir,
                                            )
                                        })
                                        .into_any_element(),
                                    None => row.into_any_element(),
                                }
                            })
                            .collect()
                    }),
                )
                .track_scroll(self.search.scroll.clone())
                .flex_1(),
            ),
        );
        body.when(self.search.pages.partial && self.search.pages.error.is_none(), |body| {
            body.child(caption("Some items were skipped because they couldn’t be read or changed during the search.").m(px(8.)))
        })
    }
    pub(super) fn search_scope_bar(&self, cx: &Context<Self>) -> Div {
        let place = self.place_name();
        row()
            .h(px(34.))
            .flex_shrink_0()
            .px(px(18.))
            .gap(px(6.))
            .text_size(px(crate::appearance::text_size() - 1.))
            .text_color(rgb(MUTED))
            .children(
                [Scope::AllConnectedFolders, Scope::Here]
                    .into_iter()
                    .filter(|scope| *scope == Scope::Here || !self.folders.is_empty())
                    .enumerate()
                    .map(|(index, scope)| {
                        let background = if self.search.scope == scope {
                            ACTIVE
                        } else {
                            CONTROL
                        };
                        let label = scope.label(&place);
                        Description::new(("search-scope", index), Role::Button, label.clone())
                            .properties(|node| {
                                node.set_toggled((self.search.scope == scope).into())
                            })
                            .press(
                                div()
                                    .id(("search-scope", index))
                                    .h(px(24.))
                                    .min_w_0()
                                    .max_w(px(220.))
                                    .flex()
                                    .items_center()
                                    .px(px(10.))
                                    .rounded_full()
                                    .filled_feedback(rgb(background))
                                    .child(div().truncate().child(label)),
                                cx.listener(move |this, _, _, cx| this.set_search_scope(scope, cx)),
                            )
                    }),
            )
    }

    pub(super) fn set_search_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.search.scope != scope {
            self.search.scope = scope;
            self.search_files(false, cx);
            cx.emit(tabs::TabEvent::Navigated);
        }
    }
    pub(super) fn choose_search_result(&mut self, cx: &mut Context<Self>) {
        let mut hits = self.search.ranked.iter().chain(&self.search.hits);
        let index = self
            .search
            .chosen
            .as_ref()
            .and_then(|current| hits.clone().position(|hit| &hit.target == current))
            .map_or(0, |i| i + 1);
        if let Some(next) = hits.nth(index) {
            self.select_search_result(next.target.clone(), cx);
            self.search.scroll.scroll_to_item(
                index + self.search.ranked_header_rows(),
                gpui::ScrollStrategy::Bottom,
            );
            cx.notify();
        }
    }

    fn select_search_result(&mut self, target: HitTarget, cx: &mut Context<Self>) {
        if self.search.chosen.as_ref() == Some(&target) {
            return;
        }
        self.search.chosen = Some(target);
        self.refresh_search_inspector(cx);
    }

    fn refresh_search_inspector(&mut self, cx: &mut Context<Self>) {
        self.refresh_item_info(cx);
        if self.chat.tab == crate::chat::PanelTab::History {
            self.show_history(cx);
        }
        cx.notify();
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

    pub fn toggle_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.special == Some(SpecialPlace::Recents) {
            return;
        }
        if self.search.open {
            let was_inspecting = self.search.chosen.is_some();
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
            } else if self.folder.is_some() {
                "Search Files and Chats"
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
        if !resume {
            let was_inspecting = self.search.chosen.take().is_some();
            self.search.generation += 1;
            self.search.hits.clear();
            self.search.ranked.clear();
            self.search.pages = Default::default();
            self.search.scroll = Default::default();
            if was_inspecting {
                self.refresh_search_inspector(cx);
            }
        }
        self.search.stopped = false;
        self.search.running = !query.is_empty();
        cx.notify();
        if query.is_empty() {
            return;
        }
        let hidden = self.hidden;
        let generation = self.search.generation;
        let state = self.state.clone();
        if !resume {
            self.search.pages.pending = SearchTarget::for_scope(
                self.search.scope,
                &self.path,
                self.folder.as_ref(),
                &self.folders,
            );
        }
        cx.spawn(async move |this, cx| {
            if !resume {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
            }
            loop {
                let request = this.update(cx, |this, cx| {
                    if this.search.generation != generation || !this.search.open {
                        return None;
                    }
                    if this.search.stopped {
                        this.search.running = false;
                        cx.notify();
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
                    Some(request)
                });
                let Ok(Some(request)) = request else {
                    break;
                };
                let (state, query) = (state.clone(), query.clone());
                let read = request.clone();
                let page = cx
                    .background_executor()
                    .spawn(async move { read.read(&state, &query, hidden) })
                    .await;
                let keep = this.update(cx, |this, cx| {
                    if this.search.generation != generation {
                        return false;
                    }
                    if let Some((target, page)) = this.search.pages.finish(page, this.search.scope)
                    {
                        this.accept_page(page, &target);
                    }
                    this.search.running =
                        !this.search.pages.pending.is_empty() && !this.search.stopped;
                    cx.notify();
                    this.search.running
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }
    fn accept_page(&mut self, page: SearchPage, target: &SearchTarget) {
        let root = target.root();
        let folder_label = match target {
            SearchTarget::Connected { folder, .. }
                if self.search.scope == Scope::AllConnectedFolders =>
            {
                Some(SharedString::from(folder.name.clone()))
            }
            _ => None,
        };
        self.search.hits.extend(page.names.into_iter().map(|m| Hit {
            target: if m.kind == "folder" {
                HitTarget::Folder(root.join(&m.path))
            } else {
                HitTarget::File(root.join(&m.path))
            },
            title: m.name,
            detail: m.path,
            folder: folder_label.clone(),
            rank: None,
        }));
        self.search.hits.extend(page.files.into_iter().map(|m| Hit {
            target: HitTarget::File(root.join(&m.path)),
            title: format!("{} · {}", m.path, m.line),
            detail: m.preview,
            folder: folder_label.clone(),
            rank: None,
        }));
        if let SearchTarget::Connected { folder, .. } = target {
            self.search.hits.extend(page.chats.into_iter().map(|m| Hit {
                target: HitTarget::Chat {
                    folder: folder.id.clone(),
                    id: m.conversation_id,
                },
                title: m.title,
                detail: format!("Chat · {}", m.preview),
                folder: folder_label.clone(),
                rank: None,
            }));
        }
    }

    fn rank_search(
        &mut self,
        folder: ConnectedFolder,
        within: Option<PathBuf>,
        query: String,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        const LIMIT: usize = 8;
        let state = self.state.clone();
        let show_folder = self.search.scope == Scope::AllConnectedFolders;
        let work = cx.background_executor().spawn(async move {
            let status = amplefile_core::smart_search_status(&state, &folder)?;
            if !status.enabled {
                return Ok(Vec::new());
            }
            let options = amplefile_core::RecallOptions {
                limit: LIMIT,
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
                        let detail = match ranked_location(&h.location) {
                            Some(location) if !h.excerpt.is_empty() => {
                                format!("{location} · {}", h.excerpt)
                            }
                            Some(location) => location,
                            None => h.excerpt,
                        };
                        Some(Hit {
                            title,
                            target,
                            detail,
                            folder: folder_label.clone(),
                            rank: Some((strong, h.score)),
                        })
                    })
                    .collect(),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.search.generation != generation {
                    return;
                }
                if let Ok(hits) = result {
                    this.search.ranked.extend(hits);
                    this.search.ranked.sort_by(|a, b| {
                        let (a_strong, a_score) = a.rank.unwrap_or_default();
                        let (b_strong, b_score) = b.rank.unwrap_or_default();
                        b_strong
                            .cmp(&a_strong)
                            .then_with(|| b_score.total_cmp(&a_score))
                    });
                    this.search.ranked.truncate(LIMIT);
                    cx.notify();
                }
            });
        })
        .detach();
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
