use super::*;
use crate::appearance::rgb;
use crate::controls::{ControlFeedback, icon_button};
use crate::menus::MenuButton;
use crate::semantics::Description;
use crate::views::{BLUE, CONTROL, MUTED, button, icon, row, styled_glyph, with_separator};
use accesskit::Role;
use gpui::{Div, FontWeight, div};
use gpui_component::{Placement, input::Input};

impl FileManager {
    fn toolbar_navigation(&self, cx: &Context<Self>) -> impl IntoElement {
        row().rounded_full().bg(rgb(CONTROL)).children(
            [
                (
                    "Back",
                    "back",
                    !self.direction.is_empty(),
                    Self::history_back as fn(&mut Self, &mut Window, &mut Context<Self>),
                ),
                (
                    "Forward",
                    "forward",
                    !self.forward.is_empty(),
                    Self::history_forward,
                ),
            ]
            .into_iter()
            .map(|(label, glyph, enabled, navigate)| {
                let control = icon_button(
                    glyph,
                    label,
                    glyph,
                    false,
                    enabled,
                    Some(crate::controls::FILE_MANAGER_PRESS_SCALE),
                );
                let description = Description::new(label, Role::Button, label);
                if enabled {
                    description
                        .press(
                            control,
                            cx.listener(move |this, _, w, cx| navigate(this, w, cx)),
                        )
                        .into_any_element()
                } else {
                    description
                        .properties(|node| node.set_disabled())
                        .wrap(control)
                        .into_any_element()
                }
            }),
        )
    }

