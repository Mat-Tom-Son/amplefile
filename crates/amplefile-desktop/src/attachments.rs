use super::*;
use crate::controls::Button;
use amplefile_desktop::ui::{icons, tokens};
use gpui::{Div, div};
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    pub text: String,
    pub items: Vec<String>,
}
#[derive(Default)]
pub struct References {
    pub items: Vec<String>,
    pub checking: usize,
    pub drop_error: Option<String>,
}
impl References {
    fn begin_drop(&mut self) {
        // A retry replaces the old warning. Concurrent drops belong to
        // the same batch, so a success cannot hide a sibling's failure.
        if self.checking == 0 {
            self.drop_error = None;
        }
        self.checking += 1;
    }
}

impl FileManager {
    pub(super) fn drop_worker_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(folder) = self.nav.folder.clone().filter(|_| !self.agent) else {
            return;
        };
        let state = self.state.clone();
        let generation = self.chat.generation;
        self.chat.refs.begin_drop();
        self.invalidate_composer_hint(cx);
        let folder_id = folder.id.clone();
        let job = cx.background_executor().spawn(async move {
            let inputs = paths
                .into_iter()
                .map(|p| {
                    p.into_os_string().into_string().map_err(|_| {
                        std::io::Error::other("This filename cannot be sent to the harness.")
                    })
                })
                .collect::<std::io::Result<Vec<_>>>()?;
            let verified = amplefile_engine::worker_file_references(
                &state,
                &folder.root,
                &folder.id,
                &inputs,
            )?;
            Ok::<_, std::io::Error>(verified.into_iter().map(|a| a.target).collect::<Vec<_>>())
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                let Some(folder) = this
                    .nav
                    .folder
                    .as_ref()
                    .filter(|f| f.id == folder_id && this.chat.generation == generation)
                else {
                    return;
                };
                this.chat.refs.checking -= 1;
                match result {
                    Ok(paths) => {
                        for path in paths {
                            if !this.chat.refs.items.iter().any(|p| {
                                Path::new(p)
                                    .strip_prefix(&folder.root)
                                    .unwrap_or(Path::new(p))
                                    == Path::new(&path)
                            }) {
                                this.chat.refs.items.push(path);
                            }
                        }
                    }
                    Err(e) => this.chat.refs.drop_error = Some(e.to_string()),
                }
                this.schedule_draft_write(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn inspector_references(&self) -> &[(String, amplefile_core::EntryKind)] {
        if self.chat.tab != crate::chat::PanelTab::Chat && !self.agent {
            &self.inspector.item_info.selection_refs
        } else {
            &[]
        }
    }
    fn explicit_references(&self) -> impl Iterator<Item = &String> {
        let contextual = !self.inspector_references().is_empty();
        self.chat.refs.items.iter().filter(move |path| {
            !contextual
                || self
                    .nav
                    .folder
                    .as_ref()
                    .is_none_or(|folder| !self.browser.selected.contains(&folder.root.join(path)))
        })
    }
    pub(super) fn has_references(&self) -> bool {
        !self.inspector_references().is_empty() || !self.chat.refs.items.is_empty()
    }

    pub(super) fn effective_references(&self) -> Vec<String> {
        self.inspector_references()
            .iter()
            .map(|(p, _)| p)
            .chain(self.explicit_references())
            .cloned()
            .collect()
    }
    pub(super) fn reference_summary(&self) -> (usize, Option<(&str, bool)>) {
        let selected = self.inspector_references();
        let first = selected
            .first()
            .map(|(p, k)| (p.as_str(), *k == amplefile_core::EntryKind::Folder))
            .or_else(|| {
                let path = self.explicit_references().next()?;
                let folder = self.reference_is_folder(path);
                Some((path.as_str(), folder))
            });
        (selected.len() + self.explicit_references().count(), first)
    }
    fn reference_is_folder(&self, path: &str) -> bool {
        self.nav.folder.as_ref().is_some_and(|root| {
            self.browser
                .entries
                .index(&root.root.join(path))
                .and_then(|index| self.browser.entries.get(index))
                .is_some_and(|entry| entry.kind == amplefile_core::EntryKind::Folder)
        })
    }
    pub(super) fn remove_info_reference(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(folder) = &self.nav.folder {
            let full = folder.root.join(path);
            self.browser.selected.remove(&full);
            self.chat.refs.items.retain(|v| folder.root.join(v) != full);
            self.schedule_draft_write(cx);
        }
        self.refresh_item_info(cx);
        if self.chat.tab == crate::chat::PanelTab::History {
            self.show_history(cx);
        }
        cx.notify();
    }
    pub fn reference_chips(&self, cx: &Context<Self>) -> Option<Div> {
        use crate::semantics::Description;
        use accesskit::Role;

        let ui = crate::appearance::ui();
        let selected = self.inspector_references();
        let mut paths = self.explicit_references().peekable();
        let has_explicit = paths.peek().is_some();
        if selected.is_empty() && !has_explicit {
            return None;
        }
        let mut rail = div().w_full().min_w_0().flex_shrink_0().mb(tokens::SPACE_8);
        // Only collapse the selection already visible in the file list.
        // Files added directly to the draft need their own remove buttons.
        if let Some((path, kind)) = selected.first() {
            let summary = div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(tokens::SPACE_6)
                .child(self.reference_chip(
                    0,
                    path,
                    *kind == amplefile_core::EntryKind::Folder,
                    true,
                    cx,
                ))
                .when(selected.len() > 1, |summary| {
                    let extra = selected.len() - 1;
                    summary.child(crate::semantics::text(
                        "additional-references",
                        format!("{extra} more selected"),
                        ui.metrics
                            .text(div().flex_shrink_0(), tokens::Text::Compact)
                            .text_color(ui.palette.muted)
                            .child(format!("+{extra}")),
                    ))
                });
            rail = rail.child(summary);
            if !has_explicit {
                return Some(rail);
            }
            rail = rail.flex().flex_col().gap(tokens::SPACE_4);
        }
        // Keep the input, Send and model controls reachable even with many
        // attachments. The list scrolls independently of the conversation.
        let chips = div()
            .id("reference-list")
            .w_full()
            .min_w_0()
            .max_h(
                ui.metrics
                    .attachment_rows(if selected.is_empty() { 3 } else { 2 }),
            )
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .gap(tokens::SPACE_4)
            .children(paths.enumerate().map(|(i, path)| {
                Description::new(("attachment", i), Role::ListItem, path.clone()).wrap(
                    self.reference_chip(
                        i + 1,
                        path,
                        !self.agent && self.reference_is_folder(path),
                        false,
                        cx,
                    ),
                )
            }));
        Some(
            rail.child(
                Description::new(
                    "attached-references",
                    Role::List,
                    if self.agent {
                        "Attachments"
                    } else {
                        "Attached files"
                    },
                )
                .wrap(chips),
            ),
        )
    }

    fn reference_chip(
        &self,
        i: usize,
        path: &str,
        folder: bool,
        contextual: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let ui = crate::appearance::ui();
        let target = path.to_owned();
        let hint = gpui::SharedString::from(target.clone());
        let name = if path.contains("://") {
            target.clone()
        } else {
            places::folder_name(Path::new(path))
        };
        let label = format!("Remove {name}");
        let id: gpui::ElementId = if contextual {
            "info-reference".into()
        } else {
            ("remove-reference", i).into()
        };
        div()
            .id(("reference-chip", i))
            .flex()
            .items_center()
            .min_w_0()
            .max_w_full()
            .h(ui.metrics.attachment_row())
            .pl(tokens::SPACE_7)
            .pr(tokens::SPACE_1)
            .gap(tokens::SPACE_4)
            .rounded(tokens::RADIUS_COMPACT)
            .bg(ui.palette.capsule)
            .tooltip(move |_, cx| crate::controls::tooltip(hint.clone(), cx))
            .child(crate::views::glyph(folder, false, 16.))
            .child(ui.file_label(name, tokens::Text::Caption, folder))
            .child(
                Button::new(id)
                    .ghost()
                    .compact()
                    .size(tokens::SPACE_20 + tokens::SPACE_2)
                    .flex_shrink_0()
                    .p_0()
                    .rounded(tokens::RADIUS_SMALL)
                    .child(icons::glyph("close-12", tokens::SPACE_10).text_color(ui.palette.muted))
                    .tooltip(label.clone())
                    .accessible_as(accesskit::Role::Button, label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if contextual {
                            this.remove_info_reference(&target, cx)
                        } else {
                            this.remove_chat_reference(&target, cx)
                        }
                    })),
            )
    }
}

impl FileManager {
    pub(super) fn remove_chat_reference(&mut self, target: &str, cx: &mut Context<Self>) {
        self.chat.refs.items.retain(|path| path != target);
        self.schedule_draft_write(cx);
        cx.notify();
    }

