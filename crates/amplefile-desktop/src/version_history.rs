//! The file version dialog pins its Connected Folder and relative path at open.
use super::history_comparison::{self, Comparison, TextSource};
use super::*;
use crate::menus::PopupMenuItem;
use crate::semantics::{self, Description};
use crate::views::caption;
use crate::{controls::Button, dialog::FileDialog};
use accesskit::{Live, Role};
use amplefile_core::FileVersion;
use amplefile_desktop::ui::tokens::{ICON, SPACE_6, SPACE_8, SPACE_9, SPACE_10};
use amplefile_host::{HostClient, WindowAction};
use chrono::{DateTime, Local};
use gpui::{Div, FontWeight, WeakEntity, div};
use gpui_component::{Disableable as _, button::ButtonVariant, h_flex as row, v_flex as column};
use std::io;

const RESTORE_DETAIL: &str = "AmpleFile saves a restore point first, so you can undo this.";

pub(super) struct VersionHistory {
    owner: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    state: PathBuf,
    pub(super) path: PathBuf,
    pub(super) versions: Option<io::Result<Vec<FileVersion>>>,
    pub(super) busy: bool,
    pub(super) error: Option<String>,
    pub(super) notice: Option<String>,
    pub(super) undo: Option<Uuid>,
    pub(super) comparison_version: Option<FileVersion>,
    pub(super) comparison_target: Option<String>,
    pub(super) comparison_result: Option<io::Result<Comparison>>,
    comparison_ticket: u64,
    comparison_running: bool,
    pub(super) technical: bool,
    pub(super) diff_scroll: UniformListScrollHandle,
    pub(super) text_scroll: [Option<UniformListScrollHandle>; 3],
}

impl FileManager {
    pub(super) fn version_history_folder(&self, path: &Path) -> Option<&ConnectedFolder> {
        self.sidebar
            .folders
            .iter()
            .filter(|folder| path.starts_with(&folder.root) && path != folder.root)
            .max_by_key(|folder| folder.root.components().count())
    }

    pub(super) fn open_version_history(
        &mut self,
        path: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.version_history_folder(path).cloned() else {
            return;
        };
        let Ok(relative) = path.strip_prefix(&folder.root) else {
            return;
        };
        let cx_owner = cx.weak_entity();
        let dialog = cx.new(|cx| {
            let mut view = VersionHistory {
                owner: cx_owner,
                folder,
                state: self.state.clone(),
                path: relative.to_owned(),
                versions: None,
                busy: false,
                error: None,
                notice: None,
                undo: None,
                comparison_version: None,
                comparison_target: None,
                comparison_result: None,
                comparison_ticket: 0,
                comparison_running: false,
                technical: false,
                diff_scroll: Default::default(),
                text_scroll: Default::default(),
            };
            view.read(cx);
            view
        });
        cx.observe(&dialog, |_, _, cx| cx.notify()).detach();
        let content = dialog.clone();
        let back = dialog.clone();
        FileDialog::new("Version History", move || content.clone())
            .review()
            .owned_by(dialog.entity_id())
            .width(amplefile_desktop::ui::tokens::REVIEW_DIALOG_WIDTH)
            .on_back(move |_, cx| back.update(cx, |view, cx| view.back_to_versions(cx)))
            .on_dismiss(move |_, cx| !dialog.read(cx).busy)
            .show(w, cx);
    }
}

pub(super) fn version_date(version: &FileVersion) -> String {
    format_date_time(&version.captured_at)
}

pub(super) fn format_date_time(value: &str) -> String {
    DateTime::parse_from_rfc3339(value)
        .map(|time| {
            time.with_timezone(&Local)
                .format("%b %-d, %-I:%M %p")
                .to_string()
        })
        .unwrap_or_else(|_| value.to_owned())
}

pub(super) fn source_label(version: &FileVersion) -> &'static str {
    if version.source == "edit" {
        "Saved during an edit"
    } else {
        "From a restore point"
    }
}

