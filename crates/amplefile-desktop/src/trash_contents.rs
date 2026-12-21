use super::*;
use crate::appearance::theme::Color;
use crate::semantics::{Click, Description};
use crate::trash::{self, Column};
use accesskit::{Action, Role};
use amplefile_desktop::ui::{
    Button as DesignButton, ButtonVariant, ColumnHeader, EmptyFiles, FileRow, TrashBar, tokens,
};
use gpui::Pixels;
use std::rc::Rc;

fn trash_spinner() -> gpui::AnyElement {
    use gpui::{Animation, AnimationExt, PathBuilder, canvas, point};
    let ring = |fraction: f32| {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let center = bounds.center();
                let radius = tokens::SPACE_5;
                let angle = (fraction - 0.25) * std::f32::consts::TAU;
                let start = angle - std::f32::consts::FRAC_PI_4;
                let end = angle + std::f32::consts::FRAC_PI_4;
                let xy = |angle: f32| {
                    point(
                        center.x + radius * angle.cos(),
                        center.y + radius * angle.sin(),
                    )
                };
                for (from, to, large, color) in [
                    (end, start, true, Color::Border),
                    (start, end, false, Color::AccentText),
                ] {
                    let mut path = PathBuilder::stroke(tokens::SPACE_2);
                    path.move_to(xy(from));
                    path.arc_to(point(radius, radius), Pixels::ZERO, large, true, xy(to));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, crate::appearance::rgb(color));
                    }
                }
            },
        )
        .size(tokens::SPACE_12)
    };
    if crate::appearance::reduce_motion() {
        ring(0.).into_any_element()
    } else {
        ring(0.)
            .with_animation(
                "trash-spin",
                Animation::new(std::time::Duration::from_millis(800)).repeat(),
                move |_, t| ring(t),
            )
            .into_any_element()
    }
}

