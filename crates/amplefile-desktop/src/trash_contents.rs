use super::*;
use crate::appearance::theme::Color;
use crate::semantics::{Click, Description};
use crate::trash::{self, Column};
use accesskit::{Action, Role};
use gpui_component::Sizable;
use std::rc::Rc;

fn cell(width: f32, column: usize) -> Div {
    div()
        .flex_shrink_0()
        .w(px(width))
        .min_w_0()
        .px(px(5.))
        .overflow_hidden()
        .when(column == 3, |d| d.text_right().pr(px(9.)))
}

fn trash_spinner() -> gpui::AnyElement {
    use gpui::{Animation, AnimationExt, PathBuilder, canvas, point};
    let ring = |fraction: f32| {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let center = bounds.center();
                let radius = px(5.);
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
                    let mut path = PathBuilder::stroke(px(2.));
                    path.move_to(xy(from));
                    path.arc_to(point(radius, radius), px(0.), large, true, xy(to));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, crate::appearance::rgb(color));
                    }
                }
            },
        )
        .size(px(12.))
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
    pub(crate) fn trash_files(&self, mut area: Div, w: &Window, cx: &Context<Self>) -> Div {
        if self.search.open {
            area = area.child(
                row()
                    .key_context("SearchFiles")
                    .gap(px(5.))
                    .px(px(8.))
                    .py(px(5.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .child(crate::semantics::input(
                                "trash-search-field",
                                "Search Trash",
                                &self.search.input,
                                cx,
                                Input::new(&self.search.input).w_full(),
                            )),
                    )
                    .child(
                        Description::new("trash-search-close", Role::Button, "Close Search").press(
                            button("trash-close-search", "Close Search", "close", false),
                            cx.listener(|v, _, w, cx| v.toggle_search(w, cx)),
                        ),
                    ),
            );
        }
        let mut list = column()
            .id("trash-contents")
            .key_context("Files Trash")
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(8.));
        let Some(contents) = &self.trash.list else {
            let mut empty = column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.));
            if let Some(e) = &self.error {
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
        let busy = self.trash.busy.is_some();
        let selected = !self.trash.saved.selected.is_empty();
        let available = self.trash.can_restore();
        let about = if selected && !available && contents.put_back_available {
            "The original location is unknown for this selection."
        } else {
            "Find deleted Chats and Connected Folders in Settings → Recently Deleted."
        };
        let pane_width = f32::from(w.viewport_size().width)
            - self.side_width(w)
            - if self.panel { self.panel_width(w) } else { 0. };
        let widths = [0.36, 0.33, 0.21, 0.10].map(|fraction| (pane_width - 17.).max(0.) * fraction);
        let actions = row()
            .flex_shrink_0()
            .gap(px(5.))
            .when(selected && contents.put_back_available, |d| {
                d.child(
                    Button::file_manager("put-back")
                        .accessible()
                        .compact()
                        .small()
                        .label("Put Back")
                        .disabled(busy || !available)
                        .on_click(cx.listener(|v, _, w, cx| v.put_back(w, cx))),
                )
            })
            .when(selected, |d| {
                d.child(
                    Button::file_manager("delete-immediately")
                        .accessible()
                        .compact()
                        .small()
                        .label("Delete Immediately…")
                        .disabled(busy)
                        .on_click(cx.listener(|v, _, w, cx| v.confirm_trash_delete(w, cx))),
                )
            })
            .child(
                Button::file_manager("empty-trash")
                    .accessible()
                    .compact()
                    .small()
                    .text_color(crate::appearance::rgb(Color::DangerText))
                    .label("Empty Trash…")
                    .disabled(busy || (contents.total_items == 0 && contents.stray_records == 0))
                    .on_click(cx.listener(|v, _, w, cx| v.confirm_empty_trash(w, cx))),
            );
        let bar = if pane_width < 540. {
            column().items_start()
        } else {
            row()
        };
        list = list.child(
            bar.w_full()
                .gap(px(6.))
                .px(px(4.))
                .py(px(8.))
                .child(
                    caption(about)
                        .min_w_0()
                        .when(pane_width >= 540., |d| d.flex_1()),
                )
                .child(actions),
        );
        if let Some(progress) = self.trash.busy {
            list = list.child(
                crate::semantics::Description::new("trash-busy", accesskit::Role::Status, progress)
                    .properties(|node| node.set_live(accesskit::Live::Polite))
                    .wrap(caption(progress).px(px(4.)).pb(px(6.))),
            );
        }
        let mut head = with_separator(row().h(px(28.)).w_full().flex_shrink_0(), Placement::Bottom);
        for (i, key) in Column::ALL.into_iter().enumerate() {
            let arrow = (self.trash.saved.sort == key).then_some(if self.trash.saved.ascending {
                "chevron-up"
            } else {
                "chevron-down"
            });
            head = head.child(
                Description::new(("trash-column", i), Role::ColumnHeader, key.label())
                    .properties(|node| {
                        if self.trash.saved.sort == key {
                            let ascending = self.trash.saved.ascending;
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
                        cell(widths[i], i)
                            .id(("trash-column", i))
                            .truncate()
                            .control_feedback()
                            .text_color(rgb(MUTED))
                            .flex()
                            .items_center()
                            .gap(amplefile_desktop::ui::tokens::SPACE_4)
                            .child(div().min_w_0().truncate().child(match key {
                                Column::Deleted if pane_width < 500. => "Deleted",
                                Column::Location if pane_width < 500. => "Location",
                                _ => key.label(),
                            }))
                            .children(arrow.map(|name| {
                                amplefile_desktop::ui::icons::glyph(
                                    name,
                                    amplefile_desktop::ui::tokens::SPACE_12,
                                )
                            })),
                        cx.listener(move |v, _, _, cx| v.sort_trash(key, cx)),
                    ),
            );
        }
        list = list.child(head);
        if self.trash.visible.is_empty() {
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
            list = list.child(caption(message).m_auto());
        } else {
            let rows = uniform_list(
                "trash-list",
                self.trash.visible.len(),
                cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            v.trash.item(i).map(|item| {
                                let selected = v.trash.saved.selected.contains(&item.id);
                                let name = cell(widths[0], 0)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(super::views::entry_glyph(
                                        Path::new(&item.name),
                                        item.directory,
                                        20.,
                                    ))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .child(item.name.clone()),
                                    );
                                let foreground = if selected {
                                    gpui::rgb(crate::appearance::selection_text())
                                } else {
                                    rgb(MUTED)
                                };
                                let mut r = row()
                                    .id(("trash-row", i))
                                    .overflow_hidden()
                                    .when(selected, |r| r.text_color(foreground))
                                    .w_full()
                                    .h(px(27.))
                                    .rounded(px(5.))
                                    .map(|r| {
                                        if selected {
                                            r.filled_feedback(crate::appearance::rgb(
                                                Color::ActiveSelection,
                                            ))
                                        } else if i % 2 == 1 {
                                            r.filled_feedback(crate::appearance::rgb(Color::Stripe))
                                        } else {
                                            r.control_feedback()
                                        }
                                    })
                                    .child(name);
                                for (col, txt) in [
                                    trash::location_text(item),
                                    trash::deleted_text(item),
                                    trash::size_text(item),
                                ]
                                .into_iter()
                                .enumerate()
                                {
                                    r = r.child(
                                        cell(widths[col + 1], col + 1)
                                            .text_color(foreground)
                                            .child(div().w_full().min_w_0().truncate().child(txt)),
                                    );
                                }
                                let id = item.id.clone();
                                let select: Click =
                                    Rc::new(cx.listener(move |v, e: &ClickEvent, w, cx| {
                                        cx.stop_propagation();
                                        let row = (0..v.trash.visible.len()).position(|i| {
                                            v.trash.item(i).is_some_and(|item| item.id == id)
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
                                            let previous = v.trash.last_click.replace(id.clone());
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
                                    node.set_size_of_set(v.trash.visible.len());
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
            .track_scroll(self.scroll.clone())
            .size_full();
            list = list.child(
                Description::new("trash-items", Role::ListBox, "Trash contents")
                    .focused_with(self.focus.clone())
                    .properties(|node| {
                        node.set_multiselectable();
                        if let Some(item) = self.trash.cursor().and_then(|i| self.trash.item(i)) {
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
                            let current = v.trash.cursor().unwrap_or(0);
                            let index = if req.action == Action::ScrollDown {
                                current.saturating_add(page)
                            } else {
                                current.saturating_sub(page)
                            };
                            if !v.trash.visible.is_empty() {
                                v.select_trash(
                                    index.min(v.trash.visible.len() - 1),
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
                                v.trash.clear_selection();
                                v.focus.focus(w);
                                cx.notify();
                            }))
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
                    .gap(px(8.))
                    .px(px(4.))
                    .py(px(5.))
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
