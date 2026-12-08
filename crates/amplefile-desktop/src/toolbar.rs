use super::*;
use crate::menus::{MenuButton, MenuItems};
use crate::semantics::Description;
use accesskit::Role;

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
                let control = icon_button(glyph, label, glyph, false, enabled);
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
        let label = if self.panel {
            "Hide Panel"
        } else {
            "Show Panel"
        };
        Description::new("toolbar-panel", Role::Button, label)
            .properties(|node| node.set_toggled(self.panel.into()))
            .press(
                button("panel", "Show or Hide Panel", "panel", self.panel),
                cx.listener(|this, _, _, cx| {
                    this.panel = !this.panel;
                    this.mark_current_reply_seen();
                    cx.notify()
                }),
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
                .when(self.is_trash(), |d| {
                    d.child(
                        Description::new("toolbar-search", Role::Button, "Search").press(
                            button("trash-search", "Search", "search", self.search.open),
                            cx.listener(|v, _, w, cx| v.toggle_search(w, cx)),
                        ),
                    )
                })
                .when(!self.is_trash(), |d| {
                    d.child(
                        Description::new("toolbar-refresh", Role::Button, "Refresh").press(
                            button("recent-refresh", "Refresh", "refresh", false),
                            cx.listener(|this, _, w, cx| this.load(w, cx)),
                        ),
                    )
                })
                .child(self.toolbar_panel(cx));
        }
        let organize = self.folder.clone();
        let target = self.path.clone();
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
            .child(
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
            .child(MenuButton::action(focus.clone(), move |menu, _, _| {
                crate::folder_actions::menu(
                    super::commands::place_menu(
                        menu.action_context(focus.clone()),
                        view.clone(),
                        target.clone(),
                        true,
                    ),
                    view.clone(),
                    organize.clone(),
                )
                .separator()
                .command("New Folder…", Box::new(super::file_actions::NewFolder))
                .command("Paste", Box::new(super::file_actions::PasteFiles))
                .separator()
                .command("Refresh", Box::new(Refresh))
                .command("Show Hidden Files", Box::new(ShowHidden))
            }))
            .child(
                Description::new("toolbar-refresh", Role::Button, "Refresh").press(
                    button("refresh", "Refresh", "refresh", false),
                    cx.listener(|this, _, w, cx| this.load(w, cx)),
                ),
            )
            .child(
                Description::new("toolbar-search", Role::Button, "Search").press(
                    button("find", "Search", "search", self.search.open),
                    cx.listener(|this, _, w, cx| this.toggle_search(w, cx)),
                ),
            )
            .child(self.toolbar_panel(cx))
    }
}