impl FileManager {
    pub(crate) fn trash_files(&self, area: Div, w: &Window, cx: &Context<Self>) -> Div {
        let ui = crate::appearance::file_ui();
        let mut list = column()
            .id("trash-contents")
            .key_context(crate::file_actions::list_context(self.nav.special))
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .w_full();
        let Some(contents) = &self.browser.trash.list else {
            let mut empty = column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(tokens::SPACE_8);
            if let Some(e) = &self.chrome.error {
                let message = format!("Couldn’t load the Trash. {e}");
                empty = empty.child(caption(message)).child(
                    Description::new("trash-retry", Role::Button, "Try Again").press(
                        text_button("trash-retry", "Try Again"),
                        cx.listener(|v, _, w, cx| v.read_trash(w, cx)),
                    ),
                );
            } else {
                empty = empty
                    .child(trash_spinner())
                    .child(caption("Loading Trash…"));
            }
            return area.child(list.child(empty)).child(self.path_bar(w, cx));
        };
        let busy = self.browser.trash.busy.is_some();
        let selected = !self.browser.trash.saved.selected.is_empty();
        let available = self.browser.trash.can_restore();
        let about = if selected && !available && contents.put_back_available {
            "The original location is unknown for this selection."
        } else {
            "Find deleted Chats and Connected Folders in Settings → Recently Deleted."
        };
        let width = self.contents_width(w);
        let widths = TrashBar::columns(width);
        let focused = self.focus.is_focused(w) && w.is_window_active();
        let actions = TrashBar::actions()
            .when(selected && contents.put_back_available, |d| {
                d.child(
                    Description::new("put-back", Role::Button, "Put Back").press(
                        DesignButton::new(ui, "put-back", "Put Back")
                            .disabled(busy || !available)
                            .build(),
                        cx.listener(|v, _, w, cx| v.put_back(w, cx)),
                    ),
                )
            })
            .when(selected, |d| {
                d.child(
                    Description::new("delete-immediately", Role::Button, "Delete Immediately…")
                        .press(
                            DesignButton::new(ui, "delete-immediately", "Delete Immediately…")
                                .disabled(busy)
                                .build(),
                            cx.listener(|v, _, w, cx| v.confirm_trash_delete(w, cx)),
                        ),
                )
            })
            .child(
                Description::new("empty-trash", Role::Button, "Empty Trash…").press(
                    DesignButton::new(ui, "empty-trash", "Empty Trash…")
                        .variant(ButtonVariant::Danger)
                        .disabled(
                            busy || (contents.total_items == 0 && contents.stray_records == 0),
                        )
                        .build(),
                    cx.listener(|v, _, w, cx| v.confirm_empty_trash(w, cx)),
                ),
            );
        list = list.child(
            TrashBar::layout()
                .child(TrashBar::note(
                    ui,
                    about,
                    width <= tokens::TRASH_NARROW_WIDTH,
                ))
                .child(actions),
        );
        if let Some(progress) = self.browser.trash.busy {
            list = list.child(
                crate::semantics::Description::new("trash-busy", accesskit::Role::Status, progress)
                    .properties(|node| node.set_live(accesskit::Live::Polite))
                    .wrap(caption(progress).px(tokens::SPACE_4).pb(tokens::SPACE_6)),
            );
        }
        let mut head = ColumnHeader::bar(ui, rgb(Color::Border));
        for (i, key) in Column::ALL.into_iter().enumerate() {
            if widths[i] == Pixels::ZERO {
                continue;
            }
            let arrow = (self.browser.trash.saved.sort == key).then_some(
                if self.browser.trash.saved.ascending {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
            );
            head = head.child(
                Description::new(("trash-column", i), Role::ColumnHeader, key.label())
                    .properties(|node| {
                        if self.browser.trash.saved.sort == key {
                            let ascending = self.browser.trash.saved.ascending;
                            node.set_sort_direction(if ascending {
                                accesskit::SortDirection::Ascending
                            } else {
                                accesskit::SortDirection::Descending
                            });
                            node.set_description(if ascending {
                                "Ascending"
                            } else {
                                "Descending"
                            });
                        }
                    })
                    .press(
                        ColumnHeader::sort_cell(ui, key.label(), key == Column::Size)
                            .id(("trash-column", i))
                            .w(widths[i])
                            .flex_shrink_0()
                            .control_feedback()
                            .when(arrow.is_some(), |cell| cell.text_color(ui.palette.text))
                            .children(arrow.map(|name| {
                                amplefile_desktop::ui::icons::glyph(name, tokens::FILE_SORT_ICON)
                            })),
                        cx.listener(move |v, _, _, cx| v.sort_trash(key, cx)),
                    ),
            );
        }
        list = list.child(head);
        if self.browser.trash.visible.is_empty() {
            let message = if contents.items.is_empty() && !contents.unavailable_volumes.is_empty() {
                "No items found on the drives AmpleFile checked.".into()
            } else if contents.items.is_empty() {
                "The Trash is empty.".into()
            } else {
                format!(
                    "No items in the Trash match “{}”",
                    self.search.input.read(cx).value().trim()
                )
            };
            list = list.child(EmptyFiles::layout(ui).child(message));
        } else {
            let rows = uniform_list(
                "trash-list",
                self.browser.trash.visible.len(),
                cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            v.browser.trash.item(i).map(|item| {
                                let selected = v.browser.trash.saved.selected.contains(&item.id);
                                let name = FileRow::name()
                                    .w(widths[0])
                                    .flex_shrink_0()
                                    .child(FileRow::icon().child(super::views::file_glyph(
                                        Path::new(&item.name),
                                        item.directory,
                                        f32::from(tokens::FILE_ROW_ICON),
                                    )))
                                    .child(ui.ellipsis(item.name.clone(), tokens::Text::Body));
                                let r = FileRow::render(ui, i % 2 == 1, selected, focused)
                                    .id(("trash-row", i))
                                    .child(name)
                                    .children(
                                        [
                                            trash::location_text(item),
                                            trash::deleted_text(item),
                                            trash::size_text(item),
                                        ]
                                        .into_iter()
                                        .zip(widths.into_iter().skip(1))
                                        .enumerate()
                                        .filter(|(_, (_, width))| *width > Pixels::ZERO)
                                        .map(
                                            |(column, (text, width))| {
                                                FileRow::detail(ui, selected && focused)
                                                    .w(width)
                                                    .flex_shrink_0()
                                                    .when(column == 2, |cell| {
                                                        cell.pr(tokens::FILE_SIZE_INSET)
                                                            .text_right()
                                                    })
                                                    .child(text)
                                            },
                                        ),
                                    );
                                let id = item.id.clone();
                                let select: Click =
                                    Rc::new(cx.listener(move |v, e: &ClickEvent, w, cx| {
                                        cx.stop_propagation();
                                        let row =
                                            (0..v.browser.trash.visible.len()).position(|i| {
                                                v.browser
                                                    .trash
                                                    .item(i)
                                                    .is_some_and(|item| item.id == id)
                                            });
                                        if let Some(row) = row {
                                            let m = e.modifiers();
                                            v.select_trash(
                                                row,
                                                m.shift,
                                                m.control || m.platform,
                                                w,
                                                cx,
                                            );
                                            let previous =
                                                v.browser.trash.last_click.replace(id.clone());
                                            if previous.as_ref() == Some(&id)
                                                && e.click_count() == 2
                                                && !m.shift
                                                && !m.control
                                                && !m.platform
                                            {
                                                v.put_back(w, cx);
                                            }
                                        }
                                    }));
                                let click = select.clone();
                                let key = crate::accessibility::id(("trash-item", &item.id));
                                Description::new(
                                    ("trash-item", key.0),
                                    Role::ListBoxOption,
                                    item.name.clone(),
                                )
                                .identified_by(key)
                                .properties(|node| {
                                    node.set_selected(selected);
                                    node.set_size_of_set(v.browser.trash.visible.len());
                                    node.set_position_in_set(i + 1);
                                    node.set_description(format!(
                                        "Was in {}, deleted {}, {}",
                                        trash::location_text(item),
                                        trash::deleted_text(item),
                                        trash::size_text(item),
                                    ));
                                })
                                .actions(
                                    &[Action::Focus, Action::Click, Action::ScrollIntoView],
                                    Rc::new(move |_, w, cx| select(&ClickEvent::default(), w, cx)),
                                )
                                .wrap(r.on_click(move |event, w, cx| click(event, w, cx)))
                            })
                        })
                        .collect()
                }),
            )
            .track_scroll(self.browser.scroll.clone())
            .size_full();
            list = list.child(
                Description::new("trash-items", Role::ListBox, "Trash contents")
                    .focused_with(self.focus.clone())
                    .properties(|node| {
                        node.set_multiselectable();
                        if let Some(item) = self
                            .browser
                            .trash
                            .cursor()
                            .and_then(|i| self.browser.trash.item(i))
                        {
                            node.set_active_descendant(crate::accessibility::id((
                                "trash-item",
                                &item.id,
                            )));
                        }
                    })
                    .actions(
                        &[Action::ScrollUp, Action::ScrollDown],
                        Rc::new(cx.listener(|v, req: &accesskit::ActionRequest, w, cx| {
                            let page = ((f32::from(w.bounds().size.height) / 32.).floor() as usize)
                                .saturating_sub(3)
                                .max(1);
                            let current = v.browser.trash.cursor().unwrap_or(0);
                            let index = if req.action == Action::ScrollDown {
                                current.saturating_add(page)
                            } else {
                                current.saturating_sub(page)
                            };
                            if !v.browser.trash.visible.is_empty() {
                                v.select_trash(
                                    index.min(v.browser.trash.visible.len() - 1),
                                    false,
                                    false,
                                    w,
                                    cx,
                                );
                            }
                        })),
                    )
                    .wrap(
                        div()
                            .id("trash-list-background")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.browser.trash.clear_selection();
                                v.focus.focus(w);
                                cx.notify();
                            }))
                            .px(tokens::SPACE_8)
                            .pt(tokens::SPACE_4)
                            .child(rows),
                    ),
            );
        }
        if contents.truncated {
            list = list.child(caption(format!(
                "Showing {} of {} Trash items.",
                contents.items.len(),
                contents.total_items
            )));
        }
        if !contents.unavailable_volumes.is_empty() {
            let notice = trash::unavailable_trash_notice(&contents.unavailable_volumes);
            list = list.child(
                row()
                    .gap(tokens::SPACE_8)
                    .px(tokens::SPACE_4)
                    .py(tokens::SPACE_5)
                    .child(
                        Description::new("trash-unavailable-volumes", Role::Status, notice.clone())
                            .properties(|node| node.set_live(accesskit::Live::Polite))
                            .wrap(caption(notice).min_w_0()),
                    )
                    .child(
                        Description::new("trash-retry-volumes", Role::Button, "Try Again").press(
                            text_button("trash-retry-volumes", "Try Again"),
                            cx.listener(|v, _, w, cx| v.read_trash(w, cx)),
                        ),
                    ),
            );
        }
        area.child(list).child(self.path_bar(w, cx))
    }
}
