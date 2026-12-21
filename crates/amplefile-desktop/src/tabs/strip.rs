//! Tab strip presentation, keyboard navigation, and drag and drop.
use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::controls::ControlFeedback;
use crate::motion::control_glyph;
use amplefile_desktop::ui::tokens::TAB_GAP;
use gpui::Div;

pub(crate) struct FolderTabStrip(pub(super) gpui::WeakEntity<FileTabs>);

impl Render for FolderTabStrip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |tabs, cx| tabs.tab_strip(window, cx))
            .unwrap_or_else(|_| div())
    }
}

impl Tab {
    fn accepts_file_drop(&self, cx: &App) -> bool {
        self.view.as_ref().map_or_else(
            || self.saved.special().is_none(),
            |view| {
                let nav = &view.read(cx).nav;
                nav.special.is_none() && !nav.unavailable
            },
        )
    }
}

impl FileTabs {
    fn move_tab(&mut self, dragged: u64, target: u64, side: DropSide, cx: &mut Context<Self>) {
        let (Some(from), Some(over)) = (self.index_of(dragged), self.index_of(target)) else {
            return;
        };
        let Some(to) = drop_index(from, over, side) else {
            return;
        };
        if from == to {
            return;
        }
        let active = self.tabs[self.active].id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.revealed_tab = None;
        if let Some(index) = self.index_of(active) {
            self.active = index;
        }
        self.tabs_changed(cx);
        cx.notify();
    }