    pub(super) fn portable_attachment_chips(
        &self,
        message: &amplefile_core::ChatMessage,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let rows = message.details.get("attachments")?.as_array()?;
        self.sent_attachment_chips(
            rows.iter().filter_map(|row| {
                let path = row["sourcePath"]
                    .as_str()
                    .or_else(|| row["target"].as_str())?;
                let name = row["sourceFileName"]
                    .as_str()
                    .or_else(|| row["name"].as_str())
                    .or_else(|| Path::new(path).file_name()?.to_str())?;
                let kind = row["sourceKind"]
                    .as_str()
                    .or_else(|| row["kind"].as_str())
                    .unwrap_or("file");
                Some((kind, path, name))
            }),
            cx,
        )
    }

    pub(super) fn sent_attachment_chips<'a>(
        &self,
        chips: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        use crate::semantics::Description;
        use accesskit::Role;
        let mut chips = chips.peekable();
        chips.peek()?;
        let ui = crate::appearance::ui();
        let list = div()
            .flex()
            .flex_wrap()
            .w_full()
            .min_w_0()
            .justify_end()
            .gap(tokens::SPACE_5)
            .mb(tokens::SPACE_6)
            .children(chips.enumerate().map(|(index, (kind, path, name))| {
                let target = path.to_owned();
                let hint = target.clone();
                let folder = kind == "folder";
                let id = ("sent-attachment", index);
                let chip = crate::views::row()
                    .id(id)
                    .min_w_0()
                    .max_w_full()
                    .h(ui.metrics.attachment_row() + tokens::SPACE_4)
                    .px(tokens::SPACE_8)
                    .gap(tokens::SPACE_6)
                    .rounded(tokens::RADIUS_COMPACT)
                    .border(tokens::BORDER)
                    .border_color(ui.palette.card_border)
                    .bg(ui.palette.card)
                    .tooltip(move |_, cx| crate::controls::tooltip(hint.clone(), cx))
                    .child(crate::views::file_glyph(Path::new(name), folder, 16.).flex_shrink_0())
                    .child(
                        ui.file_label(name.to_owned(), tokens::Text::Compact, folder)
                            .font_weight(gpui::FontWeight::MEDIUM),
                    );
                let chip = if self.agent {
                    Description::new(id, Role::Label, name)
                        .wrap(chip)
                        .into_any_element()
                } else {
                    Description::new(id, Role::Button, name)
                        .properties(|node| node.set_description("Show in Connected Folder"))
                        .press(
                            chip.hover(move |style| style.bg(ui.palette.hover)),
                            cx.listener(move |v, _, w, cx| {
                                v.reveal_sent_attachment(target.clone(), w, cx)
                            }),
                        )
                        .inset_focus()
                        .into_any_element()
                };
                Description::new(("sent-attachment-item", index), Role::ListItem, name).wrap(chip)
            }));
        Some(
            div().w_full().min_w_0().child(
                Description::new("sent-attachments", Role::List, "Attached files").wrap(list),
            ),
        )
    }

