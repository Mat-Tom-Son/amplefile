use super::*;
use crate::connected_folder_icons::{self as catalog, Icon, PAGE_SIZE};
use amplefile_desktop::ui::{icons, tokens};
use gpui::SharedString;
use gpui_component::{Selectable as _, h_flex, v_flex};

pub(super) struct Picker {
    pub search: Entity<InputState>,
    pub group: &'static str,
    query: String,
    results: Vec<&'static Icon>,
    pub page: usize,
}

impl Picker {
    pub fn new(w: &mut Window, cx: &mut Context<Customize>) -> Self {
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Search icons"));
        cx.subscribe(&search, |view: &mut Customize, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value();
                let picker = &mut view.icon_picker;
                if query.as_str() == picker.query {
                    return;
                }
                if !query.is_empty() {
                    picker.group = "all";
                }
                picker.update(&query);
                cx.notify();
            }
        })
        .detach();
        Self {
            search,
            group: "popular",
            query: String::new(),
            results: catalog::search("", "popular"),
            page: 0,
        }
    }

    fn update(&mut self, query: &str) {
        self.query = query.to_owned();
        self.results = catalog::search(query, self.group);
        self.page = 0;
    }

    pub fn choose_group(
        &mut self,
        group: &'static str,
        w: &mut Window,
        cx: &mut Context<Customize>,
    ) {
        self.group = group;
        self.search
            .update(cx, |input, cx| input.set_value("", w, cx));
        self.update("");
        cx.notify();
    }

    pub(super) fn reveal(
        &mut self,
        selected: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Customize>,
    ) {
        let Some(selected) = selected else { return };
        if !self.results.iter().any(|icon| icon.name == selected) {
            self.choose_group("all", w, cx);
        }
        self.reveal_changed_icon(Some(selected), cx);
    }

    pub(super) fn reveal_changed_icon(
        &mut self,
        selected: Option<&str>,
        cx: &mut Context<Customize>,
    ) {
        self.page = self
            .results
            .iter()
            .position(|icon| Some(icon.name.as_str()) == selected)
            .map_or(0, |index| index / PAGE_SIZE);
        cx.notify();
    }

    pub fn pages(&self) -> usize {
        self.results.len().div_ceil(PAGE_SIZE).max(1)
    }

    pub fn visible(&self) -> &[&'static Icon] {
        let start = self.page * PAGE_SIZE;
        &self.results[start..(start + PAGE_SIZE).min(self.results.len())]
    }

    pub fn render(
        &self,
        view: &Customize,
        viewport: gpui::Pixels,
        cx: &Context<Customize>,
    ) -> gpui::Div {
        let ui = crate::appearance::ui();
        let selected = view.selected_icon().unwrap_or("folder");
        let mut grid = CustomizePane::icon_grid(viewport);
        for &icon in self.visible() {
            let active = selected == icon.name.as_str();
            grid = grid.child(
                CustomizePane::icon_cell(
                    Button::new(SharedString::from(icon.name.clone())).ghost(),
                )
                .accessible_as(accesskit::Role::Button, format!("Use {} Icon", icon.label))
                .accessible_properties(move |node| node.set_toggled(active.into()))
                .tooltip(icon.label.clone())
                .selected(active)
                .disabled(view.busy)
                .child(catalog::glyph(
                    &icon.name,
                    active,
                    f32::from(CUSTOMIZE_ICON_SIZE),
                    if active {
                        ui.palette.link
                    } else {
                        ui.palette.muted
                    },
                ))
                .on_click(cx.listener(move |view, _, w, cx| view.set_icon(&icon.name, w, cx))),
            );
        }
        if self.visible().is_empty() {
            grid = grid.child(crate::views::caption("No Icons Found"));
        }
        let content = v_flex()
            .gap(SPACE_10)
            .px(SPACE_14)
            .pt(SPACE_12)
            .pb(SPACE_18)
            .child(crate::semantics::input(
                "connected-folder-icon-search",
                "Search Connected Folder icons",
                &self.search,
                cx,
                Field::input(
                    ui,
                    FieldKind::Customize,
                    Input::new(&self.search)
                        .prefix(icons::glyph("search", SMALL_ICON).text_color(ui.palette.subtle)),
                ),
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(SPACE_4)
                    .children(catalog::groups().iter().map(|group| {
                        Button::new(SharedString::from(group.id.clone()))
                            .ghost()
                            .design(ButtonSize::Compact)
                            .label(group.label.clone())
                            .accessible()
                            .accessible_properties({
                                let selected = group.id == self.group;
                                move |node| node.set_toggled(selected.into())
                            })
                            .selected(group.id == self.group)
                            .on_click(cx.listener(move |view, _, w, cx| {
                                view.icon_picker.choose_group(&group.id, w, cx)
                            }))
                    })),
            )
            .child(grid)
            .when(self.pages() > 1, |body| {
                body.child(
                    h_flex()
                        .justify_center()
                        .gap(SPACE_8)
                        .child(
                            Button::new("previous-icon-page")
                                .child(icons::glyph("back", tokens::SMALL_ICON))
                                .accessible_as(accesskit::Role::Button, "Previous Icon Page")
                                .tooltip("Previous Icon Page")
                                .disabled(self.page == 0)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.icon_picker.page = view.icon_picker.page.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(crate::views::caption(format!(
                            "{} / {}",
                            self.page + 1,
                            self.pages()
                        )))
                        .child(
                            Button::new("next-icon-page")
                                .child(icons::glyph("forward", tokens::SMALL_ICON))
                                .accessible_as(accesskit::Role::Button, "Next Icon Page")
                                .tooltip("Next Icon Page")
                                .disabled(self.page + 1 >= self.pages())
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.icon_picker.next();
                                    cx.notify();
                                })),
                        ),
                )
            });
        SettingsRow::section(ui, "Icon", Card::render(ui, [content]))
    }

    pub fn next(&mut self) {
        self.page = (self.page + 1).min(self.pages() - 1);
    }
}

impl Customize {
    pub(super) fn selected_icon(&self) -> Option<&'static str> {
        self.appearance["iconName"]
            .as_str()
            .and_then(catalog::resolve)
    }

    pub(super) fn set_icon(&mut self, name: &str, w: &Window, cx: &mut Context<Self>) {
        if self.selected_icon() != Some(name) {
            self.change_appearance(
                AppearanceAct::Apply {
                    proposal: None,
                    color: None,
                    icon: Some(name.into()),
                    banner_image: None,
                },
                w,
                cx,
            );
        }
    }
}
