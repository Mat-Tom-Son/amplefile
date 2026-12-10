//! Ordinary file search pagination and ranked matches for the active query.
use super::*;

#[derive(Clone)]
pub(super) enum SearchTarget {
    Plain(PathBuf),
    Connected {
        folder: ConnectedFolder,
        within: Option<PathBuf>,
    },
}

impl SearchTarget {
    pub(super) fn for_scope(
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

    pub(super) fn root(&self) -> &Path {
        match self {
            Self::Plain(path) => path,
            Self::Connected { folder, .. } => &folder.root,
        }
    }
}

#[derive(Clone)]
pub(super) struct SearchRequest {
    pub(super) target: SearchTarget,
    pub(super) cursor: Option<String>,
}

impl SearchRequest {
    pub(super) fn read(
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

impl FileManager {
    pub fn search_files(&mut self, resume: bool, cx: &mut Context<Self>) {
        let query = self.search.input.read(cx).value().trim().to_owned();
        let has_query = !query.is_empty();
        if self.nav.is_trash() {
            self.search.has_query = has_query;
            self.browser.trash.filter(&query);
            cx.notify();
            return;
        }
        if self.search.has_query != has_query {
            self.search.has_query = has_query;
            self.refresh_folder_suggestions(cx);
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
        if self.nav.special == Some(SpecialPlace::Recents) {
            self.search.running = false;
            let query = query.to_lowercase();
            let matches = self
                .browser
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
        let hidden = self.browser.hidden;
        let generation = self.search.work.generation;
        let state = self.state.clone();
        if !resume {
            self.search.pages.pending = SearchTarget::for_scope(
                self.search.scope,
                &self.nav.path,
                self.nav.folder.as_ref(),
                &self.sidebar.folders,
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
pub(super) struct Pages {
    pub(super) pending: VecDeque<SearchRequest>,
    pub(super) partial: bool,
    pub(super) error: Option<String>,
    pub(super) nested: HashSet<String>,
    pub(super) files_read: usize,
}

impl Pages {
    pub(super) fn finish(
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
