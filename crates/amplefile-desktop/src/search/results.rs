//! File-window Search result controls and virtualized rows.
use super::*;
use crate::appearance::rgb;
use crate::controls::{ControlFeedback, text_button};
use crate::menus::ContextMenuExt;
use crate::semantics::{self, Description};
use crate::views::{BLUE, caption, column, glyph, icon, row};
use accesskit::{Live, Role};
use amplefile_desktop::ui::{
    BestMatch, ColumnHeader, FileRow, ResultColumns, SearchAsk, SearchField, SearchScope, Ui,
    tokens,
};
use gpui::{Div, Pixels, div};
use gpui_component::input::{Enter, Escape, Input, MoveDown, MoveUp};

fn search_header(
    ui: Ui,
    detail: &'static str,
    location: &'static str,
    columns: [Pixels; 3],
) -> Div {
    ColumnHeader::bar(ui, rgb(crate::appearance::theme::Color::Border)).children(
        ["Name", detail, location]
            .into_iter()
            .zip(columns)
            .filter(|(_, width)| *width > Pixels::ZERO)
            .map(|(label, width)| {
                Description::new(
                    SharedString::from(format!("search-column:{label}")),
                    Role::ColumnHeader,
                    label,
                )
                .wrap(
                    ColumnHeader::cell(ui, label, false)
                        .w(width)
                        .flex_shrink_0(),
                )
            }),
    )
}

impl FileManager {
    pub(crate) fn toolbar_search_field(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let focus = gpui::Focusable::focus_handle(self.search.input.read(cx), cx);
        let fraction = self
            .search
            .focus_motion
            .focus(focus.is_focused(window), window);
        let ui = crate::appearance::ui();
        let soft = if crate::appearance::is_light() {
            0.14
        } else {
            0.30
        };
        SearchField::layout(ui, fraction, soft)
            .child(semantics::input(
                "file-search",
                if self.is_trash() {
                    "Search Trash".into()
                } else {
                    format!("Search {}", self.place_name())
                },
                &self.search.input,
                cx,
                Input::new(&self.search.input)
                    .flex_1()
                    .min_w_0()
                    .h(tokens::SEARCH_FIELD_HEIGHT)
                    .appearance(false),
            ))
            .children(self.clear_search_control(cx))
    }

