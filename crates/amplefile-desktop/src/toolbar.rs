use super::*;
use crate::appearance::rgb;
use crate::controls::icon_button;
use crate::menus::MenuButton;
use crate::semantics::Description;
use crate::views::{BLUE, CONTROL, button, icon, row, styled_glyph, with_separator};
use accesskit::Role;
use gpui::{Div, FontWeight, div};
use gpui_component::Placement;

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

    pub(super) fn toolbar(&self, cx: &Context<Self>) -> Div {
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
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.place_name()),
                )
                .child(
                    Description::new("toolbar-search", Role::Button, "Search").press(
                        button("special-search", "Search", "search", self.search.open),
                        cx.listener(|v, _, w, cx| v.toggle_search(w, cx)),
                    ),
                )
                .child(self.toolbar_panel(cx));
        }
        let view = cx.weak_entity();
        let focus = self.focus.clone();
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
            .when(!self.search.has_query, |toolbar| {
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
            .child(
                Description::new("toolbar-search", Role::Button, "Search").press(
                    button("find", "Search", "search", self.search.open),
                    cx.listener(|this, _, w, cx| this.toggle_search(w, cx)),
                ),
            )
            .child(self.toolbar_panel(cx))
    }
}
