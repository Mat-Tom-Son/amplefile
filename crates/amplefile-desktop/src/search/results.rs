//! File-window Search result controls and virtualized rows.
use super::*;
use crate::appearance::rgb;
use crate::controls::{ControlFeedback, text_button};
use crate::menus::ContextMenuExt;
use crate::semantics::{self, Description};
use crate::views::{ACTIVE, BLUE, CONTROL, MUTED, caption, column, glyph, icon, row};
use accesskit::{Live, Role};
use amplefile_desktop::ui::tokens;
use gpui::{Div, FontWeight, div, uniform_list};
use gpui_component::input::{Enter, Escape, Input, MoveDown, MoveUp};

fn row_name(icon: impl IntoElement, name: &str) -> Div {
    row()
        .gap(px(9.))
        .min_w_0()
        .child(icon)
        .child(div().truncate().child(name.to_owned()))
}

fn search_columns(
    name: impl IntoElement,
    detail: impl Into<SharedString>,
    location: impl Into<SharedString>,
    header: bool,
) -> Div {
    let detail = detail.into();
    let location = location.into();
    let column = |label: SharedString, width: Option<f32>| {
        let text = caption(label.clone()).truncate();
        div()
            .min_w_0()
            .when_some(width, |column, width| column.w(gpui::relative(width)))
            .when(width.is_none(), |column| column.flex_1())
            .child(if header {
                Description::new(
                    SharedString::from(format!("search-column:{label}")),
                    Role::ColumnHeader,
                    label.to_string(),
                )
                .wrap(text)
                .into_any_element()
            } else {
                text.into_any_element()
            })
    };
    row()
        .h(px(44.))
        .w_full()
        .gap(px(8.))
        .when(header, |row| {
            row.px(px(12.)).font_weight(FontWeight::SEMIBOLD)
        })
        .child(if header {
            column("Name".into(), Some(0.38))
        } else {
            div()
                .w(gpui::relative(0.38))
                .min_w_0()
                .truncate()
                .child(name)
        })
        .child(column(detail, None))
        .child(column(location, Some(0.26)))
}

