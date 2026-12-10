use super::*;
use crate::menus::MenuButton;
use crate::semantics::Description;
use crate::views::{BLUE, icon, row, styled_glyph, with_separator};
use accesskit::Role;
use amplefile_desktop::ui::{IconButton, IconButtonSize, ToolGroup, Ui, tokens::*};
use gpui::{Div, FontWeight};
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

    fn toolbar_search(&mut self, ui: Ui, window: &Window, cx: &Context<Self>) -> gpui::AnyElement {
        if self.search.open {
            return self.toolbar_search_field(window, cx).into_any_element();
        }
        Description::new("toolbar-search", Role::Button, "Search")
            .press(
                IconButton::new(ui, "find", "Search", "search")
                    .size(IconButtonSize::Search)
                    .selected(self.search.open)
                    .build(),
                cx.listener(|this, _, w, cx| this.toggle_search(w, cx)),
            )
            .into_any_element()
    }

    pub(super) fn toolbar(&mut self, window: &Window, cx: &Context<Self>) -> Div {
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
        let title = ui
            .ellipsis(self.place_name(), Text::Title)
            .flex_1()
            .font_weight(FontWeight::SEMIBOLD);
        if self.special.is_some() {
            return toolbar
                .child(icon(
                    if self.is_trash() { "trash" } else { "history" },
                    f32::from(SPACE_20),
                    BLUE,
                ))
                .child(title)
                .child(self.toolbar_search(ui, window, cx))
                .child(self.toolbar_panel(ui, cx));
        }
        let view = cx.weak_entity();
        let focus = self.focus.clone();
        toolbar
            .child(styled_glyph(
                true,
                self.folder.as_ref().is_some_and(|f| f.root == self.path),
                self.folder
                    .as_ref()
                    .filter(|f| f.root == self.path)
                    .and_then(|f| self.extras.styles.get(&f.id)),
                f32::from(SPACE_20),
            ))
            .child(title)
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
            .child(self.toolbar_search(ui, window, cx))
            .child(self.toolbar_panel(ui, cx))
    }
}
