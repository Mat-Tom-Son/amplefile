//! The path bar belongs to the folder tab. Each segment carries the absolute
//! path it copies, even when several ancestors are displayed as an ellipsis.
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::ControlFeedback;
use crate::menus::ContextMenuExt;
use crate::menus::PopupMenuItem;
use crate::semantics::Description;
use accesskit::{Action, Role};
use gpui::{ClickEvent, ClipboardItem, SharedString, div, svg};
use gpui_component::tooltip::Tooltip;
use std::rc::Rc;
use std::{path::Path, time::Duration};

struct Segment {
    path: PathBuf,
    label: String,
    detail: String,
    opens: bool,
}

fn segments(
    path: &Path,
    disk: &Path,
    disk_name: &str,
    leaf_is_folder: bool,
    navigation: bool,
) -> Vec<Segment> {
    let mut segments: Vec<_> = path
        .ancestors()
        .take_while(|p| p.starts_with(disk))
        .map(|p| Segment {
            path: p.to_owned(),
            label: if p == disk {
                disk_name.to_owned()
            } else {
                places::folder_name(p)
            },
            detail: p.display().to_string(),
            opens: navigation && (p != path || leaf_is_folder),
        })
        .collect();
    segments.reverse();
    segments
}

fn collapse(mut segments: Vec<Segment>, retained: usize) -> Vec<Segment> {
    if segments.len() > retained + 2 {
        let tail = segments.len() - retained;
        let hidden: Vec<_> = segments.drain(1..tail).collect();
        let mut ellipsis = Segment {
            path: hidden.last().unwrap().path.clone(),
            label: "…".into(),
            detail: String::new(),
            opens: false,
        };
        ellipsis.detail = hidden
            .iter()
            .map(|s| s.label.as_str())
            .collect::<Vec<_>>()
            .join(" › ");
        segments.insert(1, ellipsis);
    }
    segments
}

impl FileManager {
    fn path_bar_width(&self, window: &Window) -> f32 {
        f32::from(window.viewport_size().width)
            - self.pane_width(panes::Pane::Sidebar, window)
            - if self.panel {
                self.pane_width(panes::Pane::Inspector, window)
            } else {
                0.
            }
    }

    fn path_segments(&self, window: &Window) -> Vec<Segment> {
        let width = self.path_bar_width(window);
        let retained = if width < 360. {
            1
        } else if width < 540. {
            2
        } else {
            4
        };

        let selected = (self.selected.len() == 1)
            .then(|| self.cursor.and_then(|i| self.entries.get(i)))
            .flatten()
            .filter(|f| self.selected.contains(&f.path));
        let (path, directory) = if self.search.open {
            return vec![];
        } else if let Some(file) = selected {
            (
                file.path.as_path(),
                file.kind == amplefile_core::EntryKind::Folder,
            )
        } else if self.special.is_some() {
            return vec![];
        } else {
            (self.path.as_path(), true)
        };
        let written = self.folder.as_ref().and_then(|folder| {
            folder
                .relative_path(path)
                .ok()
                .map(|relative| folder.root.join(relative))
        });
        let path = written.as_deref().unwrap_or(path);
        let (disk, label) = self
            .drives
            .rows
            .iter()
            .filter_map(|drive| {
                let mount = drive.mount_point.as_deref()?;
                path.starts_with(mount)
                    .then_some((mount, drive.name.as_str()))
            })
            .max_by_key(|(mount, _)| mount.components().count())
            .unwrap_or((Path::new("/"), "File System"));
        collapse(
            segments(
                path,
                disk,
                label,
                directory,
                self.special.is_none() && !self.search.open,
            ),
            retained,
        )
    }