    fn toolbar_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        Description::new("toolbar-panel", Role::Button, "Show or hide the panel")
            .properties(|node| node.set_toggled(self.panel.into()))
            .press(
                button("panel", "Show or Hide Panel", "panel", self.panel),
                cx.listener(|this, _, _, cx| this.toggle_right_panel(cx)),
            )
    }

    fn toolbar_search(&mut self, w: &Window, cx: &Context<Self>) -> impl IntoElement {
        let input = self.search.input.read(cx);
        let focused = self.search.toolbar_focus.contains_focused(w, cx);
        let has_text = !input.value().is_empty();
        let fraction = self.search.focus_motion.focus(focused, w);
        let field = gpui::Rgba {
            a: fraction,
            ..rgb(crate::appearance::theme::Color::Field)
        };
        let accent = gpui::rgb(crate::appearance::selection_color(true));
        let soft = if crate::appearance::is_light() {
            0.14
        } else {
            0.30
        };
        let label = format!("Search {}", self.place_name());
        let tooltip = if self.is_trash() {
            "Search Trash"
        } else {
            "Search names and contents"
        };
        row()
            .id("toolbar-search")
            .key_context("SearchFiles")
            .track_focus(&self.search.toolbar_focus)
            .capture_action(
                cx.listener(|this, _: &gpui_component::input::Escape, w, cx| {
                    this.end_search(w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_action(cx.listener(|this, _: &crate::search::NextMatch, w, cx| {
                if this.search.has_query && !this.is_trash() {
                    this.enter_search_results(w, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::search::PreviousMatch, w, cx| {
                    if this.search.has_query && !this.is_trash() {
                        this.choose_search_result(false, w, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &crate::search::OpenMatch, w, cx| {
                this.open_chosen_hit(w, cx);
            }))
            .h(px(32.))
            .min_w(px(34.))
            .rounded_full()
            .bg(rgb(CONTROL).blend(field))
            .when(focused || has_text, |search| search.w(px(236.)))
            .when(!focused && !has_text, |search| {
                search.w(px(34.)).flex_shrink_0().control_feedback()
            })
            .when(fraction > 0., |search| {
                search
                    .inset_outline(
                        px(fraction),
                        gpui::Rgba {
                            a: fraction,
                            ..accent
                        },
                    )
                    .shadow(vec![gpui::BoxShadow {
                        color: gpui::Rgba {
                            a: soft * fraction,
                            ..accent
                        }
                        .into(),
                        offset: gpui::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(3. * fraction),
                    }])
            })
            .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tooltip).build(w, cx))
            .child(
                crate::semantics::input(
                    "file-search",
                    label,
                    &self.search.input,
                    cx,
                    Input::new(&self.search.input)
                        .flex_1()
                        .min_w_0()
                        .min_h(px(32.))
                        .px(px(9.))
                        .prefix(icon("search", 16., MUTED))
                        .appearance(false),
                )
                .properties(|node| node.set_role(Role::SearchInput)),
            )
            .when(has_text, |search| {
                search.child(
                    Description::new("clear-search-control", Role::Button, "Clear search").press(
                        div()
                            .id("clear-search")
                            .size(px(20.))
                            .mr(px(6.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(crate::appearance::theme::Color::ControlSelected))
                            .control_feedback()
                            .tooltip(|w, cx| {
                                gpui_component::tooltip::Tooltip::new("Clear Search").build(w, cx)
                            })
                            .child(icon("close", 10., MUTED)),
                        cx.listener(|this, _, w, cx| this.clear_search(w, cx)),
                    ),
                )
            })
    }

    pub(super) fn toolbar(&mut self, w: &Window, cx: &Context<Self>) -> Div {
        if self.special.is_some() {
            return row()
                .w_full()
                .h(px(55.))
                .gap(px(8.))
                .px(px(10.))
                .map(|pane| with_separator(pane, Placement::Bottom))
                .child(self.toolbar_navigation(cx))
                .child(icon(
                    if self.is_trash() { "trash" } else { "history" },
                    20.,
                    BLUE,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.place_name()),
                )
                .child(self.toolbar_search(w, cx))
                .child(self.toolbar_panel(cx));
        }
        let view = cx.weak_entity();
        let focus = self.focus.clone();
        let center = f32::from(w.viewport_size().width)
            - self.side_width(w)
            - if self.panel { self.panel_width(w) } else { 0. };
        let show_view_switch = !self.search.has_query
            && (center > 480. || !self.search.toolbar_focus.contains_focused(w, cx));
        row()
            .w_full()
            .h(px(55.))
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(10.))
            .map(|pane| with_separator(pane, Placement::Bottom))
            .child(self.toolbar_navigation(cx))
            .child(styled_glyph(
                true,
                self.folder.as_ref().is_some_and(|f| f.root == self.path),
                self.folder
                    .as_ref()
                    .filter(|f| f.root == self.path)
                    .and_then(|f| self.extras.styles.get(&f.id)),
                20.,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .child(self.place_name()),
            )
            .when(show_view_switch, |toolbar| {
                toolbar.child(
                    Description::new("folder-view", Role::Group, "View").wrap(
                        row().rounded_full().bg(rgb(CONTROL)).children(
                            [
                                ("Icons", "grid", ViewMode::Icons),
                                ("List", "list", ViewMode::List),
                            ]
                            .into_iter()
                            .map(|(label, glyph, mode)| {
                                let selected = self.mode == mode;
                                Description::new(label, Role::Button, label)
                                    .properties(|node| node.set_toggled(selected.into()))
                                    .press(
                                        button(label, label, glyph, selected),
                                        cx.listener(move |this, _, _, cx| {
                                            if this.mode != mode {
                                                this.settle_file_contents();
                                            }
                                            this.mode = mode;
                                            this.save_view(cx);
                                            this.scroll = Default::default();
                                            cx.notify();
                                        }),
                                    )
                            }),
                        ),
                    ),
                )
            })
            .when_some(self.folder.clone(), |toolbar, folder| {
                toolbar.child(MenuButton::action(focus, move |menu, _, _| {
                    crate::folder_actions::menu(menu, view.clone(), folder.clone())
                }))
            })
            .child(self.toolbar_search(w, cx))
            .child(self.toolbar_panel(cx))
    }
}
