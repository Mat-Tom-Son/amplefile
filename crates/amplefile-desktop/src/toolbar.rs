use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::menus::MenuButton;
use crate::semantics::Description;
use crate::views::{BLUE, icon, row, styled_glyph, with_separator};
use accesskit::Role;
use amplefile_desktop::ui::{Field, IconButton, IconButtonSize, Palette, ToolGroup, Ui, tokens::*};
use gpui::{Div, FontWeight, Pixels, div, relative};
use gpui_component::{Placement, tooltip::Tooltip};

impl FileManager {
    fn toolbar_navigation(&self, ui: Ui, cx: &Context<Self>) -> impl IntoElement {
        ToolGroup::render(
            ui,
            [
                (
                    "Back",
                    "back",
                    !self.nav.back.is_empty(),
                    Self::history_back as fn(&mut Self, &mut Window, &mut Context<Self>),
                ),
                (
                    "Forward",
                    "forward",
                    !self.nav.forward.is_empty(),
                    Self::history_forward,
                ),
            ]
            .into_iter()
            .map(|(label, glyph, enabled, navigate)| {
                let control = IconButton::new(ui, glyph, label, glyph)
                    .disabled(!enabled)
                    .build();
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

    fn toolbar_panel(&self, ui: Ui, cx: &Context<Self>) -> impl IntoElement {
        let tooltip = if self.inspector.visible {
            "Hide Panel"
        } else {
            "Show Panel"
        };
        ToolGroup::render(
            ui,
            [
                Description::new("toolbar-panel", Role::Button, "Show or hide the panel")
                    .properties(|node| node.set_toggled(self.inspector.visible.into()))
                    .press(
                        IconButton::new(ui, "panel", tooltip, "panel")
                            .selected(self.inspector.visible)
                            .build(),
                        cx.listener(|this, _, _, cx| this.toggle_right_panel(cx)),
                    ),
            ],
        )
    }

    fn toolbar_search(&mut self, ui: Ui, w: &Window, cx: &Context<Self>) -> impl IntoElement {
        let focused = self.search.toolbar_focus.contains_focused(w, cx);
        let has_text = !self.search.input.read(cx).value().is_empty();
        let fraction = self.search.focus_motion.focus(focused, w);
        let label = format!("Search {}", self.nav.place_name());
        let tooltip = if self.nav.is_trash() {
            "Search Trash"
        } else {
            "Search names and contents"
        };
        let ring_opacity = if crate::appearance::is_light() {
            0.14
        } else {
            0.30
        };
        let field_ui = Ui {
            palette: Palette {
                accent: rgb(Color::ActiveSelection),
                ..ui.palette
            },
            ..ui
        };
        Field::toolbar_search(
            field_ui,
            "toolbar-search",
            focused || has_text,
            fraction,
            ring_opacity,
        )
        .key_context("SearchFiles")
        .track_focus(&self.search.toolbar_focus)
        .capture_action(
            cx.listener(|this, _: &gpui_component::input::Escape, w, cx| {
                this.end_search(w, cx);
                cx.stop_propagation();
            }),
        )
        .on_action(cx.listener(|this, _: &crate::search::NextMatch, w, cx| {
            if this.search.has_query && !this.nav.is_trash() {
                this.enter_search_results(w, cx);
            }
        }))
        .on_action(
            cx.listener(|this, _: &crate::search::PreviousMatch, w, cx| {
                if this.search.has_query && !this.nav.is_trash() {
                    this.choose_search_result(false, w, cx);
                }
            }),
        )
        .on_action(cx.listener(|this, _: &crate::search::OpenMatch, w, cx| {
            this.open_chosen_hit(w, cx);
        }))
        .tooltip(move |w, cx| Tooltip::new(tooltip).build(w, cx))
        .child(
            crate::semantics::input(
                "file-search",
                label,
                &self.search.input,
                cx,
                Field::toolbar_search_input(ui, &self.search.input),
            )
            .properties(|node| node.set_role(Role::SearchInput)),
        )
        .when(has_text, |search| {
            search.child(
                Description::new("clear-search-control", Role::Button, "Clear search").press(
                    IconButton::new(ui, "clear-search", "Clear Search", "close")
                        .size(IconButtonSize::SearchClear)
                        .build()
                        .mr(SPACE_6),
                    cx.listener(|this, _, w, cx| this.clear_search(w, cx)),
                ),
            )
        })
    }

    pub(super) fn toolbar(&mut self, w: &Window, cx: &Context<Self>) -> Div {
        let ui = crate::appearance::ui();
        let toolbar = row()
            .w_full()
            .h(TOOLBAR_HEIGHT)
            .flex_shrink_0()
            .gap(SPACE_10)
            .pl(SPACE_12)
            .pr(SPACE_14)
            .map(|pane| with_separator(pane, Placement::Bottom))
            .child(self.toolbar_navigation(ui, cx));
        let title = self.nav.place_name();
        let title_glyph = if self.nav.special.is_some() {
            icon(
                if self.nav.is_trash() {
                    "place-trash"
                } else {
                    "place-recents"
                },
                f32::from(SPACE_18),
                BLUE,
            )
            .into_any_element()
        } else {
            styled_glyph(
                true,
                self.nav
                    .folder
                    .as_ref()
                    .is_some_and(|f| f.root == self.nav.path),
                self.nav
                    .folder
                    .as_ref()
                    .filter(|f| f.root == self.nav.path)
                    .and_then(|f| self.sidebar.styles.get(&f.id)),
                f32::from(ui.metrics.toolbar_folder_icon()),
            )
            .into_any_element()
        };
        let toolbar = toolbar
            .child(
                Description::new("toolbar-title", Role::Heading, title.clone()).wrap(
                    row()
                        .ml(TOOLBAR_TITLE_OFFSET)
                        .max_w(relative(0.42))
                        .min_w_0()
                        .gap(SPACE_8)
                        .child(title_glyph)
                        .child(
                            ui.ellipsis(title, Text::Title)
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                ),
            )
            .child(div().flex_1().min_w_0());
        if self.nav.special.is_some() {
            return toolbar
                .child(self.toolbar_search(ui, w, cx))
                .child(self.toolbar_panel(ui, cx));
        }
        let view = cx.weak_entity();
        let focus = self.focus.clone();
        let panes = self.side_width(w)
            + if self.inspector.visible {
                self.panel_width(w)
            } else {
                0.
            };
        let center = w.viewport_size().width - Pixels::from(panes);
        let show_view_switch = !self.search.has_query
            && (center > NARROW_TOOLBAR_WIDTH
                || !self.search.toolbar_focus.contains_focused(w, cx));
        toolbar
            .when(show_view_switch, |toolbar| {
                toolbar.child(
                    Description::new("folder-view", Role::Group, "View").wrap(ToolGroup::render(
                        ui,
                        [
                            ("Icons", "grid", ViewMode::Icons),
                            ("List", "list", ViewMode::List),
                        ]
                        .into_iter()
                        .map(|(label, glyph, mode)| {
                            let selected = self.browser.mode == mode;
                            Description::new(label, Role::Button, label)
                                .properties(|node| node.set_toggled(selected.into()))
                                .press(
                                    IconButton::new(ui, label, label, glyph)
                                        .selected(selected)
                                        .build(),
                                    cx.listener(move |this, _, _, cx| {
                                        if this.browser.mode != mode {
                                            this.settle_file_contents();
                                        }
                                        this.browser.mode = mode;
                                        this.save_view(cx);
                                        this.browser.scroll = Default::default();
                                        cx.notify();
                                    }),
                                )
                        }),
                    )),
                )
            })
            .when_some(self.nav.folder.clone(), |toolbar, folder| {
                toolbar.child(ToolGroup::render(
                    ui,
                    [MenuButton::action(focus, move |menu, _, _| {
                        crate::folder_actions::menu(menu, view.clone(), folder.clone())
                    })],
                ))
            })
            .child(self.toolbar_search(ui, w, cx))
            .child(self.toolbar_panel(ui, cx))
    }
}