impl FileManager {
    pub(crate) fn search_contents(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
        folder_contents: Option<Div>,
    ) -> Div {
        let focus = gpui::Focusable::focus_handle(self.search.input.read(cx), cx);
        let fraction = self
            .search
            .focus_motion
            .focus(focus.is_focused(window), window);
        let capsule = rgb(CONTROL);
        let field = gpui::Rgba {
            a: fraction,
            ..rgb(crate::appearance::theme::Color::Field)
        };
        let accent = gpui::rgb(crate::appearance::selection_color(true));
        let soft = if crate::appearance::is_light() {
            0.14
        } else {
            0.30
        };
        let search = div()
            .flex_1()
            .min_w_0()
            .h(tokens::SEARCH_FIELD_HEIGHT)
            .rounded_full()
            .bg(capsule.blend(field))
            .when(fraction > 0., |search| {
                search
                    .inset_outline(
                        tokens::BORDER * fraction,
                        gpui::Rgba {
                            a: fraction,
                            ..accent
                        },
                    )
                    .shadow(vec![gpui::BoxShadow {
                        color: gpui::Rgba {
                            a: soft * fraction,
                            ..accent
                        }
                        .into(),
                        offset: gpui::point(gpui::Pixels::ZERO, gpui::Pixels::ZERO),
                        blur_radius: gpui::Pixels::ZERO,
                        spread_radius: tokens::SPACE_3 * fraction,
                    }])
            })
            .child(semantics::input(
                "file-search",
                format!("Search {}", self.place_name()),
                &self.search.input,
                cx,
                Input::new(&self.search.input)
                    .w_full()
                    .h(tokens::SEARCH_FIELD_HEIGHT)
                    .appearance(false),
            ));
        let controls = row()
            .w_full()
            .gap(px(5.))
            .px(px(8.))
            .py(px(5.))
            .child(search)
            .children(self.clear_search_control(cx));
        let shell = column()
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
            .flex_1()
            .min_h_0()
            .child(controls);
        if let Some(folder_contents) = folder_contents {
            return shell.child(folder_contents);
        }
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
                            .mx(px(12.))
                            .my(px(5.))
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
                    .wrap(caption(text).mx(px(12.)).my(px(5.))),
            );
        }
        body = body.child(
            Description::new("search-results", Role::ListBox, "Search results").wrap(
                column()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.search.results_focus)
                    .child(
                        uniform_list(
                            "match-list",
                            self.search.ranked_header_rows()
                                + self.search.work.ranked.len()
                                + 1
                                + self.search.ordinary_count(),
                            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                                range
                                    .map(|row_index| {
                                        let header = this.search.ordinary_header_row();
                                        if row_index == header {
                                            return search_columns(
                                                "Name",
                                                if recents { "Date Modified" } else { "Match" },
                                                where_label,
                                                true,
                                            )
                                            .into_any_element();
                                        }
                                        let Some(first) =
                                            row_index.checked_sub(this.search.ranked_header_rows())
                                        else {
                                            return row()
                                                .h(px(44.))
                                                .px(px(12.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child("Best Matches")
                                                .into_any_element();
                                        };
                                        let i = first - usize::from(row_index > header);
                                        let hit = this.search.hit(i);
                                        let hit_id = hit.id;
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
                                        let generation = this.search.work.generation;
                                        let active = this
                                            .search
                                            .chosen
                                            .as_ref()
                                            .is_some_and(|hit| hit.id == hit_id);
                                        let open_target = target.clone();
                                        let row = row()
                                            .id(("hit", i))
                                            .w_full()
                                            .key_context("SearchResult")
                                            .on_action(cx.listener(
                                                move |this, _: &OpenMatch, w, cx| {
                                                    if this.search.open
                                                        && this.search.work.generation == generation
                                                    {
                                                        this.open_search_result(
                                                            open_target.clone(),
                                                            w,
                                                            cx,
                                                        );
                                                    }
                                                    cx.stop_propagation();
                                                },
                                            ))
                                            .h(px(44.))
                                            .gap(px(9.))
                                            .px(px(12.))
                                            .when(i % 2 == 1, |d| d.bg(rgb(CONTROL)))
                                            .when(active, |d| {
                                                d.bg(gpui::rgb(crate::appearance::selection_color(
                                                    true,
                                                )))
                                                .text_color(gpui::rgb(
                                                    crate::appearance::selection_text(),
                                                ))
                                            })
                                            .control_feedback()
                                            .when(hit.rank.is_some() && !chat, |d| {
                                                d.child(glyph(dir, false, 18.))
                                            })
                                            .when(chat, |d| d.child(icon("chat", 18., BLUE)))
                                            .when(hit.rank.is_some(), |row| {
                                                row.child(
                                                    column()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .child(hit.title.clone()),
                                                        )
                                                        .child(
                                                            caption(hit.detail.clone()).truncate(),
                                                        ),
                                                )
                                            })
                                            .when(
                                                hit.rank.is_some() && hit.folder.is_some(),
                                                |row| {
                                                    row.child(
                                                        caption(
                                                            hit.folder.clone().unwrap_or_default(),
                                                        )
                                                        .ml_auto()
                                                        .max_w(px(180.))
                                                        .truncate(),
                                                    )
                                                },
                                            )
                                            .when(hit.rank.is_none(), |row| {
                                                row.child(search_columns(
                                                    row_name(glyph(dir, false, 18.), &hit.title),
                                                    if !recents && this.search.is_name_match(i) {
                                                        "Name".into()
                                                    } else {
                                                        hit.detail.clone()
                                                    },
                                                    hit.folder.clone().unwrap_or_default(),
                                                    false,
                                                ))
                                            });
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
                                            cx.listener(
                                                move |this, event: &gpui::ClickEvent, w, cx| {
                                                    if this.search.work.generation != generation
                                                        || !this.search.open
                                                    {
                                                        return;
                                                    }
                                                    if event.click_count() > 1 || chat {
                                                        this.open_search_result(
                                                            target.clone(),
                                                            w,
                                                            cx,
                                                        );
                                                    } else {
                                                        this.select_search_result(
                                                            hit_id,
                                                            target.clone(),
                                                            cx,
                                                        );
                                                        this.search.results_focus.focus(w);
                                                    }
                                                },
                                            ),
                                        );
                                        match menu_target {
                                            Some(path) => row
                                                .context_menu(
                                                    ("search-context-menu", hit_id),
                                                    move |m, _, _| {
                                                        crate::commands::place_menu(
                                                            m,
                                                            view.clone(),
                                                            path.clone(),
                                                            dir,
                                                        )
                                                    },
                                                )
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
            ),
        );
        let body = body.when_some(self.search_progress(cx), |body, progress| body.child(progress))
        .when(self.search.pages.partial && self.search.pages.error.is_none(), |body| {
            body.child(caption("Some items were skipped because they couldn’t be read or changed during the search.").m(px(8.)))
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
            body.child(row().px(px(8.)).gap_2().flex_wrap().child(caption(text)).child(search))
        })
        .when_some(
            self.worker_for_search()
                .filter(|_| !self.search.running && !query.trim().is_empty()),
            |body, worker| {
                let who = if worker.name == self.place_name() {
                    "the Worker".to_owned()
                } else {
                    format!("the {} Worker", worker.name)
                };
                let label = format!("Ask {who} to find “{}”", query.trim());
                body.child(Description::new("ask-to-find", Role::Button, label.clone()).press(
                    row().id("ask-search-worker").mx(px(8.)).mb(px(5.)).px(px(8.))
                        .h(px(34.)).gap(px(8.)).rounded_md().control_feedback()
                        .child(icon("sparkle", 16., BLUE))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .child(caption("Return").flex_shrink_0()),
                    cx.listener(|this, _, w, cx| this.ask_to_find(w, cx)),
                ))
            },
        );
        shell.child(self.paint_file_contents(window, body))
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
                .px(px(8.))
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
}
