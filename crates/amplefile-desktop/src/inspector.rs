//! Shared headers, cards, and disclosure rows for the two inspector tabs.
use super::*;
use crate::item_info::Measurement;
use crate::semantics::{self, Click, Description};
use accesskit::Role;
use std::rc::Rc;

fn body() -> Div {
    column().w_full().px(px(16.)).pt(px(12.)).pb(px(16.))
}

fn card() -> Div {
    column()
        .w_full()
        .rounded(px(10.))
        .bg(rgb(SIDE))
        .border_1()
        .border_color(rgb(LINE))
        .overflow_hidden()
}

fn card_row(divider: bool) -> Div {
    let vertical_padding = 5.;
    row()
        .w_full()
        .min_w_0()
        .min_h(px(34.))
        .px(px(10.))
        .py(px(vertical_padding))
        .gap(px(8.))
        .when(divider, |r| {
            with_separator(r, Placement::Top).pt(px(vertical_padding + 1.))
        })
}

fn heading(title: impl Into<SharedString>) -> Div {
    div()
        .px(px(4.))
        .mb(px(6.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}

fn header(name: String, detail: String, image: gpui::AnyElement, preview: bool) -> Div {
    let mut labels = column().min_w_0().gap(px(2.));
    let title = div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(15.))
        .child(name.clone());
    let summary = caption(detail.clone());
    let title_description = Description::new("info-heading", Role::Heading, name);

    if preview {
        labels = labels
            .w_full()
            .child(
                row()
                    .w_full()
                    .justify_center()
                    .overflow_hidden()
                    .child(title_description.wrap(title)),
            )
            .child(
                row()
                    .w_full()
                    .justify_center()
                    .overflow_hidden()
                    .child(semantics::text("info-summary", detail, summary)),
            );
    } else {
        labels = labels
            .flex_1()
            .child(title_description.wrap(title.w_full().truncate()))
            .child(semantics::text(
                "info-summary",
                detail,
                summary.w_full().truncate(),
            ));
    }
    row()
        .w_full()
        .min_w_0()
        .px(px(4.))
        .py(px(8.))
        .gap(px(10.))
        .when(preview, |v| v.flex_col())
        .child(image)
        .child(labels)
}

fn value(label: &'static str, text: String, width: f32, cx: &App) -> impl IntoElement {
    // A right-aligned unbroken path can be laid out at its intrinsic width.
    // Shape the visible prefix at the column width before aligning it.
    let width = px((width - 145.).max(24.));
    let visible = cx
        .text_system()
        .line_wrapper(
            gpui::font(crate::appearance::interface_family()),
            px(crate::appearance::text_size()),
        )
        .truncate_line(text.clone().into(), width, "…", &mut Vec::new());
    semantics::text(
        label,
        format!("{label}, {text}"),
        div()
            .id(label)
            .w(width)
            .flex_shrink_0()
            .text_right()
            .truncate()
            .child(visible)
            .tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx)),
    )
}

impl FileManager {
    pub(super) fn automation_read_notice(&self, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        if self.extras.templates_loading {
            return Some(
                Description::new("automation-load", Role::Status, "Loading Automations…")
                    .wrap(caption("Loading Automations…"))
                    .into_any_element(),
            );
        }
        let error = self.extras.templates_error.as_ref()?;
        let error = format!("Couldn’t load Automations. {error}");
        Some(
            column()
                .w_full()
                .gap(px(5.))
                .child(
                    Description::new("automation-load-error", Role::Alert, error.clone())
                        .wrap(caption(error)),
                )
                .child(
                    Button::new("retry-automations")
                        .compact()
                        .label("Try Again")
                        .accessible()
                        .on_click(cx.listener(|v, _, _, cx| v.read_templates(true, cx))),
                )
                .into_any_element(),
        )
    }

