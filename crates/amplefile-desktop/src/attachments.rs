use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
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
}
impl FileManager {
    pub(super) fn drop_worker_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(folder) = self.nav.folder.clone().filter(|_| !self.agent) else {
            return;
        };
        let state = self.state.clone();
        let generation = self.chat.generation;
        self.chat.refs.checking += 1;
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
                    Err(e) => this.chat.error = Some(e.to_string()),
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
                let folder = self.nav.folder.as_ref().is_some_and(|root| {
                    self.browser
                        .entries
                        .index(&root.root.join(path))
                        .and_then(|index| self.browser.entries.get(index))
                        .is_some_and(|entry| entry.kind == amplefile_core::EntryKind::Folder)
                });
                Some((path.as_str(), folder))
            });
        (selected.len() + self.explicit_references().count(), first)
    }
    pub(super) fn remove_info_reference(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(folder) = &self.nav.folder {
            let full = folder.root.join(path);
            self.browser.selected.remove(&full);
            self.chat.refs.items.retain(|v| folder.root.join(v) != full);
        }
        self.refresh_item_info(cx);
        if self.chat.tab == crate::chat::PanelTab::History {
            self.show_history(cx);
        }
        cx.notify();
    }
    pub fn reference_chips(&self, cx: &Context<Self>) -> Option<Div> {
        let refs = &self.chat.refs;
        if self.chat.tab != crate::chat::PanelTab::Chat && !self.agent {
            let (count, first) = self.reference_summary();
            if let Some((path, folder)) = first {
                let target = path.to_owned();
                let name = places::folder_name(Path::new(path));
                let chip =
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(tokens::SPACE_5)
                        .rounded(tokens::RADIUS_COMPACT)
                        .px(tokens::SPACE_5)
                        .bg(rgb(Color::Button))
                        .child(crate::views::glyph(folder, false, 14.))
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(name.clone()),
                        )
                        .child(
                            Button::new("info-reference")
                                .ghost()
                                .compact()
                                .child(icons::glyph("close", tokens::SPACE_12))
                                .tooltip(format!("Remove {name}"))
                                .accessible_as(accesskit::Role::Button, format!("Remove {name}"))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.remove_info_reference(&target, cx)
                                })),
                        );
                return Some(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(tokens::SPACE_5)
                        .child(chip)
                        .when(count > 1, |v| {
                            v.child(crate::semantics::text(
                                "additional-references",
                                format!("+{}", count - 1),
                                crate::views::caption(format!("+{}", count - 1)).flex_shrink_0(),
                            ))
                        }),
                );
            }
        }
        if refs.items.is_empty() {
            return None;
        }
        use crate::semantics::Description;
        use accesskit::Role;
        let mut chips = div().w_full().flex().flex_wrap().gap(tokens::SPACE_3);
        for (i, path) in refs.items.iter().enumerate() {
            let target = path.clone();
            let label = if path.contains("://") {
                path.clone()
            } else {
                places::folder_name(Path::new(path))
            };
            chips = chips.child(
                Description::new(("attachment", i), Role::ListItem, label.clone()).wrap(
                    Button::new(("remove-reference", i))
                        .accessible_as(Role::Button, format!("Remove {label}"))
                        .compact()
                        .label(label)
                        .child(icons::glyph("close", tokens::SPACE_12))
                        .tooltip(path.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_chat_reference(&target, cx);
                        })),
                ),
            );
        }
        Some(
            div().bg(rgb(Color::Panel)).child(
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
        let mut chips = chips.take(32).peekable();
        chips.peek()?;
        use crate::semantics::Description;
        use accesskit::Role;
        Some(
            div().child(
                Description::new("sent-attachments", Role::List, "Attached files").wrap(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap(tokens::SPACE_4)
                        .mb(tokens::SPACE_4)
                        .children(chips.enumerate().map(|(index, (kind, path, name))| {
                            let target = path.to_owned();
                            let chip = Button::new(("sent-attachment", index))
                                .accessible_as(
                                    if self.agent {
                                        Role::Label
                                    } else {
                                        Role::Button
                                    },
                                    name.to_owned(),
                                )
                                .ghost()
                                .compact()
                                .tooltip(path.to_owned())
                                .child(crate::views::glyph(kind == "folder", false, 14.))
                                .child(div().truncate().child(name.to_owned()));
                            let chip = if !self.agent {
                                chip.on_click(cx.listener(move |v, _, w, cx| {
                                    v.reveal_sent_attachment(target.clone(), w, cx)
                                }))
                            } else {
                                chip
                            };
                            Description::new(("sent-attachment-item", index), Role::ListItem, name)
                                .wrap(chip)
                        })),
                ),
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
