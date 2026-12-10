use super::*;
use crate::menus::MenuButton;
use crate::semantics::Description;
use crate::views::{BLUE, icon, row, styled_glyph, with_separator};
use accesskit::Role;
use amplefile_desktop::ui::{IconButton, IconButtonSize, ToolGroup, Ui, tokens::*};
use gpui::{Div, FontWeight, div, relative};
use gpui_component::Placement;

impl FileManager {
    fn toolbar_navigation(&self, ui: Ui, cx: &Context<Self>) -> impl IntoElement {
        ToolGroup::render(
            ui,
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
        let tooltip = if self.panel {
            "Hide Panel"
        } else {
            "Show Panel"
        };
        ToolGroup::render(
            ui,
            [
                Description::new("toolbar-panel", Role::Button, "Show or hide the panel")
                    .properties(|node| node.set_toggled(self.panel.into()))
                    .press(
                        IconButton::new(ui, "panel", tooltip, "panel")
                            .selected(self.panel)
                            .build(),
                        cx.listener(|this, _, _, cx| this.toggle_right_panel(cx)),
                    ),
            ],
        )
    }

    fn toolbar_search(&self, ui: Ui, cx: &Context<Self>) -> impl IntoElement {
        Description::new("toolbar-search", Role::Button, "Search").press(
            IconButton::new(ui, "find", "Search", "search")
                .size(IconButtonSize::Search)
                .selected(self.search.open)
                .build(),
            cx.listener(|this, _, w, cx| this.toggle_search(w, cx)),
        )
    }

    pub(super) fn toolbar(&self, cx: &Context<Self>) -> Div {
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
        let title = self.place_name();
        let title_glyph = if self.special.is_some() {
            icon(
                if self.is_trash() {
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
                self.folder.as_ref().is_some_and(|f| f.root == self.path),
                self.folder
                    .as_ref()
                    .filter(|f| f.root == self.path)
                    .and_then(|f| self.extras.styles.get(&f.id)),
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
        if self.special.is_some() {
            return toolbar
                .child(self.toolbar_search(ui, cx))
                .child(self.toolbar_panel(ui, cx));
        }
        let view = cx.weak_entity();
        let focus = self.focus.clone();
        toolbar
            .when(!self.search.has_query, |toolbar| {
                toolbar.child(
                    Description::new("folder-view", Role::Group, "View").wrap(ToolGroup::render(
                        ui,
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
                                    IconButton::new(ui, label, label, glyph)
                                        .selected(selected)
                                        .build(),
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
                    )),
                )
            })
            .when_some(self.folder.clone(), |toolbar, folder| {
                toolbar.child(ToolGroup::render(
                    ui,
                    [MenuButton::action(focus, move |menu, _, _| {
                        crate::folder_actions::menu(menu, view.clone(), folder.clone())
                    })],
                ))
            })
            .child(self.toolbar_search(ui, cx))
            .child(self.toolbar_panel(ui, cx))
    }
}
