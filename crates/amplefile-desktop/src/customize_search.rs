use super::*;
use crate::appearance::theme::Color;

impl Customize {
    pub(super) fn read_search(&mut self, cx: &mut Context<Self>) {
        self.search_revision += 1;
        let revision = self.search_revision;
        let state = self.state.clone();
        let folder = self.folder.clone();
        let read = cx
            .background_executor()
            .spawn(async move { smart_search_status(&state, &folder) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |s, cx| {
                if revision == s.search_revision {
                    s.search_error = result.as_ref().err().map(ToString::to_string);
                    s.search = result.ok();
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn change_search(
        &mut self,
        mode: Option<SmartSearchMode>,
        pictures: Option<bool>,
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
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |s, cx| {
                s.search_saving = false;
                s.search_error = result.as_ref().err().map(ToString::to_string);
                cx.notify();
            });
            if result.is_ok() {
                let _ = cx.update(crate::smart_search::changed);
            }
        })
        .detach();
        cx.notify();
    }
    pub(super) fn toggle_search(&mut self, pictures: bool, cx: &mut Context<Self>) {
        let Some(status) = self.search.as_ref().filter(|s| s.master_enabled) else {
            return;
        };
        if pictures {
            if status.enabled {
                self.change_search(None, Some(!status.pictures), cx);
            }
        } else {
            self.change_search(
                Some(if status.enabled {
                    SmartSearchMode::Off
                } else {
                    SmartSearchMode::On
                }),
                None,
                cx,
            );
        }
    }
    pub(super) fn search_section(&self, cx: &Context<Self>) -> gpui::Div {
        let mut section = div().flex().flex_col().gap(px(7.));
        if let Some(status) = self.search.as_ref().filter(|s| s.master_enabled) {
            let enabled = status.enabled;
            let pictures = status.pictures;
            section = section
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Smart Search"),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child("Smart Search for This Folder")
                        .child(crate::controls::toggle_switch(
                            "folder-index",
                            enabled,
                            self.search_saving,
                            cx.listener(move |s, _, _, cx| s.toggle_search(false, cx)),
                        )),
                );
            if enabled {
                section = section.child(self.search_status(status, cx));
                section = section
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child("Read Text in Pictures and Scans")
                            .child(crate::controls::toggle_switch(
                                "folder-pictures",
                                pictures,
                                self.search_saving,
                                cx.listener(move |s, _, _, cx| s.toggle_search(true, cx)),
                            )),
                    )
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
                    .compact()
                    .label("Try Again")
                    .on_click(cx.listener(|s, _, _, cx| s.read_search(cx))),
            );
        }
        section
    }
    fn search_status(&self, status: &SmartSearchStatus, cx: &Context<Self>) -> gpui::Div {
        use crate::panel_search::Phase;
        use gpui_component::{Disableable as _, h_flex, v_flex};
        let phase = Phase::for_status(Some(status), self.search_error.is_some());
        let action = match phase {
            Phase::Paused => Some(("Resume", SmartSearchMode::On)),
            Phase::Waiting | Phase::Reading => Some(("Pause", SmartSearchMode::Paused)),
            Phase::Unavailable => Some(("Try Again", SmartSearchMode::On)),
            _ => None,
        };
        let mut body = v_flex().gap(px(6.)).child(
            h_flex()
                .gap(px(6.))
                .child(phase.mark())
                .child(div().flex_1().child(phase.label()))
                .children(action.map(|(label, mode)| {
                    Button::new("search-phase-action")
                        .label(label)
                        .compact()
                        .disabled(self.search_saving)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.change_search(Some(mode), None, cx)
                        }))
                })),
        );
        if matches!(phase, Phase::Reading)
            && let (Some(done), Some(pending)) = (status.files, status.pending)
            && done + pending > 0
        {
            body = body
                .child(crate::views::caption(format!(
                    "{done} of {}",
                    done + pending
                )))
                .child(
                    div()
                        .h(px(4.))
                        .w_full()
                        .rounded_full()
                        .bg(rgb(Color::ButtonHover))
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(done as f32 / (done + pending) as f32))
                                .rounded_full()
                                .bg(rgb(Color::AccentText)),
                        ),
                );
        }
        body = body.child(
            Button::new("search-details")
                .compact()
                .label("Details")
                .on_click(cx.listener(|view, _, _, cx| {
                    view.search_details = !view.search_details;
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
                .children(
                    status.pending.filter(|n| *n != 0).map(|count| {
                        crate::views::caption(format!("{count} Files Need Attention"))
                    }),
                )
                .child(
                    Button::new("search-technical-details")
                        .compact()
                        .label("Technical Details")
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
}