    pub(super) fn trash_info(&self, width: f32, cx: &App) -> Div {
        let count = self.trash.saved.selected.len();
        let item = self.trash.chosen().next().filter(|_| count == 1);
        let Some(item) = item else {
            return body().child(header(
                if count == 0 {
                    "Trash".into()
                } else {
                    places::item_count(count)
                },
                if count == 0 {
                    "The computer’s Trash".into()
                } else {
                    "In the Trash".into()
                },
                icon("trash", 36., BLUE).into_any_element(),
                false,
            ));
        };
        let mut details = card();
        for (i, (label, text)) in [
            ("Was in", trash::location_text(item)),
            ("Deleted", trash::deleted_text(item)),
            ("Size", trash::size_text(item)),
        ]
        .into_iter()
        .enumerate()
        {
            if label == "Deleted" && item.deleted_at.is_none() {
                continue;
            }
            details = details.child(
                card_row(i > 0)
                    .child(caption(label).flex_1())
                    .child(value(label, text, width, cx)),
            );
        }
        body()
            .gap(px(12.))
            .child(header(
                item.name.clone(),
                "In the Trash".into(),
                super::views::entry_glyph(Path::new(&item.name), item.directory, 36.)
                    .into_any_element(),
                false,
            ))
            .child(details)
            .children(if item.original_path.is_none() || !self.trash.can_restore() {
                let note = if cfg!(target_os = "macos") {
                    "Put this back from the Trash in Finder. AmpleFile can’t read where macOS recorded it came from."
                } else {
                    "Its Trash record can’t be read."
                };
                Some(semantics::text("trash-put-back-note", note, caption(note)))
            } else {
                None
            })
    }

    pub(super) fn recents_info(&self) -> Div {
        body().child(header(
            "Recents".into(),
            "Files changed in the last 30 days".into(),
            icon("history", 36., BLUE).into_any_element(),
            false,
        ))
    }

    pub(super) fn selection_info(&self) -> Div {
        let mut list = card();
        let items = self
            .rectangle_info_rows()
            .unwrap_or_else(|| self.entries.selected_rows(&self.selected, 8).collect());
        for (i, entry) in items.into_iter().enumerate() {
            list = list.child(
                card_row(i > 0)
                    .child(super::views::entry_glyph(
                        &entry.path,
                        entry.kind == EntryKind::Folder,
                        18.,
                    ))
                    .child(semantics::text(
                        ("selected-info", i),
                        entry.name.clone(),
                        div().flex_1().truncate().child(entry.name.clone()),
                    ))
                    .children(entry.size_bytes.map(|n| caption(bytes(n)).flex_shrink_0())),
            );
        }
        if self.selected.len() > 8 {
            let more = format!("{} more", self.selected.len() - 8);
            list = list.child(card_row(true).child(semantics::text(
                "selection-overflow",
                more.clone(),
                caption(more),
            )));
        }
        let selected = format!("{} Items Selected", self.selected.len());
        body()
            .child(
                Description::new("info-selection", Role::Heading, selected.clone())
                    .wrap(heading(selected)),
            )
            .child(list)
    }

