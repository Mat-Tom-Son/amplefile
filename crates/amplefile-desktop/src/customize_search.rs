use super::*;
use crate::{
    appearance::theme::Color,
    panel_search::{Phase, poll_interval, read_folder},
};
use amplefile_core::{INDEX_ATTENTION_PAGE_SIZE, IndexAttention, smart_search_attention};
use std::io;

#[derive(Default)]
pub(super) struct Attention {
    offset: usize,
    shown: bool,
    ticket: u64,
    loading: bool,
    page: Option<io::Result<IndexAttention>>,
}

impl Customize {
    pub(super) fn read_search(&mut self, cx: &mut Context<Self>) {
        self.search_revision += 1;
        let revision = self.search_revision;
        let state = self.state.clone();
        let folder = self.folder.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let (state, folder) = (state.clone(), folder.clone());
                let result = cx
                    .background_executor()
                    .spawn(async move { read_folder(&state, &folder) })
                    .await;
                let interval = this.update(cx, |s, cx| {
                    if revision != s.search_revision {
                        return None;
                    }
                    let error = result.as_ref().err().map(ToString::to_string);
                    let (status, activity) = match result {
                        Ok((status, activity)) => (Some(status), activity),
                        Err(_) => (None, IndexActivity::default()),
                    };
                    let changed = s.search.as_ref().and_then(|s| s.last_sync_at.as_ref())
                        != status.as_ref().and_then(|s| s.last_sync_at.as_ref());
                    let interval = status.as_ref().and_then(|s| poll_interval(s, &activity));
                    if s.search != status
                        || s.search_activity != activity
                        || s.search_error != error
                    {
                        s.search = status;
                        s.search_activity = activity;
                        s.search_error = error;
                        if changed && s.search_details {
                            s.read_attention(s.search_attention.offset, cx);
                        }
                        cx.notify();
                    }
                    interval
                });
                let Ok(Some(interval)) = interval else {
                    break;
                };
                cx.background_executor().timer(interval).await;
            }
        })
        .detach();
    }
    fn read_attention(&mut self, offset: usize, cx: &mut Context<Self>) {
        let attention = &mut self.search_attention;
        attention.ticket += 1;
        let ticket = attention.ticket;
        attention.offset = offset;
        attention.loading = true;
        let (state, folder) = (self.state.clone(), self.folder.clone());
        let read = cx
            .background_executor()
            .spawn(async move { smart_search_attention(&state, &folder, offset) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |s, cx| {
                let attention = &mut s.search_attention;
                if attention.ticket == ticket {
                    attention.loading = false;
                    attention.page = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn change_search(
        &mut self,
        mode: Option<SmartSearchMode>,
        pictures: Option<bool>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_saving {
            return;
        }
        self.search_saving = true;
        let state = self.state.clone();
        let folder = self.folder.id.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.window_action(WindowAction::ConfigureSmartSearch {
                folder,
                mode,
                pictures,
            })
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.search_saving = false;
                s.search_error = result.as_ref().err().map(ToString::to_string);
                if result.is_ok() {
                    crate::smart_search::changed(cx);
                } else {
                    s.cancel_pending_close();
                }
                s.close_if_saved(w, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn toggle_search(&mut self, pictures: bool, w: &Window, cx: &mut Context<Self>) {
        let Some(status) = self.search.as_ref().filter(|s| s.master_enabled) else {
            return;
        };
        if pictures {
            if status.enabled {
                self.change_search(None, Some(!status.pictures), w, cx);
            }
        } else {
            self.change_search(
                Some(if status.enabled {
                    SmartSearchMode::Off
                } else {
                    SmartSearchMode::On
                }),
                None,
                w,
                cx,
            );
        }
    }

    fn search_switch(
        &self,
        label: &'static str,
        id: &'static str,
        checked: bool,
        pictures: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let disabled = self.search_saving;
        crate::semantics::Description::new(id, accesskit::Role::Switch, label)
            .properties(|node| {
                node.set_toggled(checked.into());
                if disabled {
                    node.set_disabled();
                }
            })
            .click(std::rc::Rc::new(cx.listener(move |view, _, w, cx| {
                view.toggle_search(pictures, w, cx)
            })))
            .wrap(crate::controls::toggle_switch(
                id,
                checked,
                disabled,
                cx.listener(move |view, _, w, cx| view.toggle_search(pictures, w, cx)),
            ))
    }

    pub(super) fn search_section(&self, cx: &Context<Self>) -> gpui::Div {
        let mut section = div().flex().flex_col().gap(SPACE_7);
        if let Some(status) = self.search.as_ref().filter(|s| s.master_enabled) {
            let enabled = status.enabled;
            let pictures = status.pictures;
            let index_label = "Smart Search for This Folder";
            let pictures_label = "Read Text in Pictures and Scans";
            section =
                section
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Smart Search"),
                    )
                    .child(div().flex().justify_between().child(index_label).child(
                        self.search_switch(index_label, "folder-index", enabled, false, cx),
                    ));
            if enabled {
                section = section.child(self.search_status(status, cx));
                section = section
                    .child(div().flex().justify_between().child(pictures_label).child(
                        self.search_switch(pictures_label, "folder-pictures", pictures, true, cx),
                    ))
                    .child(
                        div()
                            .text_color(rgb(Color::TextMuted))
                            .child("Finds words in photos, screenshots, and scanned PDFs."),
                    );
            }
        }
        if let Some(error) = &self.search_error {
            section = section.child(error.clone()).child(
                Button::new("retry-folder-index")
                    .design(ButtonSize::Compact)
                    .compact()
                    .label("Try Again")
                    .accessible()
                    .on_click(cx.listener(|s, _, _, cx| s.read_search(cx))),
            );
        }
        section
    }
    fn search_status(&self, status: &SmartSearchStatus, cx: &Context<Self>) -> gpui::Div {
        use gpui_component::{Disableable as _, h_flex, v_flex};
        let phase = Phase::with_activity(
            Some(status),
            self.search_error.is_some(),
            &self.search_activity,
        );
        let action = match phase {
            Phase::Unavailable | Phase::WatchUnavailable => {
                Some(("Try Again", SmartSearchMode::On))
            }
            Phase::Paused => Some(("Resume", SmartSearchMode::On)),
            Phase::Battery if status.mode == "paused" => Some(("Resume", SmartSearchMode::On)),
            Phase::Waiting
            | Phase::Queued
            | Phase::Reserved
            | Phase::Running(_)
            | Phase::Pending => Some(("Pause", SmartSearchMode::Paused)),
            _ => None,
        };
        let mut body = v_flex().gap(SPACE_6).child(
            h_flex()
                .gap(SPACE_6)
                .child(phase.mark("customize-search-ring"))
                .child(div().flex_1().child(phase.label()))
                .children(action.map(|(label, mode)| {
                    Button::new("search-phase-action")
                        .design(ButtonSize::Compact)
                        .label(label)
                        .accessible()
                        .compact()
                        .disabled(self.search_saving)
                        .on_click(cx.listener(move |view, _, w, cx| {
                            view.change_search(Some(mode), None, w, cx)
                        }))
                })),
        );
        if let Some(progress) =
            crate::settings::search_page::running_progress(phase, status.progress.clone())
        {
            let text = crate::settings::search_page::progress_text(&progress);
            body = body
                .child(crate::settings::search_page::progress_bar(
                    self.folder.id.clone(),
                    phase.label().to_owned(),
                    progress,
                ))
                .children(text.map(|text| {
                    crate::semantics::text(
                        "folder-search-progress-text",
                        text.clone(),
                        crate::views::caption(text),
                    )
                }));
        }
        let details = self.search_details;
        body = body.child(
            Button::new("search-details")
                .design(ButtonSize::Compact)
                .compact()
                .label(if details { "Hide Details" } else { "Details" })
                .accessible()
                .accessible_properties(move |node| node.set_expanded(details))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.search_details = !view.search_details;
                    if view.search_details {
                        view.read_attention(0, cx);
                    }
                    cx.notify();
                })),
        );
        if self.search_details {
            body = body
                .children(
                    status
                        .files
                        .map(|count| crate::views::caption(format!("{count} Searchable Files"))),
                )
                .child(self.search_issues(cx))
                .child(
                    Button::new("search-technical-details")
                        .design(ButtonSize::Compact)
                        .compact()
                        .label("Technical Details")
                        .accessible()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.search_technical = !view.search_technical;
                            cx.notify();
                        })),
                );
            if self.search_technical {
                body = body
                    .child(crate::views::caption(format!(
                        "Ranking: {}",
                        status.ranking
                    )))
                    .children(
                        status
                            .last_sync_at
                            .as_ref()
                            .map(|time| crate::views::caption(format!("Last sync: {time}"))),
                    );
            }
        }
        body
    }

    fn search_issues(&self, cx: &Context<Self>) -> gpui::Div {
        use crate::{
            settings::search_page::reason,
            views::{caption, column, row},
        };
        let attention = &self.search_attention;
        let mut body = column().gap(SPACE_5);
        if attention.loading {
            return body.child(caption("Loading File Issues…"));
        }
        let Some(page) = &attention.page else {
            return body;
        };
        let page = match page {
            Ok(page) if page.total > 0 => page,
            Ok(_) => return body,
            Err(error) => {
                return body
                    .child(caption(format!("Couldn’t read the file list. {error}")))
                    .child(
                        Button::new("retry-search-files")
                            .design(ButtonSize::Compact)
                            .compact()
                            .label("Try Again")
                            .accessible()
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.read_attention(v.search_attention.offset, cx)
                            })),
                    );
            }
        };
        let shown = attention.shown;
        body = body
            .child(caption(format!(
                "{} {} attention.",
                page.total,
                if page.total == 1 {
                    "file needs"
                } else {
                    "files need"
                },
            )))
            .children(
                page.reasons
                    .iter()
                    .map(|(key, count)| caption(format!("{count} · {}", reason(key)))),
            )
            .child(
                Button::new("search-file-issues")
                    .design(ButtonSize::Compact)
                    .compact()
                    .label(if shown { "Hide Files" } else { "Show Files" })
                    .accessible()
                    .accessible_properties(move |node| node.set_expanded(shown))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.search_attention.shown = !v.search_attention.shown;
                        cx.notify();
                    })),
            );
        if !shown {
            return body;
        }
        body = body.children(page.entries.iter().enumerate().filter_map(|(index, file)| {
            let path = Path::new(&file.path);
            if !path
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
            {
                return None;
            }
            let target = self.folder.root.join(path);
            Some(
                row()
                    .justify_between()
                    .gap(SPACE_6)
                    .child(
                        Button::new(("search-issue", index))
                            .compact()
                            .ghost()
                            .tooltip(file.path.clone())
                            .accessible_as(accesskit::Role::Button, file.path.clone())
                            .child(caption(file.path.clone()).truncate())
                            .on_click(cx.listener(move |_, _, w, cx| {
                                crate::window_book::reveal_file(target.clone(), w, cx)
                            })),
                    )
                    .child(caption(reason(&file.reason))),
            )
        }));
        for (label, offset) in [
            (
                "Previous Files",
                attention.offset.checked_sub(INDEX_ATTENTION_PAGE_SIZE),
            ),
            (
                "More Files",
                Some(attention.offset + INDEX_ATTENTION_PAGE_SIZE).filter(|&i| i < page.total),
            ),
        ] {
            if let Some(offset) = offset {
                body = body.child(
                    Button::new(label)
                        .design(ButtonSize::Compact)
                        .compact()
                        .label(label)
                        .accessible()
                        .on_click(cx.listener(move |v, _, _, cx| v.read_attention(offset, cx))),
                );
            }
        }
        body
    }
}
