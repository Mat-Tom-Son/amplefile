//! Shared headers, cards, and disclosure rows for the two inspector tabs.
use super::*;
use crate::item_info::Measurement;
use crate::semantics::{self, Click, Description};
use accesskit::Role;
use amplefile_desktop::ui::{Card, FolderHeader, InfoRow, ItemInfo};
use gpui::{Pixels, Stateful};
use std::rc::Rc;

fn body() -> Div {
    ItemInfo::body()
}

pub(super) fn page_scroll(
    id: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> gpui::ScrollHandle {
    window
        .use_keyed_state(id, cx, |_, _| gpui::ScrollHandle::new())
        .read(cx)
        .clone()
}

/// Keep one scroll owner for the entire page. Its contents need their natural
/// height so a card's rounded clip never cuts off a row inside the viewport.
pub(super) fn page(
    id: &'static str,
    content: Stateful<Div>,
    scroll: gpui::ScrollHandle,
    focus: FocusHandle,
) -> Div {
    crate::controls::scroll_pane(id, content, &scroll, focus, rgb(INSPECT))
}

fn card() -> Div {
    Card::render(crate::appearance::ui(), std::iter::empty::<Div>()).w_full()
}

fn card_row(divider: bool) -> Div {
    let ui = crate::appearance::ui();
    InfoRow::layout(ui)
        .min_w_0()
        .border_b(Pixels::ZERO)
        .when(divider, |row| row.border_t(tokens::HAIRLINE))
}

fn heading(title: impl Into<SharedString>) -> Div {
    div()
        .px(tokens::SPACE_4)
        .mb(tokens::SPACE_6)
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}

fn header(name: String, detail: String, image: gpui::AnyElement, preview: bool) -> Div {
    let ui = crate::appearance::ui();
    let tooltip = name.clone();
    let title = ItemInfo::title(ui, name.clone(), preview)
        .font_family(crate::appearance::interface_semibold_family())
        .id("info-title")
        .tooltip(move |_, cx| crate::controls::tooltip(tooltip.clone(), cx));
    let summary = ItemInfo::summary(ui, detail.clone(), preview);
    let labels = column()
        .w_full()
        .min_w_0()
        .when(!preview, |labels| labels.flex_auto())
        .child(Description::new("info-heading", Role::Heading, name).wrap(title))
        .child(semantics::text("info-summary", detail, summary));
    let image = if preview {
        image
    } else {
        div().flex_shrink_0().child(image).into_any_element()
    };
    ItemInfo::header(preview).child(image).child(labels)
}

fn value(label: &'static str, text: String) -> impl IntoElement {
    let ui = crate::appearance::ui();
    let visible = ui
        .ellipsis(text.clone(), tokens::Text::Body)
        .text_right()
        .flex_1();
    semantics::text(
        label,
        format!("{label}, {text}"),
        visible
            .id(label)
            .tooltip(move |_, cx| crate::controls::tooltip(text.clone(), cx)),
    )
}

impl FileManager {
    pub(super) fn folder_heading(
        &self,
        connected: bool,
        pane: &gpui::ScrollHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> (Div, FolderHeader, Pixels) {
        let ui = crate::appearance::ui();
        let full = (FolderHeader::FULL, ui.metrics.tile());
        let state = window
            .use_keyed_state("info-folder-header", cx, move |_, _| {
                Rc::new(std::cell::Cell::new(full))
            })
            .read(cx)
            .clone();
        let (layout, tile_height) = if connected { state.get() } else { full };
        let style = self
            .nav
            .folder
            .as_ref()
            .filter(|_| connected)
            .and_then(|f| self.sidebar.styles.get(&f.id));
        let name = self.nav.place_name();
        let title = ui
            .hinted_label("folder-heading-label", name.clone(), tokens::Text::Title)
            .font_weight(FontWeight::SEMIBOLD)
            .font_family(crate::appearance::interface_semibold_family());
        let heading = Description::new("folder-info-heading", Role::Heading, name);
        let content = column().w_full().min_w_0();
        let header = if let Some(height) = layout.thumbnail {
            let size = tokens::INFO_FOLDER_ART * (height / tokens::INFO_THUMBNAIL_FRAME);
            content
                .child(ItemInfo::thumbnail(file_folder_art(connected, style, size)).h(height))
                .child(heading.wrap(title.w_full().mt(tokens::SPACE_8).text_center()))
        } else {
            let size = ui.metrics.line(tokens::Text::Title);
            content.child(
                heading.wrap(
                    row()
                        .w_full()
                        .min_w_0()
                        .justify_center()
                        .gap(tokens::SPACE_7)
                        .child(file_folder_art(connected, style, size))
                        .child(title),
                ),
            )
        };
        if !connected {
            return (header, layout, tile_height);
        }
        let has_section = !self.inspector.folder_panel.templates.is_empty();
        let pane = pane.clone();
        let header = header.on_children_prepainted(move |_, w, _| {
            let Some(page) = pane.bounds_for_item(0) else {
                return;
            };
            let viewport = pane.bounds().size.height;
            let next = (
                layout.fit(viewport, page.size.height, has_section),
                FolderHeader::tile_height(viewport, ui.metrics, has_section),
            );
            if state.replace(next) != next {
                let view = w.current_view();
                w.on_next_frame(move |_, cx| cx.notify(view));
            }
        });
        (header, layout, tile_height)
    }

    pub(super) fn automation_read_notice(&self, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        if self.inspector.folder_panel.templates_loading
            && self.inspector.folder_panel.templates.is_empty()
        {
            return Some(
                Description::new("automation-load", Role::Status, "Loading Automations…")
                    .wrap(caption("Loading Automations…"))
                    .into_any_element(),
            );
        }
        let error = self.inspector.folder_panel.templates_error.as_ref()?;
        let error = format!("Couldn’t load Automations. {error}");
        Some(
            column()
                .w_full()
                .gap(tokens::SPACE_5)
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

    pub(super) fn trash_info(&self) -> Div {
        let count = self.browser.trash.saved.selected.len();
        let item = self.browser.trash.chosen().next().filter(|_| count == 1);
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
                icon("place-trash", f32::from(tokens::INFO_PLACE_ICON), BLUE).into_any_element(),
                false,
            ));
        };
        let mut details = card();
        for (label, text) in [
            ("Was in", trash::location_text(item)),
            ("Deleted", trash::deleted_text(item)),
            ("Size", trash::size_text(item)),
        ] {
            if label == "Deleted" && item.deleted_at.is_none() {
                continue;
            }
            details = details.child(
                card_row(label != "Was in")
                    .child(div().text_color(rgb(MUTED)).child(label))
                    .child(value(label, text)),
            );
        }
        body()
            .gap(tokens::SPACE_12)
            .child(header(
                item.name.clone(),
                "In the Trash".into(),
                super::views::file_glyph(Path::new(&item.name), item.directory, 36.)
                    .into_any_element(),
                false,
            ))
            .child(details)
            .children(if item.original_path.is_none() || !self.browser.trash.can_restore() {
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
            icon("place-recents", f32::from(tokens::INFO_PLACE_ICON), BLUE).into_any_element(),
            false,
        ))
    }

    pub(super) fn selection_info(&self) -> Div {
        let mut list = card();
        let items = self.rectangle_info_rows().unwrap_or_else(|| {
            self.browser
                .entries
                .selected_rows(&self.browser.selected, 8)
                .collect()
        });
        for (i, entry) in items.into_iter().enumerate() {
            list = list.child(
                card_row(i > 0)
                    .child(super::views::file_glyph(
                        &entry.path,
                        entry.kind == EntryKind::Folder,
                        18.,
                    ))
                    .child(semantics::text(
                        ("selected-info", i),
                        entry.name.clone(),
                        crate::appearance::ui()
                            .file_label(
                                entry.name.clone(),
                                tokens::Text::Body,
                                entry.kind == EntryKind::Folder,
                            )
                            .flex_1(),
                    ))
                    .children(entry.size_bytes.map(|n| caption(bytes(n)).flex_shrink_0())),
            );
        }
        if self.browser.selected.len() > 8 {
            let more = format!("{} more", self.browser.selected.len() - 8);
            list = list.child(card_row(true).child(semantics::text(
                "selection-overflow",
                more.clone(),
                caption(more),
            )));
        }
        let selected = format!("{} Items Selected", self.browser.selected.len());
        body()
            .child(
                Description::new("info-selection", Role::Heading, selected.clone())
                    .wrap(heading(selected)),
            )
            .child(list)
    }

    pub(super) fn entry_info(&mut self, entry: &FileEntry, cx: &mut Context<Self>) -> Div {
        let is_folder = entry.kind == EntryKind::Folder;
        let detail = if let Some(kind) = self.inspector.item_info.kind.as_ref() {
            kind.clone()
        } else if is_folder {
            self.inspector
                .item_info
                .count
                .map_or_else(|| "Folder".into(), places::item_count)
        } else {
            kind_label(entry)
        };
        let thumbnail = self.inspector.thumbnails.get(&self.state, entry, cx);
        let preview = thumbnail.is_some();
        let image = thumbnail.map_or_else(
            || super::views::file_glyph(&entry.path, is_folder, 38.).into_any_element(),
            |image| ItemInfo::thumbnail_image(gpui::img(image)).into_any_element(),
        );
        let mut content =
            ItemInfo::entry_body().child(header(entry.name.clone(), detail, image, preview));
        let mut rows = card();
        let mut count = 0;
        for (label, text) in self
            .inspector
            .item_info
            .rows
            .iter()
            .filter(|(label, _)| !matches!(*label, "Permissions" | "Owner" | "Group"))
        {
            let text = if *label == "Where"
                && self.nav.special.is_none()
                && entry.path.parent() == Some(self.nav.path.as_path())
            {
                self.nav.place_name()
            } else {
                text.clone()
            };
            rows = rows.child(
                card_row(count > 0)
                    .justify_between()
                    .child(div().flex_shrink_0().text_color(rgb(MUTED)).child(*label))
                    .child(value(label, text)),
            );
            count += 1;
        }
        if is_folder {
            rows = rows.child(
                card_row(count > 0)
                    .justify_between()
                    .child(div().text_color(rgb(MUTED)).child("Size"))
                    .child(self.size_value(&entry.path, cx)),
            );
            count += 1;
            if let Some(Measurement::Ready(size)) =
                self.inspector.item_info.measurement(&entry.path)
            {
                rows = rows.child(
                    card_row(true)
                        .justify_between()
                        .child(div().text_color(rgb(MUTED)).child("Contains"))
                        .child(value(
                            "Contains",
                            format!(
                                "{}{}",
                                if size.complete { "" } else { "More than " },
                                places::item_count(size.items as usize)
                            ),
                        )),
                );
            }
        }
        for (label, text) in self
            .inspector
            .item_info
            .rows
            .iter()
            .filter(|(label, _)| matches!(*label, "Permissions" | "Owner" | "Group"))
        {
            rows = rows.child(
                card_row(count > 0)
                    .justify_between()
                    .child(div().flex_shrink_0().text_color(rgb(MUTED)).child(*label))
                    .child(value(label, text.clone())),
            );
            count += 1;
        }
        if count > 0 {
            content = content.child(rows);
        }
        if !self.inspector.item_info.related.is_empty() {
            let mut related = card();
            for (i, path) in self.inspector.item_info.related.iter().enumerate() {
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
                                .rounded(tokens::RADIUS_COMPACT)
                                .control_feedback()
                                .child(super::views::file_glyph(path, false, 18.))
                                .child(
                                    column()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            crate::appearance::ui()
                                                .file_label(
                                                    places::folder_name(path),
                                                    tokens::Text::Body,
                                                    false,
                                                )
                                                .w_full(),
                                        )
                                        .children(directory.map(|s| {
                                            crate::appearance::ui()
                                                .ellipsis(s, tokens::Text::Compact)
                                                .w_full()
                                                .text_color(rgb(MUTED))
                                        })),
                                )
                                .tooltip(move |_, cx| crate::controls::tooltip(title.clone(), cx)),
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
        let measurement = self.inspector.item_info.measurement(path);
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
                            .tooltip(move |_, cx| crate::controls::tooltip(reason, cx)),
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
            .gap(tokens::SPACE_5)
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
                        .px(tokens::SPACE_4)
                        .rounded(tokens::RADIUS_SMALL)
                        .control_feedback()
                        .text_color(rgb(BLUE))
                        .child(label)
                        .when_some(tip, |v, msg| {
                            v.tooltip(move |_, cx| crate::controls::tooltip(msg.clone(), cx))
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

    pub(super) fn history_contents(
        &self,
        scroll: &semantics::FocusScroll,
        cx: &Context<Self>,
    ) -> Div {
        let ui = crate::appearance::ui();
        let mut list = body();
        let receipt = self.visible_worker_receipt().map(|receipt| {
            let count = receipt.count();
            let title = format!("The Worker changed {}", places::item_count(count));
            let mut receipt_card = card().mb(tokens::SPACE_16).child(
                card_row(false).child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .child(semantics::text(
                            "receipt-title",
                            title.clone(),
                            ui.hinted_label("receipt-heading", title, tokens::Text::Body)
                                .w_full()
                                .font_weight(FontWeight::SEMIBOLD),
                        ))
                        .child(semantics::text(
                            "receipt-summary",
                            receipt.summary(),
                            ui.hinted_label(
                                "receipt-description",
                                receipt.summary(),
                                tokens::Text::Compact,
                            )
                            .w_full()
                            .text_color(ui.palette.muted),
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
                    .child(
                        ui.file_label(name.clone(), tokens::Text::Body, false)
                            .flex_1(),
                    )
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
                        .reveal_in(scroll)
                        .press(
                            line.id(("receipt-file", i))
                                .rounded(tokens::RADIUS_COMPACT)
                                .control_feedback(),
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
                        Description::new("receipt-undo", Role::Button, "Undo")
                            .reveal_in(scroll)
                            .press(
                                text_button("undo-worker-turn", "Undo")
                                    .h(crate::appearance::ui().metrics.compact_button()),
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
                        Description::new("receipt-done", Role::Button, "Done")
                            .reveal_in(scroll)
                            .press(
                                text_button("dismiss-worker-turn", "Done")
                                    .h(crate::appearance::ui().metrics.compact_button()),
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
                    Description::new("retry-history", Role::Button, "Try Again")
                        .reveal_in(scroll)
                        .press(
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
                caption(empty).px(tokens::SPACE_4),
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
            let title = ui
                .hinted_label(("history-title", i), item.title.clone(), tokens::Text::Body)
                .flex_1();
            let mut line = row()
                .w_full()
                .min_w_0()
                .gap(tokens::SPACE_8)
                .child(semantics::text(
                    ("history-item", i),
                    format!("{} · {detail}", item.title),
                    title,
                ));
            if let Some(restore) = item.restore.clone() {
                let action = text_button(("restore-history", i), item.label)
                    .h(ui.metrics.compact_button())
                    .px(tokens::SPACE_7)
                    .flex_shrink_0();
                let mut name = format!("{} {}", item.label, item.title);
                if item.label == "Undo" && !item.date.is_empty() {
                    name.push_str(", ");
                    name.push_str(&item.date);
                }
                let below =
                    tokens::SPACE_2 + ui.metrics.line(tokens::Text::Caption) + tokens::SPACE_6;
                let desc = Description::new(("restore-history", i), Role::Button, name)
                    .reveal_with_detail(scroll, below);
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
                        .px(tokens::SPACE_6)
                        .rounded(tokens::SPACE_4)
                        .bg(rgb(CONTROL)),
                );
            }
            // Let the timestamp use the entire width, even next to a long
            // Restore label. Keep the full entry available to VoiceOver.
            rows = rows.child(
                card_row(i > 0)
                    .flex_col()
                    .items_start()
                    .gap(tokens::SPACE_2)
                    .child(line)
                    .child(
                        ui.hinted_label(("history-detail", i), detail, tokens::Text::Caption)
                            .w_full()
                            .text_color(ui.palette.muted),
                    ),
            );
        }
        if let Some(label) = self.chat.history_disclosure() {
            rows = rows.child(
                Description::new("history-disclosure", Role::Button, label.clone())
                    .reveal_in(scroll)
                    .properties(|node| node.set_expanded(self.chat.history_expanded))
                    .press(
                        card_row(true)
                            .id("more-history")
                            .rounded(tokens::RADIUS_COMPACT)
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
        match &self.nav.folder {
            Some(folder) => folder.root != self.nav.path,
            None => {
                self.can_connect_here(cx)
                    && !self
                        .sidebar
                        .standard
                        .iter()
                        .any(|(path, ..)| path == &self.nav.path)
                    && !Self::added_places(cx).any(|path| path == &self.nav.path)
            }
        }
    }

    pub(crate) fn can_connect_here(&self, cx: &App) -> bool {
        !self.nav.unavailable
            && !self.nav.loading
            && self.nav.special.is_none()
            && self.nav.path.parent().is_some()
            && !crate::drives::DriveInventory::rows(cx)
                .iter()
                .any(|drive| drive.mount_point.as_ref() == Some(&self.nav.path))
    }

    pub(crate) fn setup_ai_needed(&self) -> bool {
        self.inspector.folder_panel.worker_configured == Some(false)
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
                view.inspector.folder_panel.worker_configured = Some(configured);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_panel_ai_setup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        crate::settings::connect_your_ai(self, w, cx);
    }

    pub(super) fn connect_card(&self, cx: &Context<Self>) -> Option<Div> {
        if self.nav.folder.is_some() || self.agent || self.nav.special.is_some() || self.nav.loading
        {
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
            column()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .px(tokens::SPACE_16)
                .pb(tokens::SPACE_18)
                .child(
                    card()
                        .p(tokens::SPACE_12)
                        .gap(tokens::SPACE_10)
                        .items_center()
                        .child(semantics::text(
                            "connect-folder-explanation",
                            explanation,
                            caption(explanation)
                                .text_center()
                                .max_w(tokens::INSPECTOR_EMPTY_WIDTH),
                        ))
                        .child(
                            row()
                                .justify_center()
                                .flex_wrap()
                                .gap(tokens::SPACE_7)
                                .when(connectable, |row| {
                                    row.child(
                                        Button::file_manager("connect")
                                            .label("Connect This Folder")
                                            .accessible()
                                            .when(
                                                self.visible_tour() == Some(tour::Step::Connect),
                                                |button| {
                                                    button.accessible_parent(tour::dialog_id())
                                                },
                                            )
                                            .compact()
                                            .primary()
                                            .relative()
                                            .children(
                                                self.chrome.tour.mark(tour::Step::Connect, cx),
                                            )
                                            .on_click(
                                                cx.listener(|view, _, w, cx| view.connect(w, cx)),
                                            ),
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
                ),
        )
    }

    pub(super) fn setup_offer_card(&self, cx: &Context<Self>) -> Div {
        column()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(tokens::SPACE_12)
            .mt(tokens::SPACE_12)
            .child(
                card()
                    .p(tokens::SPACE_12)
                    .gap(tokens::SPACE_8)
                    .child("Set Up This Folder")
                    .child(caption(
                        "Your Worker can look this folder over, organize it, and give it a look that fits.",
                    ))
                    .child(
                        row()
                            .gap(tokens::SPACE_8)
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

    pub(super) fn smart_search_tile(
        &self,
        height: Pixels,
        scroll: &semantics::FocusScroll,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let phase = crate::panel_search::Phase::with_activity(
            self.search.smart.status.as_ref(),
            self.search.smart.error.is_some(),
            &self.search.smart.activity,
        );
        let ui = crate::appearance::ui();
        let label = if matches!(phase, crate::panel_search::Phase::Off) {
            phase.tile().to_owned()
        } else {
            format!("Smart Search: {}", phase.label())
        };
        let tile = DesignButton::new(ui, "smart-search", "Smart Search")
            .size(ButtonSize::Tile)
            .leading(phase.mark("info-search-ring"))
            .fill_row()
            .tooltip(phase.tile())
            .build()
            .into_element()
            .min_h(height);
        Description::new("smart-search", Role::Button, label)
            .reveal_in(scroll)
            .press(
                tile,
                cx.listener(|view, _, _, cx| view.open_smart_search(cx)),
            )
    }

    pub(super) fn inspector_tabs(
        &self,
        width: Pixels,
        thumb: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let segment = (width - tokens::SPACE_4) * 0.5;
        let ui = crate::appearance::ui();
        let tabs = ItemInfo::tab_trough(width, rgb(Color::SegmentedTrough))
            .child(ItemInfo::tab_thumb(ui, segment, thumb));
        let tabs = [("Info", false), ("History", true)].into_iter().fold(
            tabs,
            |tabs, (label, history)| {
                let focus = &self.inspector.focus[usize::from(history)];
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
                                .rounded(tokens::SPACE_5)
                                .when(!selected, |tab| {
                                    tab.hover(|style| style.bg(ui.palette.hover))
                                })
                                .transition_feedback(120, None)
                                .focus(|tab| tab.border_1().border_color(rgb(BLUE)))
                                .children(
                                    history
                                        .then(|| self.chrome.tour.mark(tour::Step::History, cx))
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
        self.inspector.focus[usize::from(history)].focus(w);
    }
}

/// The right panel, selection details and preview resources.
pub(crate) struct InspectorState {
    pub(crate) folder_panel: folder_panel::FolderPanel,
    pub(crate) preview: Option<preview::Preview>,
    pub(crate) thumbnails: preview::Thumbnails,
    pub(crate) item_info: item_info::SelectedInfo,
    pub(crate) panel_focus: FocusHandle,
    pub(crate) focus: [FocusHandle; 2],
    pub(crate) visible: bool,
    pub(crate) panel_before_special: Option<bool>,
    pub(crate) motion: motion::PanelMotion,
}

impl InspectorState {
    pub(crate) fn new(state: &Path, cx: &mut Context<FileManager>) -> Self {
        Self {
            folder_panel: folder_panel::FolderPanel::new(state),
            preview: None,
            thumbnails: Default::default(),
            item_info: Default::default(),
            panel_focus: cx.focus_handle(),
            focus: std::array::from_fn(|_| cx.focus_handle()),
            visible: true,
            panel_before_special: None,
            motion: Default::default(),
        }
    }
}