impl VersionHistory {
    pub(super) fn read(&mut self, cx: &mut Context<Self>) {
        self.versions = None;
        let (state, folder, path) = (self.state.clone(), self.folder.clone(), self.path.clone());
        let work = cx
            .background_executor()
            .spawn(async move { amplefile_core::list_file_versions(&state, &folder, &path) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.versions = Some(result);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn name(&self) -> String {
        places::folder_name(&self.path)
    }

    pub(super) fn show_comparison(&mut self, version: FileVersion, cx: &mut Context<Self>) {
        self.comparison_version = Some(version);
        self.comparison_target = None;
        self.technical = false;
        self.compare(cx);
    }

    pub(super) fn compare(&mut self, cx: &mut Context<Self>) {
        self.comparison_ticket += 1;
        self.comparison_result = None;
        self.diff_scroll = Default::default();
        self.text_scroll = Default::default();
        self.start_comparison(cx);
        cx.notify();
    }

    fn start_comparison(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.comparison_version.as_ref() else {
            return;
        };
        if self.comparison_running {
            return;
        }
        self.comparison_running = true;
        let state = self.state.clone();
        let folder = self.folder.clone();
        let path = self.path.clone();
        let from = version.checkpoint_id.clone();
        let to = self.comparison_target.clone();
        let ticket = self.comparison_ticket;
        let work = cx.background_executor().spawn(async move {
            history_comparison::read(&state, &folder, &path, &from, to.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.comparison_running = false;
                if this.comparison_ticket == ticket {
                    this.comparison_result = Some(result);
                    cx.notify();
                } else {
                    this.start_comparison(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn back_to_versions(&mut self, cx: &mut Context<Self>) -> bool {
        if self.comparison_version.take().is_none() {
            return false;
        }
        self.comparison_ticket += 1;
        self.comparison_result = None;
        cx.notify();
        true
    }

    pub(super) fn comparison_targets(
        &self,
        version: &FileVersion,
    ) -> Vec<(Option<String>, String)> {
        self.versions
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .into_iter()
            .flatten()
            .filter(|other| other.checkpoint_id != version.checkpoint_id)
            .map(|other| (Some(other.checkpoint_id.clone()), version_date(other)))
            .collect()
    }

    fn comparison_view(&self, version: &FileVersion, cx: &Context<Self>) -> Div {
        let targets = self.comparison_targets(version);
        let title = format!("Version from {}", version_date(version));
        let mut body = column()
            .gap(SPACE_9)
            .child(
                Button::new("back-to-versions")
                    .label("Back to Versions")
                    .accessible()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.back_to_versions(cx);
                    })),
            )
            .child(
                Description::new("version-comparison-title", Role::Heading, title.clone())
                    .wrap(div().font_weight(FontWeight::SEMIBOLD).child(title)),
            );
        if targets.is_empty() {
            body = body.child(semantics::text(
                "version-comparison-target",
                "Compared with the current file",
                caption("Compared with the current file"),
            ));
        } else {
            let current = "Current File";
            let label = targets
                .iter()
                .find(|(id, _)| id == &self.comparison_target)
                .map_or(current, |(_, label)| label);
            let view = cx.weak_entity();
            let selected = self.comparison_target.clone();
            body = body.child(
                row().gap(SPACE_8).child("Compare With").child(
                    Button::new("comparison-target")
                        .label(label.to_owned())
                        .dropdown_menu("Compare With", move |menu, _, _| {
                            std::iter::once((None, current.to_string()))
                                .chain(targets.clone())
                                .fold(menu, |menu, (id, label)| {
                                    let view = view.clone();
                                    menu.entry(
                                        PopupMenuItem::new(label).radio(id == selected).on_click(
                                            move |_, _, cx| {
                                                let _ = view.update(cx, |view, cx| {
                                                    view.set_comparison_target(id.clone(), cx);
                                                });
                                            },
                                        ),
                                    )
                                })
                        }),
                ),
            );
        }
        body.child(history_comparison::render(self, cx))
    }

    pub(super) fn confirm(&self, version: &FileVersion, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.name();
        let date = version_date(version);
        let title = format!("Restore \"{name}\" to the version from {date}?");
        let action = WindowAction::RestoreHistory {
            folder: self.folder.id.clone(),
            version: version.hash_sha256.clone(),
            path: Some(self.path.clone()),
        };
        let notice = format!("Restored \"{name}\" to the version from {date}.");
        let view = cx.weak_entity();
        FileDialog::message(title, RESTORE_DETAIL)
            .confirm("Restore", ButtonVariant::Danger, move |w, cx| {
                view.update(cx, |view, cx| {
                    view.change(action.clone(), notice.clone(), None, w, cx)
                })
                .unwrap_or(true)
            })
            .show(w, cx);
    }

    fn change(
        &mut self,
        action: WindowAction,
        notice: String,
        consumed: Option<Uuid>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let jobs = self
            .owner
            .upgrade()
            .and_then(|view| view.read(cx).browser.name_editor.jobs.clone());
        if self.busy
            || jobs
                .as_ref()
                .is_some_and(|jobs| !jobs.update(cx, |j, _| j.undo.begin()))
        {
            return false;
        }
        self.busy = true;
        self.error = None;
        let state = self.state.clone();
        let owner = self.owner.clone();
        let work = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&state)?.window_action(action) });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, w, cx| {
                let value = result.as_ref().ok();
                let retry = value.is_some_and(|v| v["retry"] == true);
                if let Some(jobs) = jobs {
                    jobs.update(cx, |j, cx| {
                        j.undo.external_restore(value, consumed, consumed.is_some());
                        j.next_reversal(cx);
                    });
                }
                this.busy = false;
                match result {
                    Ok(value) if !retry => {
                        this.undo = consumed
                            .is_none()
                            .then(|| crate::file_undo::Change::from_result(&value)?.token)
                            .flatten();
                        this.notice = Some(notice);
                        this.read(cx);
                        let _ = owner.update(cx, |manager, cx| {
                            manager.load(w, cx);
                            if manager.chat.tab == super::chat::PanelTab::History {
                                manager.show_history(cx);
                            }
                        });
                    }
                    Ok(value) => {
                        this.undo = crate::file_undo::Change::from_result(&value)
                            .and_then(|change| change.token);
                        this.error = Some(
                            value["error"]
                                .as_str()
                                .unwrap_or("Couldn’t undo the restore.")
                                .into(),
                        );
                    }
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    pub(super) fn undo_restore(&mut self, token: Uuid, w: &Window, cx: &mut Context<Self>) {
        let notice = format!("Undo complete — \"{}\" is back to how it was.", self.name());
        self.change(
            WindowAction::ReverseFileChange { token },
            notice,
            Some(token),
            w,
            cx,
        );
    }

    pub(super) fn set_comparison_target(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        self.comparison_target = target;
        self.compare(cx);
    }

    pub(super) fn toggle_technical(&mut self, cx: &mut Context<Self>) {
        self.technical = !self.technical;
        cx.notify();
    }

    pub(super) fn toggle_text(&mut self, source: TextSource, cx: &mut Context<Self>) {
        let scroll = &mut self.text_scroll[source as usize];
        *scroll = scroll.is_none().then(UniformListScrollHandle::new);
        cx.notify();
    }

    fn version_list(&self, cx: &Context<Self>) -> Div {
        let list = column().gap(SPACE_6);
        let versions = match &self.versions {
            None => {
                return list.child(
                    Description::new("version-list-loading", Role::Status, "Loading versions")
                        .wrap(
                            crate::views::row()
                                .gap(SPACE_6)
                                .child(crate::controls::spinner("version-list-busy", ICON.into()))
                                .child(caption("Loading versions")),
                        ),
                );
            }
            Some(Err(error)) => {
                let message = format!("Couldn’t load versions. {error}");
                return list
                    .child(
                        Description::new("version-list-error", Role::Alert, message.clone())
                            .properties(|node| node.set_live(Live::Assertive))
                            .wrap(caption(message)),
                    )
                    .child(
                        Button::new("retry-versions")
                            .label("Try Again")
                            .accessible()
                            .on_click(cx.listener(|view, _, _, cx| view.read(cx))),
                    );
            }
            Some(Ok(versions)) if versions.is_empty() => {
                return list.child(semantics::text(
                    "no-versions",
                    "No saved versions.",
                    caption("No saved versions."),
                ));
            }
            Some(Ok(versions)) => versions,
        };
        list.children(versions.iter().enumerate().map(|(i, version)| {
            let source = source_label(version);
            let date = version_date(version);
            let size = places::bytes(version.size_bytes);
            let description = format!("{date} · {size} · {source}");
            let compare = version.clone();
            let version = version.clone();
            row()
                .gap(SPACE_8)
                .py(SPACE_6)
                .child(semantics::text(
                    ("version-details", i),
                    description,
                    column()
                        .flex_1()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(date.clone()))
                        .child(caption(format!("{size} · {source}"))),
                ))
                .child(
                    Button::new(("compare-version", i))
                        .label("Compare")
                        .accessible_as(Role::Button, format!("Compare version from {date}"))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.show_comparison(compare.clone(), cx)
                        })),
                )
                .child(
                    Button::new(("restore-version", i))
                        .label("Restore…")
                        .accessible_as(Role::Button, format!("Restore version from {date}"))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |view, _, w, cx| view.confirm(&version, w, cx))),
                )
        }))
    }
}

impl Render for VersionHistory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let path = self.path.display().to_string();
        column()
            .gap(SPACE_10)
            .child(semantics::text("version-path", path.clone(), caption(path)))
            .children(self.error.as_ref().map(|error| {
                Description::new("version-restore-error", Role::Alert, error.clone())
                    .properties(|node| node.set_live(Live::Assertive))
                    .wrap(caption(error.clone()))
            }))
            .children(self.notice.as_ref().map(|notice| {
                row()
                    .gap(SPACE_8)
                    .child(
                        Description::new("version-restore-success", Role::Status, notice.clone())
                            .properties(|node| node.set_live(Live::Polite))
                            .wrap(div().flex_1().child(notice.clone())),
                    )
                    .children(self.undo.map(|token| {
                        Button::new("undo-version-restore")
                            .label("Undo")
                            .accessible()
                            .disabled(self.busy)
                            .on_click(cx.listener(move |view, _, w, cx| {
                                view.undo_restore(token, w, cx);
                            }))
                    }))
            }))
            .child(self.comparison_version.as_ref().map_or_else(
                || self.version_list(cx),
                |version| self.comparison_view(version, cx),
            ))
    }
}
