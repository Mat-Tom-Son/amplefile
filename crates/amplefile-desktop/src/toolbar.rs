use super::*;

impl FileManager {
    pub(super) fn toolbar(&self, cx: &Context<Self>) -> Div {
        if self.special.is_some() {
            return row()
                .w_full()
                .h(px(55.))
                .gap(px(8.))
                .px(px(10.))
                .map(|pane| with_separator(pane, Placement::Bottom))
                .child(
                    row()
                        .rounded_full()
                        .bg(rgb(CONTROL))
                        .child(
                            icon_button(
                                "recent-back",
                                "Back",
                                "back",
                                false,
                                !self.direction.is_empty(),
                            )
                            .when(!self.direction.is_empty(), |b| {
                                b.on_click(cx.listener(|this, _, w, cx| this.history_back(w, cx)))
                            }),
                        )
                        .child(
                            icon_button(
                                "recent-forward",
                                "Forward",
                                "forward",
                                false,
                                !self.forward.is_empty(),
                            )
                            .when(!self.forward.is_empty(), |b| {
                                b.on_click(
                                    cx.listener(|this, _, w, cx| this.history_forward(w, cx)),
                                )
                            }),
                        ),
                )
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
                        button("trash-search", "Search", "search", self.search.open)
                            .on_click(cx.listener(|v, _, w, cx| v.toggle_search(w, cx))),
                    )
                })
                .when(!self.is_trash(), |d| {
                    d.child(
                        button("recent-refresh", "Refresh", "refresh", false)
                            .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
                    )
                })
                .child(
                    button("recent-panel", "Show or Hide Panel", "panel", self.panel).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.panel = !this.panel;
                            this.mark_current_reply_seen();
                            cx.notify()
                        }),
                    ),
                );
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
            .child(
                row()
                    .rounded_full()
                    .bg(rgb(CONTROL))
                    .child(
                        icon_button("back", "Back", "back", false, !self.direction.is_empty())
                            .when(!self.direction.is_empty(), |b| {
                                b.on_click(cx.listener(|this, _, w, cx| this.history_back(w, cx)))
                            }),
                    )
                    .child(
                        icon_button(
                            "forward",
                            "Forward",
                            "forward",
                            false,
                            !self.forward.is_empty(),
                        )
                        .when(!self.forward.is_empty(), |b| {
                            b.on_click(cx.listener(|this, _, w, cx| this.history_forward(w, cx)))
                        }),
                    ),
            )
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
                row()
                    .rounded_full()
                    .bg(rgb(CONTROL))
                    .child(
                        button("icons", "Icon View", "grid", self.mode == ViewMode::Icons)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mode = ViewMode::Icons;
                                this.save_view(cx);
                                this.scroll = Default::default();
                                cx.notify()
                            })),
                    )
                    .child(
                        button("list", "List View", "list", self.mode == ViewMode::List).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.mode = ViewMode::List;
                                this.save_view(cx);
                                this.scroll = Default::default();
                                cx.notify()
                            }),
                        ),
                    ),
            )
            .child(
                Button::new("actions")
                    .compact()
                    .label("⋯")
                    .tooltip("Actions")
                    .dropdown_menu(move |menu, _, _| {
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
                        .menu("New Folder…", Box::new(super::file_actions::NewFolder))
                        .menu("Paste", Box::new(super::file_actions::PasteFiles))
                        .separator()
                        .menu("Refresh", Box::new(Refresh))
                        .menu("Show Hidden Files", Box::new(ShowHidden))
                    }),
            )
            .child(
                button("refresh", "Refresh", "refresh", false)
                    .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
            )
            .child(
                button("find", "Search", "search", self.search.open)
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_search(w, cx))),
            )
            .child(
                button("panel", "Show or Hide Panel", "panel", self.panel).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.panel = !this.panel;
                        this.mark_current_reply_seen();
                        cx.notify()
                    },
                )),
            )
    }
}