    pub(crate) fn search_key_context(&self, shell: Div, cx: &Context<Self>) -> Div {
        shell
            .key_context("SearchFiles")
            .capture_action(cx.listener(|s, _: &MoveDown, w, cx| {
                if s.search.has_query {
                    s.choose_search_result(true, w, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|s, _: &MoveUp, w, cx| {
                if s.search.has_query {
                    s.choose_search_result(false, w, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|s, enter: &Enter, w, cx| {
                if s.search.has_query && !enter.secondary {
                    s.open_chosen_hit(w, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|s, _: &Escape, w, cx| {
                s.toggle_search(w, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|s, _: &NextMatch, w, cx| {
                s.choose_search_result(true, w, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|s, _: &PreviousMatch, w, cx| {
                s.choose_search_result(false, w, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|s, _: &OpenMatch, w, cx| {
                s.open_chosen_hit(w, cx);
                cx.stop_propagation();
            }))
    }

    pub(crate) fn search_contents(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let shell = column().flex_1().min_h_0();
        let shell = shell.when(self.special != Some(SpecialPlace::Recents), |body| {
            use gpui::AnimationExt;
            let scope = self.search_scope_bar(cx);
            if crate::appearance::reduce_motion() {
                body.child(scope)
            } else {
                body.child(
                    scope.with_animation(
                        "search-scope-in",
                        gpui::Animation::new(std::time::Duration::from_millis(180))
                            .with_easing(crate::motion::ease_out),
                        |scope, opacity| scope.opacity(opacity),
                    ),
                )
            }
        });
        let mut body = column().flex_1().min_h_0();
        let query = self.search.input.read(cx).value();
        let recents = self.special == Some(SpecialPlace::Recents);
        let where_label = if self.folder.is_none() && self.search.scope == Scope::Here || recents {
            "Where"
        } else {
            "Connected Folder"
        };
        let empty = !query.trim().is_empty()
            && self.search.ordinary_count() == 0
            && !self.search.is_searching()
            && !self.search.can_resume()
            && !self.search.pages.partial;
        if let Some(error) = &self.search.pages.error {
            let retry = Description::new("retry-search", Role::Button, "Try Again").press(
                text_button("retry-search", "Try Again"),
                cx.listener(|this, _, w, cx| {
                    this.search.input.update(cx, |input, cx| input.focus(w, cx));
                    this.search_files(false, cx);
                }),
            );
            body = body.child(
                Description::new("search-error", Role::Alert, error.clone())
                    .properties(|node| node.set_live(Live::Assertive))
                    .wrap(
                        row()
                            .flex_wrap()
                            .gap_2()
                            .mx(tokens::SPACE_12)
                            .my(tokens::SPACE_5)
                            .child(caption(error.clone()))
                            .child(retry),
                    ),
            );
        } else if empty {
            let text = if self.special == Some(SpecialPlace::Recents) {
                format!("No recent files match “{}”", query.trim())
            } else {
                format!("No names or text match “{}”", query.trim())
            };
            body = body.child(
                Description::new("search-status", Role::Status, text.clone())
                    .properties(|node| node.set_live(Live::Polite))
                    .wrap(caption(text).mx(tokens::SPACE_12).my(tokens::SPACE_5)),
            );
        }
        let ranked_rows = self.search.ordinary_header_row();
        if self.search.ranked_list_rows != ranked_rows {
            self.search
                .scroll
                .splice(0..self.search.ranked_list_rows, ranked_rows);
            self.search.ranked_list_rows = ranked_rows;
        }
        let result_rows = ranked_rows + 1 + self.search.ordinary_count();
        let ask_label = self
            .worker_for_search()
            .filter(|_| !self.search.running && !query.trim().is_empty())
            .map(|worker| {
                let who = if worker.name == self.place_name() {
                    "the Worker".to_owned()
                } else {
                    format!("the {} Worker", worker.name)
                };
                format!("Ask {who} to find “{}”", query.trim())
            });
        let count = result_rows + usize::from(ask_label.is_some());
        let known = self.search.scroll.item_count();
        if known < count {
            self.search.scroll.splice(known..known, count - known);
        } else if known > count {
            self.search.scroll.splice(count..known, 0);
        }
        body = body.child(
            Description::new("search-results", Role::ListBox, "Search results").wrap(
                column()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.search.results_focus)
                    .child(
                        gpui::list(
                            self.search.scroll.clone(),
                            cx.processor(move |this, row_index, w, cx| {
                                if row_index == result_rows
                                    && let Some(label) = &ask_label
                                {
                                    return Description::new(
                                        "ask-to-find",
                                        Role::Button,
                                        label.clone(),
                                    )
                                    .press(
                                        SearchAsk::render(
                                            crate::appearance::file_ui(),
                                            "ask-search-worker",
                                            label.clone(),
                                        )
                                        .control_feedback(),
                                        cx.listener(|this, _, w, cx| this.ask_to_find(w, cx)),
                                    )
                                    .into_any_element();
                                }
                                Self::search_result_row(
                                    this,
                                    row_index,
                                    recents,
                                    where_label,
                                    w,
                                    cx,
                                )
                            }),
                        )
                        .flex_1(),
                    ),
            ),
        );
        let body = body.when_some(self.search_progress(cx), |body, progress| body.child(progress))
        .when(self.search.pages.partial && self.search.pages.error.is_none(), |body| {
            body.child(caption("Some items were skipped because they couldn’t be read or changed during the search.").m(tokens::SPACE_8))
        })
        .when(self.search.scope == Scope::Here && !self.search.pages.nested.is_empty(), |body| {
            let text = if self.search.pages.nested.len() == 1 {
                "A Connected Folder inside is searched with its own rules."
            } else {
                "Connected Folders inside are searched with their own rules."
            };
            let label = "Search All Connected Folders";
            let search = Description::new("search-folders-inside", Role::Button, label).press(
                text_button("search-nested-folders", label),
                cx.listener(|this, _, w, cx| {
                    this.search.input.update(cx, |input, cx| input.focus(w, cx));
                    this.set_search_scope(Scope::AllConnectedFolders, cx);
                }),
            );
            body.child(row().px(tokens::SPACE_8).gap_2().flex_wrap().child(caption(text)).child(search))
        });
        shell.child(self.paint_file_contents(window, body))
    }

    fn search_result_row(
        this: &mut Self,
        row_index: usize,
        recents: bool,
        where_label: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let ui = crate::appearance::file_ui();
        let header = this.search.ordinary_header_row();
        let width = this.contents_width(w);
        let [name, detail, location] = ResultColumns::search(width);
        if row_index == header {
            return search_header(
                ui,
                if recents { "Date Modified" } else { "Match" },
                where_label,
                [name, detail, location],
            )
            .into_any_element();
        }
        let Some(first) = row_index.checked_sub(this.search.ranked_header_rows()) else {
            return Description::new("best-matches", Role::Heading, "Best Matches")
                .wrap(BestMatch::heading(ui).mx(tokens::SPACE_8))
                .into_any_element();
        };
        let i = first - usize::from(row_index > header);
        let hit = this.search.hit(i);
        let hit_id = hit.id;
        let target = hit.target.clone();
        let dir = matches!(target, HitTarget::Folder(_));
        let chat = matches!(target, HitTarget::Chat { .. });
        let menu_target = match &target {
            HitTarget::Folder(path) | HitTarget::File(path) => Some(path.clone()),
            HitTarget::Chat { .. } => None,
        };
        let view = cx.weak_entity();
        let generation = this.search.work.generation;
        let active = this
            .search
            .chosen
            .as_ref()
            .is_some_and(|hit| hit.id == hit_id);
        let open_target = target.clone();
        let focused = this.search.results_focus.is_focused(w);
        let row = if let Some(rank) = &hit.rank {
            let location = if chat {
                Some(
                    hit.folder
                        .as_ref()
                        .map_or_else(|| "Chat".into(), |folder| format!("Chat · {folder}").into()),
                )
            } else {
                hit.folder.clone()
            };
            BestMatch::layout(ui, active)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .w(tokens::ICON_GUTTER)
                        .h(ui.metrics.file_icon())
                        .child(match &hit.target {
                            HitTarget::Chat { .. } => {
                                icon("chat", f32::from(tokens::ICON), BLUE).into_any_element()
                            }
                            HitTarget::File(path) | HitTarget::Folder(path) => {
                                crate::views::file_glyph(
                                    path,
                                    dir,
                                    f32::from(ui.metrics.file_icon()),
                                )
                                .into_any_element()
                            }
                        }),
                )
                .child(BestMatch::text(
                    ui,
                    hit.title.clone(),
                    location,
                    BestMatch::metadata(ui, rank.location.clone(), rank.fresh, rank.strong),
                    rank.excerpt.clone().into(),
                ))
        } else {
            let target_icon = match &hit.target {
                HitTarget::File(path) | HitTarget::Folder(path) => {
                    crate::views::file_glyph(path, dir, f32::from(tokens::FILE_ROW_ICON))
                }
                HitTarget::Chat { .. } => glyph(false, false, f32::from(tokens::FILE_ROW_ICON)),
            };
            FileRow::render(
                ui,
                (i - this.search.work.ranked.len()) % 2 == 1,
                active,
                focused,
            )
            .w((width - tokens::SPACE_8 * 2.).max(Pixels::ZERO))
            .child(
                FileRow::name()
                    .w(name)
                    .flex_shrink_0()
                    .child(FileRow::icon().child(target_icon))
                    .child(ui.ellipsis(hit.title.clone(), tokens::Text::Body)),
            )
            .child(
                FileRow::detail(ui, active && focused)
                    .w(detail)
                    .flex_shrink_0()
                    .child(if !recents && this.search.is_name_match(i) {
                        "Name".into()
                    } else {
                        hit.detail.clone()
                    }),
            )
            .when(location > Pixels::ZERO, |row| {
                row.child(
                    FileRow::detail(ui, active && focused)
                        .w(location)
                        .flex_shrink_0()
                        .child(hit.folder.clone().unwrap_or_default()),
                )
            })
        };
        let row = row
            .id(("hit", i))
            .when(i < this.search.work.ranked.len(), |row| row.w_full())
            .key_context("SearchResult")
            .on_action(cx.listener(move |this, _: &OpenMatch, w, cx| {
                if this.search.open && this.search.work.generation == generation {
                    this.open_search_result(open_target.clone(), w, cx);
                }
                cx.stop_propagation();
            }))
            .when(hit.rank.is_some(), |row| row.control_feedback());
        let row = Description::new(
            ("search-hit", hit_id),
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
                if this.search.work.generation != generation || !this.search.open {
                    return;
                }
                if event.click_count() > 1 || chat {
                    this.open_search_result(target.clone(), w, cx);
                } else {
                    this.select_search_result(hit_id, target.clone(), cx);
                    this.search.results_focus.focus(w);
                }
            }),
        );
        let position =
            |row: gpui::AnyElement| div().px(tokens::SPACE_8).child(row).into_any_element();
        position(match menu_target {
            Some(path) => row
                .context_menu(("search-context-menu", hit_id), move |m, _, _| {
                    crate::commands::place_menu(m, view.clone(), path.clone(), dir)
                })
                .into_any_element(),
            None => row.into_any_element(),
        })
    }

    fn search_progress(&self, cx: &Context<Self>) -> Option<Div> {
        let (message, action) = if self.search.running {
            let files = self.search.pages.files_read;
            let message = if files == 0 {
                "Searching…".to_owned()
            } else {
                let word = if files == 1 { "file" } else { "files" };
                format!("Searching… {} {word} read so far.", grouped_count(files))
            };
            let stop = Description::new("stop-search", Role::Button, "Stop").press(
                text_button("search-stop", "Stop"),
                cx.listener(|this, _, w, cx| {
                    this.search.input.update(cx, |input, cx| input.focus(w, cx));
                    this.search.stop();
                    cx.notify();
                }),
            );
            (message, stop)
        } else if self.search.can_resume() {
            let message = if self.search.limited {
                let found = grouped_count(self.search.ordinary_count());
                format!("Found {found} matches so far, and there may be more.")
            } else {
                "Search stopped. There may be more matches.".into()
            };
            let resume = Description::new("resume-search", Role::Button, "Keep Searching").press(
                text_button("search-continue", "Keep Searching"),
                cx.listener(|this, _, w, cx| {
                    this.search.input.update(cx, |input, cx| input.focus(w, cx));
                    this.search_files(true, cx);
                }),
            );
            (message, resume)
        } else {
            return None;
        };
        Some(
            row()
                .px(tokens::SPACE_8)
                .gap_2()
                .flex_wrap()
                .child(
                    Description::new("search-work-status", Role::Status, message.clone())
                        .properties(|node| node.set_live(Live::Polite))
                        .wrap(caption(message)),
                )
                .child(action),
        )
    }
    fn search_scope_bar(&self, cx: &Context<Self>) -> Div {
        let place = self.place_name();
        let ui = crate::appearance::ui();
        SearchScope::bar(ui, rgb(crate::appearance::theme::Color::Border)).children(
            [Scope::AllConnectedFolders, Scope::Here]
                .into_iter()
                .filter(|scope| *scope == Scope::Here || !self.folders.is_empty())
                .enumerate()
                .map(|(index, scope)| {
                    let label = scope.label(&place);
                    Description::new(("search-scope", index), Role::Button, label.clone())
                        .properties(|node| node.set_toggled((self.search.scope == scope).into()))
                        .press(
                            SearchScope::choice(ui, self.search.scope == scope, label)
                                .id(("search-scope", index))
                                .control_feedback(),
                            cx.listener(move |this, _, _, cx| this.set_search_scope(scope, cx)),
                        )
                }),
        )
    }
}