    fn reveal_sent_attachment(&mut self, target: String, window: &Window, cx: &mut Context<Self>) {
        let Some(folder) = self.nav.folder.clone() else {
            return;
        };
        let state = self.state.clone();
        let generation = self.chat.generation;
        let read = cx.background_executor().spawn(async move {
            let selected = amplefile_engine::worker_file_references(
                &state,
                &folder.root,
                &folder.id,
                &[target],
            )?;
            selected
                .into_iter()
                .next()
                .map(|attachment| PathBuf::from(attachment.target))
                .ok_or_else(|| std::io::Error::other("The attachment is unavailable."))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = read.await;
            let _ = view.update_in(cx, |v, w, cx| {
                if v.chat.generation != generation {
                    return;
                }
                match result {
                    Ok(path) => v.reveal_inspected_file(&path, w, cx),
                    Err(error) => v.chat.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::References;

    #[test]
    fn retry_clears_only_the_previous_batch_of_file_drop_errors() {
        let mut refs = References::default();
        refs.begin_drop();
        refs.begin_drop();
        refs.checking -= 1;
        refs.drop_error = Some("Outside the Connected Folder".into());
        refs.begin_drop();
        assert_eq!(refs.checking, 2);
        assert!(refs.drop_error.is_some());
        refs.checking -= 2;
        refs.begin_drop();
        assert_eq!(refs.checking, 1);
        assert!(refs.drop_error.is_none());
    }
}