    pub(super) fn entry_info(
        &mut self,
        entry: &FileEntry,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_folder = entry.kind == EntryKind::Folder;
        let detail = if let Some(kind) = self.item_info.kind.as_ref() {
            kind.clone()
        } else if is_folder {
            self.item_info
                .count
                .map_or_else(|| "Folder".into(), places::item_count)
        } else {
            kind_label(entry)
        };
        let thumbnail = self.thumbs.get(&self.state, entry, cx);
        let preview = thumbnail.is_some();
        let image = thumbnail.map_or_else(
            || super::views::entry_glyph(&entry.path, is_folder, 38.).into_any_element(),
            |image| {
                gpui::img(image)
                    .w_full()
                    .h(px(120.))
                    .object_fit(gpui::ObjectFit::Contain)
                    .into_any_element()
            },
        );
        let mut content =
            body()
                .gap(px(12.))
                .child(header(entry.name.clone(), detail, image, preview));
        let mut rows = card();
        let mut count = 0;
        for (label, text) in self
            .item_info
            .rows
            .iter()
            .filter(|(label, _)| !matches!(*label, "Permissions" | "Owner" | "Group"))
        {
            rows = rows.child(
                card_row(count > 0)
                    .justify_between()
                    .child(caption(*label).flex_shrink_0())
                    .child(value(label, text.clone(), width, cx)),
            );
            count += 1;
        }
        if is_folder {
            rows = rows.child(
                card_row(count > 0)
                    .justify_between()
                    .child(caption("Size"))
                    .child(self.size_value(&entry.path, cx)),
            );
            count += 1;
            if let Some(Measurement::Ready(size)) = self.measurement(&entry.path) {
                rows = rows.child(
                    card_row(true)
                        .justify_between()
                        .child(caption("Contains"))
                        .child(value(
                            "Contains",
                            format!(
                                "{}{}",
                                if size.complete { "" } else { "More than " },
                                places::item_count(size.items as usize)
                            ),
                            width,
                            cx,
                        )),
                );
            }
        }
        for (label, text) in self
            .item_info
            .rows
            .iter()
            .filter(|(label, _)| matches!(*label, "Permissions" | "Owner" | "Group"))
        {
            rows = rows.child(
                card_row(count > 0)
                    .justify_between()
                    .child(caption(*label).flex_shrink_0())
                    .child(value(label, text.clone(), width, cx)),
            );
            count += 1;
        }
        if count > 0 {
            content = content.child(rows);
        }
        if !self.item_info.related.is_empty() {
            let mut related = card();
            for (i, path) in self.item_info.related.iter().enumerate() {
                let directory = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| p.to_string_lossy().replace('/', " › "));
                let target = path.clone();
                let title = target.to_string_lossy().into_owned();
                related = related.child(
                    Description::new(("related-item", i), Role::Button, format!("Show {title}"))
                        .press(
                            card_row(i > 0)
                                .id(("related-file", i))
                                .control_feedback()
                                .child(super::views::entry_glyph(path, false, 18.))
                                .child(
                                    column()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .w_full()
                                                .truncate()
                                                .child(places::folder_name(path)),
                                        )
                                        .children(
                                            directory.map(|s| caption(s).w_full().truncate()),
                                        ),
                                )
                                .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx)),
                            cx.listener(move |v, _, w, cx| {
                                v.show_related_file(target.clone(), w, cx)
                            }),
                        ),
                );
            }
            content = content.child(
                Description::new("related-files", Role::Group, "Related")
                    .wrap(column().w_full().child(heading("Related")).child(related)),
            );
        }
        content
    }

    pub(super) fn size_value(&self, path: &Path, cx: &Context<Self>) -> gpui::AnyElement {
        let measurement = self.measurement(path);
        let tip = match measurement {
            Some(Measurement::Calculating) => {
                return semantics::text(
                    "folder-size",
                    "Size, Calculating…",
                    caption("Calculating…"),
                )
                .into_any_element();
            }
            Some(Measurement::Ready(size)) => {
                let text = format!(
                    "{}{}",
                    if size.complete { "" } else { "At least " },
                    bytes(size.bytes)
                );
                let value = caption(text.clone());
                if size.complete {
                    return semantics::text("folder-size", format!("Size, {text}"), value)
                        .into_any_element();
                }
                let reason = match size.stopped_by {
                    Some("time-limit") => "The time limit was reached.",
                    Some("item-limit") => "The item limit was reached.",
                    _ if size.other_volumes > 0 => "Folders on other disks were skipped.",
                    _ => "Some items couldn’t be read.",
                };
                return Description::new("folder-size", Role::Label, format!("Size, {text}"))
                    .properties(|node| node.set_description(reason))
                    .wrap(
                        value
                            .id("partial-size")
                            .tooltip(move |w, cx| Tooltip::new(reason).build(w, cx)),
                    )
                    .into_any_element();
            }
            Some(Measurement::Failed(message)) => Some(message.clone()),
            None => None,
        };
        let label = if tip.is_some() {
            "Try Again"
        } else {
            "Calculate Size"
        };
        let path = path.to_owned();
        row()
            .gap(px(5.))
            .children(tip.is_some().then(|| {
                semantics::text(
                    "folder-size",
                    "Couldn’t measure",
                    caption("Couldn’t measure"),
                )
            }))
            .child(
                Description::new("measure-folder", Role::Button, label).press(
                    div()
                        .id("measure-folder")
                        .control_feedback()
                        .rounded(px(4.))
                        .text_color(rgb(BLUE))
                        .child(label)
                        .when_some(tip, |v, msg| {
                            v.tooltip(move |w, cx| Tooltip::new(msg.clone()).build(w, cx))
                        }),
                    cx.listener(move |this, _, w, cx| {
                        this.measure(path.clone(), cx);
                        // The button is replaced by a status label during measurement.
                        if this.search.has_query {
                            this.search.input.update(cx, |input, cx| input.focus(w, cx));
                        } else {
                            this.focus.focus(w);
                        }
                    }),
                ),
            )
            .into_any_element()
    }

    pub(super) fn history_contents(&self, cx: &Context<Self>) -> Stateful<Div> {
        let mut list = body().id("history").flex_1().min_h_0().overflow_y_scroll();
        let receipt = self.visible_worker_receipt().map(|receipt| {
            let count = receipt.count();
            let title = format!("The Worker changed {}", places::item_count(count));
            let mut receipt_card = card().mb(px(16.)).child(
                card_row(false).child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .child(semantics::text(
                            "receipt-title",
                            title.clone(),
                            div()
                                .w_full()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        ))
                        .child(semantics::text(
                            "receipt-summary",
                            receipt.summary(),
                            caption(receipt.summary()).w_full().truncate(),
                        ))
                        .child(semantics::text(
                            "receipt-time",
                            receipt.time_label(),
                            caption(receipt.time_label()),
                        )),
                ),
            );
            for (i, (file, verb)) in receipt.files().take(4).enumerate() {
                let name = places::folder_name(file);
                let missing = verb == "Removed";
                let label = if missing { "Changed" } else { verb };
                let line = card_row(true)
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .child(caption(label).flex_shrink_0());
                if missing {
                    receipt_card = receipt_card.child(semantics::text(
                        ("removed", i),
                        format!("{label} {name}"),
                        line,
                    ));
                } else {
                    let path = file.to_owned();
                    receipt_card = receipt_card.child(
                        Description::new(
                            ("receipt-item", i),
                            Role::Button,
                            format!("{verb} {name}"),
                        )
                        .press(
                            line.id(("receipt-file", i)).control_feedback(),
                            cx.listener(move |v, _, w, cx| {
                                if v.visible_worker_receipt().is_some_and(|receipt| {
                                    receipt
                                        .files()
                                        .take(4)
                                        .any(|(file, verb)| file == path && verb != "Removed")
                                }) {
                                    v.reveal_inspected_file(&path, w, cx)
                                }
                            }),
                        ),
                    );
                }
            }
            if count > 4 {
                let more = format!("and {} more, marked in the list", count - 4);
                receipt_card = receipt_card.child(semantics::text(
                    "receipt-more",
                    more.clone(),
                    card_row(true).child(caption(more)),
                ));
            }
            let undo = receipt.before_checkpoint_id.clone();
            let done = undo.clone();
            let receipt_card = receipt_card.child(
                card_row(true)
                    .justify_end()
                    .child(
                        Description::new("receipt-undo", Role::Button, "Undo").press(
                            text_button("undo-worker-turn", "Undo").h(px(24.)),
                            cx.listener(move |v, _, w, cx| {
                                if v.visible_worker_receipt()
                                    .is_some_and(|receipt| receipt.before_checkpoint_id == undo)
                                {
                                    v.undo_worker_interval(w, cx)
                                }
                            }),
                        ),
                    )
                    .child(
                        Description::new("receipt-done", Role::Button, "Done").press(
                            text_button("dismiss-worker-turn", "Done").h(px(24.)),
                            cx.listener(move |v, _, _, cx| {
                                if v.visible_worker_receipt()
                                    .is_some_and(|receipt| receipt.before_checkpoint_id == done)
                                {
                                    v.dismiss_worker_receipt(cx)
                                }
                            }),
                        ),
                    ),
            );
            crate::motion::receipt(receipt_card, receipt.after_checkpoint_id.clone())
        });
        list = list.child(crate::motion::chat::BlockFold {
            id: "worker-receipt-slot".into(),
            rows: receipt,
            kind: crate::motion::chat::FoldKind::Receipt,
        });
        if self.chat.history_loading {
            return list.child(
                Description::new("history-loading", Role::Status, "Loading History…")
                    .wrap(caption("Loading History…")),
            );
        }
        let file = self.history_file().is_some();
        let name = if file { "Versions" } else { "Changes" };
        list = list
            .child(Description::new("history-heading", Role::Heading, name).wrap(heading(name)));
        if let Some(error) = &self.chat.history_read_error {
            let message = format!("Couldn’t load {name}. {error}");
            return list
                .child(
                    Description::new("history-error", Role::Alert, message.clone())
                        .wrap(caption(message)),
                )
                .child(
                    Description::new("retry-history", Role::Button, "Try Again").press(
                        text_button("retry-history", "Try Again"),
                        cx.listener(|v, _, _, cx| v.show_history(cx)),
                    ),
                );
        }
        if self.chat.history.is_empty() {
            let empty = if file {
                "No earlier versions yet."
            } else {
                "No changes yet."
            };
            return list.child(semantics::text(
                "history-empty",
                empty,
                caption(empty).px(px(4.)),
            ));
        }
        let mut rows = card();
        for (i, item) in self
            .chat
            .history
            .iter()
            .take(self.chat.visible_history())
            .enumerate()
        {
            let detail = if item.date.is_empty() {
                item.detail.clone()
            } else {
                format!("{} · {}", item.date, item.detail)
            };
            let mut line =
                card_row(i > 0)
                    .child(icon("history", 16., MUTED))
                    .child(semantics::text(
                        ("history-item", i),
                        format!("{} · {detail}", item.title),
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(item.title.clone()))
                            .child(caption(detail).truncate()),
                    ));
            if let Some(restore) = item.restore.clone() {
                let action = text_button(("restore-history", i), item.label)
                    .h(px(23.))
                    .px(px(7.))
                    .flex_shrink_0();
                let mut name = format!("{} {}", item.label, item.title);
                if item.label == "Undo" && !item.date.is_empty() {
                    name.push_str(", ");
                    name.push_str(&item.date);
                }
                let desc = Description::new(("restore-history", i), Role::Button, name);
                let control = if self.chat.restoring {
                    desc.properties(|node| node.set_disabled())
                        .wrap(action.opacity(0.5))
                        .into_any_element()
                } else {
                    desc.press(
                        action,
                        cx.listener(move |v, _, w, cx| v.restore_history(restore.clone(), w, cx)),
                    )
                    .into_any_element()
                };
                line = line.child(control);
            } else {
                line = line.child(
                    caption(item.label)
                        .flex_shrink_0()
                        .px(px(6.))
                        .rounded(px(4.))
                        .bg(rgb(CONTROL)),
                );
            }
            rows = rows.child(line);
        }
        if let Some(label) = self.chat.history_disclosure() {
            rows = rows.child(
                Description::new("history-disclosure", Role::Button, label.clone())
                    .properties(|node| node.set_expanded(self.chat.history_expanded))
                    .press(
                        card_row(true)
                            .id("more-history")
                            .control_feedback()
                            .justify_center()
                            .text_color(rgb(BLUE))
                            .child(label),
                        cx.listener(|v, _, _, cx| v.toggle_history(cx)),
                    ),
            );
        }
        list.child(rows)
    }
}