    fn copy_path_segment(&mut self, path: &Path, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(
            path.to_string_lossy().into_owned(),
        ));
        self.path_copied = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1300))
                .await;
            let _ = view.update(cx, |v, cx| {
                v.path_copied = None;
                cx.notify()
            });
        }));
        cx.notify()
    }

    pub(crate) fn path_bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let width = self.path_bar_width(window);
        let start = div()
            .id("go-to-path")
            .tab_index(0)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus(|s| s.border_color(rgb(Color::AccentText)))
            .size(px(22.))
            .flex_shrink_0()
            .rounded(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .control_feedback()
            .child(
                svg()
                    .path("folder-open")
                    .size(px(15.))
                    .text_color(rgb(Color::TextMuted)),
            )
            .tooltip(|w, cx| Tooltip::new("Go to Folder…").build(w, cx));
        let start = Description::new("path-open", Role::Button, "Go to Folder")
            .press(start, cx.listener(|v, _, w, cx| v.open_path_sheet(w, cx)));
        let mut trail = div()
            .id("path-segments")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(3.))
            .overflow_x_scroll();
        let pieces = self.path_segments(window);
        let count = pieces.len();
        if pieces.is_empty() {
            trail = trail.child(if let Some(place) = self.special {
                place.name().into()
            } else {
                format!("Searching “{}”", self.place_name())
            });
        }
        for (i, segment) in pieces.into_iter().enumerate() {
            let path = segment.path;
            let copy = path.clone();
            let current = path.clone();
            let opens = segment.opens;
            let key = crate::accessibility::id(("path-segment", &path));
            let tooltip: SharedString = format!(
                "{}\nClick to copy the path{}",
                segment.detail,
                if segment.opens {
                    " · Double-click to open"
                } else {
                    ""
                }
            )
            .into();
            if i > 0 {
                trail = trail.child(
                    svg()
                        .path("forward")
                        .size(px(9.))
                        .flex_shrink_0()
                        .text_color(rgb(Color::TextMuted)),
                );
            }
            let crumb = div()
                .id(("crumb", i))
                .tab_index(0)
                .border_1()
                .border_color(gpui::transparent_black())
                .focus(|s| s.border_color(rgb(Color::AccentText)))
                .rounded(px(3.))
                .px(px(3.))
                .max_w(px(if width < 360. && i + 1 < count {
                    48.
                } else if width < 540. {
                    100.
                } else {
                    220.
                }))
                .min_w_0()
                .truncate()
                .control_feedback()
                .child(segment.label.clone())
                .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
                .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                    if e.click_count() == 1 {
                        v.copy_path_segment(&copy, cx)
                    } else if e.click_count() == 2 && opens && copy != v.path {
                        v.go(copy.clone(), w, cx)
                    }
                }));
            let crumb = if opens {
                let owner = cx.weak_entity();
                crumb
                    .context_menu(("path-context-menu", i), move |menu, _, _| {
                        let new_tab = owner.clone();
                        let tab = path.clone();
                        let window = path.clone();
                        menu.entry(PopupMenuItem::new("Open in New Tab").on_click(
                            move |_, _, cx| {
                                let _ = new_tab
                                    .update(cx, |_, cx| cx.emit(tabs::TabEvent::Open(tab.clone())));
                            },
                        ))
                        .entry(
                            PopupMenuItem::new("Open in New Window").on_click(move |_, _, cx| {
                                crate::window_book::new(window.clone(), cx);
                            }),
                        )
                    })
                    .into_any_element()
            } else {
                crumb.into_any_element()
            };
            trail = trail.child(
                Description::new(
                    ("path-segment", key.0),
                    if opens { Role::Link } else { Role::Button },
                    segment.label,
                )
                .properties(|node| node.set_description(segment.detail))
                .actions(
                    &[Action::Click],
                    Rc::new(cx.listener(move |v, _: &accesskit::ActionRequest, w, cx| {
                        if v.path_segments(w)
                            .iter()
                            .any(|segment| segment.path == current && segment.opens == opens)
                        {
                            if opens {
                                if current != v.path {
                                    v.go(current.clone(), w, cx);
                                }
                            } else {
                                v.copy_path_segment(&current, cx);
                            }
                        }
                    })),
                )
                .wrap(crumb),
            );
        }
        let mut status = if self.path_copied.is_some() {
            "Path copied".to_owned()
        } else if self.is_trash() {
            if self.search.open {
                format!("{} results", self.trash.visible.len())
            } else {
                String::new()
            }
        } else if self.search.open {
            self.search.status()
        } else if self.selected.is_empty() {
            places::item_count(self.entries.len())
        } else {
            format!("{} of {} selected", self.selected.len(), self.entries.len())
        };
        if self.path_copied.is_none()
            && width > 460.
            && !self.search.open
            && self.special.is_none()
            && let Some(space) = &self.drive_space
        {
            status.push_str(", ");
            status.push_str(space);
        }
        let bar = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(px(28.))
            .w_full()
            .gap(px(2.))
            .px(px(6.))
            .map(|bar| crate::views::with_separator(bar, gpui_component::Placement::Top))
            .text_size(px(11.))
            .text_color(rgb(Color::TextMuted))
            .child(start)
            .child(trail)
            .when(!self.loading && self.error.is_none(), |d| {
                d.child(
                    Description::new("path-status", Role::Status, status.clone())
                        .properties(|node| {
                            if self.path_copied.is_some() {
                                node.set_live(accesskit::Live::Polite);
                            }
                        })
                        .wrap(
                            div()
                                .min_w_0()
                                .max_w(gpui::relative(0.38))
                                .truncate()
                                .child(status),
                        ),
                )
            });
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .children(self.edits.jobs.clone())
            .child(Description::new("path-bar", Role::Navigation, "Path").wrap(bar))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsed_paths_retain_disk_identity_and_the_selected_leaf() {
        let disk = Path::new("/mnt/work");
        let leaf = disk.join("one/two/three/four/five/six/notes.md");
        let result = collapse(segments(&leaf, disk, "Work Drive", false, true), 4);
        let labels: Vec<_> = result.iter().map(|part| part.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Work Drive", "…", "four", "five", "six", "notes.md"]
        );
        assert_eq!(result[1].path, disk.join("one/two/three"));
        assert!(!result[1].opens);
        assert!(result[2].opens);
        assert_eq!(result.last().unwrap().path, leaf);
        assert!(!result.last().unwrap().opens);
        let narrow = collapse(segments(&leaf, disk, "Work Drive", false, true), 1);
        assert_eq!(narrow.len(), 3);
        assert_eq!(narrow.last().unwrap().path, leaf);
    }
}