    fn strip_keys(&mut self, event: &gpui::KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let Some(next) = tab_key_target(&event.keystroke.key, self.active, self.tabs.len()) else {
            return;
        };
        if next != self.active {
            self.activate(next, w, cx);
            self.strip_focus.focus(w);
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn transfer_to_tab(
        &self,
        tab_id: u64,
        paths: Vec<PathBuf>,
        cut: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.index_of(tab_id).and_then(|index| self.tabs.get(index)) else {
            return;
        };
        if tab.accepts_file_drop(cx)
            && let Some(view) = self.front_view()
        {
            let destination = tab.path(cx);
            view.update(cx, |view, cx| {
                view.review_transfer(paths, destination, cut, w, cx)
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DropSide {
    Before,
    After,
}

fn drop_index(from: usize, over: usize, side: DropSide) -> Option<usize> {
    if from == over {
        return None;
    }
    Some(over - usize::from(from < over) + usize::from(side == DropSide::After))
}

fn tab_key_target(key: &str, active: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        "left" => Some(active.saturating_sub(1)),
        "right" => Some((active + 1).min(last)),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

#[derive(Clone)]
struct DraggedTab {
    id: u64,
    strip: gpui::EntityId,
    title: gpui::SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .px_2()
            .py_1()
            .bg(rgb(Color::Button))
            .text_color(rgb(Color::Text))
            .text_size(crate::appearance::ui().metrics.font(tokens::Text::Compact))
            .child(self.title.clone())
    }
}

impl FileTabs {
    fn tab_strip(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use amplefile_desktop::ui::FolderTabs;
        let dragging = cx.has_active_drag();
        if !dragging {
            self.drop_mark = None;
        }
        if self.show_bar || self.tabs.len() > 1 {
            let ui = crate::appearance::ui();
            let now = std::time::Instant::now();
            let reduced = crate::appearance::reduce_motion();
            let (tab_hover, control_hover) = crate::appearance::tab_hover_colors();
            self.closing_tabs
                .retain(|exit| !reduced && exit.active(now));
            if !self.closing_tabs.is_empty() {
                window.request_animation_frame();
            }
            let mut strip = FolderTabs::strip(ui, "folder-tab-strip")
                .track_scroll(&self.strip_scroll)
                .track_focus(&self.strip_focus)
                .on_key_down(cx.listener(Self::strip_keys));
            use crate::semantics::Description;
            use accesskit::Role;
            let owner = cx.entity_id();
            let mut item_index = 0;
            let mut active_item = 0;
            let mut tab_slots = Vec::with_capacity(self.tabs.len());
            // An auto-sized scrolling flexbox can shrink the remaining tabs
            // during collapse and overshoot the Add tool's final position.
            let mut preferred_width = 6. - f32::from(TAB_GAP)
                + self
                    .closing_tabs
                    .iter()
                    .map(|exit| exit.width_with_gap(now))
                    .sum::<f32>();
            for (i, (tab, label)) in self.tabs.iter_mut().zip(&self.labels).enumerate() {
                let tab_id = tab.id;
                let accepts_file_drop = tab.accepts_file_drop(cx);
                let entry = &mut tab.entry;
                for exit in self
                    .closing_tabs
                    .iter()
                    .filter(|exit| exit.before == Some(tab_id))
                {
                    strip = strip.child(exit.element(now, true));
                    item_index += 1;
                }
                let name = label.name.clone();
                let tooltip = label.tooltip.clone();
                let selected = i == self.active;
                if selected {
                    active_item = item_index;
                }
                tab_slots.push((tab_id, item_index));
                item_index += 1;
                let compact = self.tab_chrome.borrow().compact(tab_id);
                let hover_group = gpui::SharedString::from(format!("folder-tab-{tab_id}"));
                let drag_source = cx.weak_entity();
                let marker = self
                    .drop_mark
                    .filter(|(id, _)| *id == tab_id)
                    .map(|(_, side)| side);
                let close = (!compact).then(|| {
                    Description::new(
                        ("close-tab-control", tab_id),
                        Role::Button,
                        format!("Close {name}"),
                    )
                    .identified_by(crate::accessibility::id((owner, "close-tab", tab_id)))
                    .press(
                        FolderTabs::tool(tokens::TAB_CLOSE_SIZE)
                            .id(("close-tab", tab_id))
                            .mr(tokens::SPACE_5)
                            .opacity(if selected { 1. } else { 0. })
                            .group_hover(hover_group.clone(), |s| s.opacity(1.))
                            .in_focus(|s| s.opacity(1.))
                            .child(
                                div()
                                    .id(("close-tab-ink", tab_id))
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .text_color(rgb(Color::TextMuted))
                                    .hover(|s| s.bg(control_hover).text_color(rgb(Color::Text)))
                                    .transition_feedback(110, None)
                                    .child(control_glyph("close-12", tokens::SPACE_10, 0.)),
                            ),
                        cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            if let Some(index) = this.index_of(tab_id) {
                                this.close(index, w, cx);
                            }
                        }),
                    )
                });
                let tab = FolderTabs::tab(selected)
                    .id(("folder-tab", tab_id))
                    .group(hover_group)
                    .when(!reduced, |tab_view| {
                        tab_view.capture_paint(tab.paint.clone())
                    })
                    .when_some(tooltip.clone(), |tab, text| {
                        tab.tooltip(move |_, cx| crate::controls::tooltip(text.clone(), cx))
                    })
                    .on_drag(
                        DraggedTab {
                            id: tab_id,
                            strip: owner,
                            title: name.clone(),
                        },
                        move |tab, _, _, cx| {
                            let _ = drag_source.update(cx, |tabs, _| tabs.drop_mark = None);
                            cx.new(|_| tab.clone())
                        },
                    )
                    .when(dragging, |tab| {
                        tab.on_drag_move::<DraggedTab>(cx.listener(
                            move |tabs, event: &gpui::DragMoveEvent<DraggedTab>, _, cx| {
                                let drag = event.drag(cx);
                                let at = event.event.position;
                                let next = if drag.strip == owner
                                    && event.bounds.contains(&at)
                                    && tabs.strip_scroll.bounds().contains(&at)
                                {
                                    (drag.id != tab_id).then_some((
                                        tab_id,
                                        if at.x < event.bounds.center().x {
                                            DropSide::Before
                                        } else {
                                            DropSide::After
                                        },
                                    ))
                                } else if tabs.drop_mark.is_some_and(|(id, _)| id == tab_id) {
                                    None
                                } else {
                                    return;
                                };
                                if tabs.drop_mark != next {
                                    tabs.drop_mark = next;
                                    cx.notify();
                                }
                            },
                        ))
                    })
                    .on_drop(cx.listener(move |tabs, drag: &DraggedTab, _, cx| {
                        if drag.strip == owner {
                            let side = tabs
                                .drop_mark
                                .take()
                                .filter(|(id, _)| *id == tab_id)
                                .map_or(DropSide::Before, |(_, side)| side);
                            tabs.move_tab(drag.id, tab_id, side, cx);
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }))
                    .when(!selected, |tab| tab.hover(|s| s.bg(tab_hover)))
                    .child(FolderTabs::title(ui, name.clone(), selected, compact))
                    .children(close)
                    .when_some(marker, |tab, side| {
                        let line = FolderTabs::drop_marker(ui.palette.accent);
                        tab.child(match side {
                            DropSide::Before => line.left_0(),
                            DropSide::After => line.right_0(),
                        })
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Middle,
                        cx.listener(move |tabs, _, w, cx| {
                            cx.stop_propagation();
                            if let Some(index) = tabs.index_of(tab_id) {
                                tabs.close(index, w, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |tabs, event: &gpui::MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            tabs.open_tab_menu(tab_id, event.position, w, cx);
                        }),
                    );
                // AppKit reports acceptance from registered drop types.
                // A special tab accepts tab reordering, never a file transfer.
                let tab = tab.when(accepts_file_drop, |tab| {
                    tab.on_transfer(
                        crate::transfers::Dragged::move_on_drop,
                        cx.listener(move |tabs, drag: &crate::transfers::Dragged, w, cx| {
                            cx.stop_propagation();
                            tabs.transfer_to_tab(tab_id, drag.paths(), w.is_move_drop(), w, cx);
                        }),
                    )
                    .on_drop(cx.listener(
                        move |tabs, paths: &gpui::ExternalPaths, w, cx| {
                            cx.stop_propagation();
                            tabs.transfer_to_tab(tab_id, paths.paths().to_vec(), false, w, cx);
                        },
                    ))
                });
                let tab = Description::new(("folder-tab-control", tab_id), Role::Tab, name)
                    .identified_by(crate::accessibility::id((owner, "folder-tab", tab_id)))
                    .properties(|node| {
                        node.set_selected(selected);
                        if let Some(path) = tooltip {
                            node.set_description(path.to_string());
                        }
                    })
                    .press(
                        tab,
                        cx.listener(move |this, _, w, cx| {
                            if let Some(index) = this.index_of(tab_id) {
                                this.activate(index, w, cx);
                            }
                        }),
                    );
                let minimum = if selected {
                    tokens::TAB_ACTIVE_MIN
                } else {
                    tokens::TAB_INACTIVE_MIN
                };
                let (tab, width) = entry.apply(tab, minimum, window);
                preferred_width += width + f32::from(TAB_GAP);
                strip = strip.child(tab);
            }
            for exit in self
                .closing_tabs
                .iter()
                .filter(|exit| exit.before.is_none())
            {
                strip = strip.child(exit.element(now, false));
            }
            strip = strip.w(gpui::Pixels::from(preferred_width));
            let add = Description::new("add-tab-control", Role::Button, "New Tab").press(
                FolderTabs::tool(tokens::TAB_ADD_SIZE)
                    .id("add-tab")
                    .text_color(rgb(Color::TextMuted))
                    .hover(|s| s.bg(control_hover).text_color(rgb(Color::Text)))
                    .map(|mut tool| {
                        let mut transition = crate::controls::transition(110, Some(0.94));
                        if let Some(press) = transition.press.as_mut() {
                            // The themed button selector in styles.css
                            // overrides the scale transition, but not :active.
                            press.down = std::time::Duration::ZERO;
                            press.up = std::time::Duration::ZERO;
                        }
                        tool.interactivity().set_style_transition(transition);
                        tool
                    })
                    .child(control_glyph("plus", tokens::ICON, 0.)),
                cx.listener(|this, _, w, cx| {
                    this.open_special(SpecialPlace::Recents, w, cx);
                }),
            );
            let chrome = self.tab_chrome.clone();
            let scroll = self.strip_scroll.clone();
            let selected = self.tabs[self.active].id;
            if self.revealed_tab != Some(selected) {
                self.strip_scroll.scroll_to_item(active_item);
                self.revealed_tab = Some(selected);
            }
            let frame = gpui::canvas(
                |_, _, _| (),
                move |viewport, (), window, _| {
                    let mut chrome = chrome.borrow_mut();
                    let compact = tab_slots.iter().filter_map(|&(id, slot)| {
                        let bounds = scroll.bounds_for_item(slot)?;
                        (bounds.size.width <= tokens::TAB_COMPACT_MAX).then_some(id)
                    });
                    if chrome.sync_compact(compact) {
                        window.request_animation_frame();
                    }
                    let Some(bounds) = scroll.bounds_for_item(active_item) else {
                        return;
                    };
                    let mut frame = chrome.sample(selected, bounds, window);
                    frame.origin += scroll.offset();
                    let frame = frame.intersect(&viewport.intersect(&scroll.bounds()));
                    if !frame.is_empty() {
                        window.paint_quad(gpui::quad(
                            frame,
                            tokens::RADIUS_CONTROL,
                            rgb(Color::Button),
                            gpui::Pixels::ZERO,
                            gpui::transparent_black(),
                            gpui::BorderStyle::Solid,
                        ));
                    }
                },
            )
            .absolute()
            .inset_0();
            return FolderTabs::bar(ui, rgb(Color::Border))
                .child(frame)
                .child(
                    Description::new("folder-tabs", Role::TabList, "Folder Tabs")
                        .identified_by(crate::accessibility::id((owner, "folder-tabs")))
                        .focused_with(self.strip_focus.clone())
                        .wrap(strip),
                )
                .child(add);
        } else {
            *self.tab_chrome.borrow_mut() = Default::default();
            self.closing_tabs.clear();
            self.revealed_tab = None;
            for tab in &mut self.tabs {
                tab.entry = TabEntry::default();
            }
        }
        div()
    }
}

#[cfg(test)]
mod strip_tests {
    use super::*;

    #[test]
    fn drop_halves_preserve_the_order_of_tabs_that_are_not_dragged() {
        use DropSide::*;
        for (from, over, side, expected) in [
            (0, 2, Before, ['B', 'A', 'C', 'D']),
            (0, 2, After, ['B', 'C', 'A', 'D']),
            (3, 1, Before, ['A', 'D', 'B', 'C']),
            (3, 1, After, ['A', 'B', 'D', 'C']),
            (1, 2, Before, ['A', 'B', 'C', 'D']),
            (2, 1, After, ['A', 'B', 'C', 'D']),
        ] {
            let mut tabs = vec!['A', 'B', 'C', 'D'];
            let tab = tabs.remove(from);
            tabs.insert(drop_index(from, over, side).unwrap(), tab);
            assert_eq!(tabs, expected);
        }
        assert_eq!(drop_index(1, 1, Before), None);
        assert_eq!(drop_index(1, 1, After), None);
    }

    #[test]
    fn keyboard_focus_moves_one_tab_or_to_the_requested_endpoint() {
        for (key, active, count, expected) in [
            ("left", 0, 4, Some(0)),
            ("left", 2, 4, Some(1)),
            ("right", 1, 4, Some(2)),
            ("right", 3, 4, Some(3)),
            ("home", 2, 4, Some(0)),
            ("end", 1, 4, Some(3)),
            ("right", 0, 1, Some(0)),
            ("right", 0, 0, None),
            ("tab", 0, 4, None),
        ] {
            assert_eq!(tab_key_target(key, active, count), expected);
        }
    }
}