impl FileManager {
    pub(crate) fn current_folder_has_item_details(&self, cx: &App) -> bool {
        match &self.folder {
            Some(folder) => folder.root != self.path,
            None => {
                self.can_connect_here(cx)
                    && !self.standard.iter().any(|(path, ..)| path == &self.path)
                    && !Self::added_places(cx).any(|path| path == &self.path)
            }
        }
    }

    pub(crate) fn can_connect_here(&self, cx: &App) -> bool {
        self.path.parent().is_some()
            && !crate::drives::DriveInventory::rows(cx)
                .iter()
                .any(|drive| drive.mount_point.as_ref() == Some(&self.path))
    }

    pub(crate) fn setup_ai_needed(&self) -> bool {
        self.extras.worker_configured == Some(false)
    }

    pub(crate) fn read_worker_setup(&mut self, cx: &mut Context<Self>) {
        if self.agent {
            return;
        }
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            let host = amplefile_host::HostClient::launch(&state)?;
            let catalog = host.model_catalog(false)?;
            Ok::<_, std::io::Error>(
                host.model_preferences()?
                    .resolve(None, None, &catalog)
                    .is_ok(),
            )
        });
        cx.spawn(async move |view, cx| {
            let configured = work.await.unwrap_or(false);
            let _ = view.update(cx, |view, cx| {
                view.extras.worker_configured = Some(configured);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_panel_ai_setup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        crate::settings::connect_your_ai(self, w, cx);
    }

    pub(super) fn connect_card(&self, cx: &Context<Self>) -> Option<Div> {
        if self.folder.is_some() || self.agent || self.special.is_some() || self.loading {
            return None;
        }
        let connectable = self.can_connect_here(cx);
        let setup = self.setup_ai_needed();
        if !connectable && !setup {
            return None;
        }
        let explanation = if connectable {
            "Connect this folder to add a Worker and History."
        } else {
            "Set up an AI agent app to message Workers."
        };
        Some(
            card()
                .mx(px(16.))
                .p(px(12.))
                .gap(px(10.))
                .items_center()
                .child(semantics::text(
                    "connect-folder-explanation",
                    explanation,
                    caption(explanation).text_center().max_w(px(175.)),
                ))
                .child(
                    row()
                        .justify_center()
                        .flex_wrap()
                        .gap(px(7.))
                        .when(connectable, |row| {
                            row.child(
                                Button::file_manager("connect")
                                    .label("Connect This Folder")
                                    .accessible()
                                    .when(
                                        self.visible_tour() == Some(tour::Step::Connect),
                                        |button| button.accessible_parent(tour::dialog_id()),
                                    )
                                    .compact()
                                    .primary()
                                    .relative()
                                    .children(self.tour.mark(tour::Step::Connect, cx))
                                    .on_click(cx.listener(|view, _, w, cx| view.connect(w, cx))),
                            )
                        })
                        .when(setup, |row| {
                            row.child(
                                Button::file_manager("setup-unconnected-ai")
                                    .label("Set Up AI…")
                                    .accessible()
                                    .compact()
                                    .on_click(cx.listener(|view, _, w, cx| {
                                        view.open_panel_ai_setup(w, cx)
                                    })),
                            )
                        }),
                ),
        )
    }

    pub(super) fn setup_offer_card(&self, cx: &Context<Self>) -> Div {
        div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(px(12.))
            .mt(px(12.))
            .child(
                card()
                    .p(px(12.))
                    .gap(px(8.))
                    .child("Set Up This Folder")
                    .child(caption(
                        "Your Worker can look this folder over, organize it, and give it a look that fits.",
                    ))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                Button::file_manager("setup-worker")
                                    .compact()
                                    .primary()
                                    .label("Set Up for Me")
                                    .accessible()
                                    .on_click(cx.listener(|v, _, w, cx| v.answer_setup(true, w, cx))),
                            )
                            .child(
                                Button::file_manager("dismiss-worker-setup")
                                    .compact()
                                    .label("No Thanks")
                                    .accessible()
                                    .on_click(cx.listener(|v, _, w, cx| v.answer_setup(false, w, cx))),
                            ),
                    ),
            )
    }

    pub(super) fn smart_search_tile(&self, cx: &Context<Self>) -> Button {
        let phase = crate::panel_search::Phase::with_activity(
            self.smart.status.as_ref(),
            self.smart.error.is_some(),
            &self.smart.activity,
        );
        Button::new("smart-search")
            .flex_1()
            .h(px(52.))
            .compact()
            .tooltip(phase.tile())
            .accessible_as(
                Role::Button,
                if matches!(phase, crate::panel_search::Phase::Off) {
                    phase.tile().to_owned()
                } else {
                    format!("Smart Search: {}", phase.label())
                },
            )
            .child(
                column()
                    .items_center()
                    .gap(px(2.))
                    .child(phase.mark("info-search-ring"))
                    .child(caption(phase.tile())),
            )
            .on_click(cx.listener(|view, _, _, cx| view.open_smart_search(cx)))
    }

    pub(super) fn inspector_tabs(
        &self,
        width: f32,
        thumb: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let segment = (width - 4.) * 0.5;
        let tabs = row()
            .relative()
            .w(px(width))
            .h(px(29.))
            .bg(rgb(CONTROL))
            .rounded(px(7.))
            .p(px(2.))
            .child(
                div()
                    .absolute()
                    .left(px(2. + segment * thumb))
                    .top(px(2.))
                    .bottom(px(2.))
                    .w(px(segment))
                    .rounded(px(5.))
                    .bg(rgb(ACTIVE)),
            );
        let tabs = [("Info", false), ("History", true)].into_iter().fold(
            tabs,
            |tabs, (label, history)| {
                let focus = &self.inspector_focus[usize::from(history)];
                let selected = history == (self.chat.tab == PanelTab::History);
                let click: Click = Rc::new(cx.listener(move |view, _, w, cx| {
                    view.focus_inspector_tab(history, w, cx);
                }));
                tabs.child(
                    Description::new(("inspector-tab", usize::from(history)), Role::Tab, label)
                        .focused_with(focus.clone())
                        .properties(|node| node.set_selected(selected))
                        .click(click.clone())
                        .wrap(
                            row()
                                .id(label)
                                .relative()
                                .track_focus(focus)
                                .tab_stop(selected)
                                .flex_1()
                                .h_full()
                                .justify_center()
                                .rounded(px(5.))
                                .map(|tab| {
                                    if selected {
                                        tab.transition_feedback(
                                            110,
                                            Some(crate::controls::FILE_MANAGER_PRESS_SCALE),
                                        )
                                    } else {
                                        tab.file_manager_feedback(None)
                                    }
                                })
                                .focus(|tab| tab.border_1().border_color(rgb(BLUE)))
                                .children(
                                    history
                                        .then(|| self.tour.mark(tour::Step::History, cx))
                                        .flatten(),
                                )
                                .child(label)
                                .on_click(move |event, w, cx| click(event, w, cx))
                                .on_key_down(cx.listener(
                                    move |view, event: &gpui::KeyDownEvent, w, cx| {
                                        if event.keystroke.modifiers.modified() {
                                            return;
                                        }
                                        match event.keystroke.key.as_str() {
                                            "left" | "right" => {
                                                view.focus_inspector_tab(!history, w, cx)
                                            }
                                            "home" => view.focus_inspector_tab(false, w, cx),
                                            "end" => view.focus_inspector_tab(true, w, cx),
                                            "enter" | "space" => {
                                                view.focus_inspector_tab(history, w, cx)
                                            }
                                            _ => return,
                                        }
                                        cx.stop_propagation();
                                    },
                                )),
                        ),
                )
            },
        );
        Description::new("inspector-tabs", Role::TabList, "Panel").wrap(tabs)
    }

    pub(crate) fn focus_inspector_tab(
        &mut self,
        history: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_folder_panel(history, w, cx);
        self.inspector_focus[usize::from(history)].focus(w);
    }
}
