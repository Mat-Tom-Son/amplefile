#[path = "inspector.rs"]
mod inspector;
pub(crate) use inspector::InspectorState;
#[path = "trash_contents.rs"]
mod trash_contents;
use super::chat::PanelTab;
use super::places::{bytes, kind_label};
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::{Button, ControlFeedback, text_button};
use crate::semantics::Description;
use accesskit::Role;
use amplefile_core::EntryKind;
use amplefile_desktop::ui::{Button as DesignButton, ButtonSize, Chip, Field, Toggle, tokens};
use gpui::{ClickEvent, Div, FontWeight, Pixels, SharedString, div, uniform_list};
use gpui_component::Placement;

pub(super) const SIDE: Color = Color::Sidebar;
const MAIN: Color = Color::Window;
const INSPECT: Color = Color::Panel;
const LINE: Color = Color::Border;
const TEXT: Color = Color::Text;
pub(super) const MUTED: Color = Color::TextMuted;
pub(super) const CONTROL: Color = Color::Button;
pub(super) const ACTIVE: Color = Color::ButtonHover;
pub(super) const BLUE: Color = Color::AccentText;

fn announcement(id: &'static str, role: Role, message: &str) -> impl IntoElement + use<> {
    Description::new(id, role, message)
        .properties(|node| {
            node.set_live(if role == Role::Alert {
                accesskit::Live::Assertive
            } else {
                accesskit::Live::Polite
            })
        })
        .wrap(div().size_0())
}

impl FileManager {
    fn announcements(&self) -> Div {
        let error = self.chrome.error.as_ref().map(|error| {
            if self.nav.is_trash() && self.browser.trash.list.is_none() {
                format!("Couldn’t load the Trash. {error}")
            } else {
                error.clone()
            }
        });
        div()
            .absolute()
            .size_0()
            .children(error.map(|text| announcement("window-error", Role::Alert, &text)))
            .children(
                self.chrome
                    .operation_notice
                    .as_ref()
                    .map(|notice| match notice {
                        OperationNotice::Notice(text) | OperationNotice::Success(text) => {
                            announcement("window-notice", Role::Status, text)
                        }
                        OperationNotice::Error(text) => {
                            announcement("operation-error", Role::Alert, text)
                        }
                    }),
            )
    }
}

pub(super) fn row() -> Div {
    div().flex().items_center()
}
pub(super) fn column() -> Div {
    div().flex().flex_col()
}

// A one-pixel separator only needs a one-pixel draw. GPUI's bordered div
// submits pane-sized quads and clips them in the Linux fragment shader.
pub(super) fn with_separator(pane: Div, edge: Placement) -> Div {
    let pane = pane.relative();
    let line = div().absolute().bg(rgb(LINE));
    let (pane, line) = match edge {
        Placement::Left => (
            pane.pl(tokens::SPACE_1),
            line.left_0().top_0().bottom_0().w(tokens::SPACE_1),
        ),
        Placement::Right => (
            pane.pr(tokens::SPACE_1),
            line.right_0().top_0().bottom_0().w(tokens::SPACE_1),
        ),
        Placement::Top => (
            pane.pt(tokens::SPACE_1),
            line.top_0().left_0().right_0().h(tokens::SPACE_1),
        ),
        Placement::Bottom => (
            pane.pb(tokens::SPACE_1),
            line.bottom_0().left_0().right_0().h(tokens::SPACE_1),
        ),
    };
    pane.child(line)
}
pub(super) fn icon(name: &'static str, pixels: f32, color: Color) -> impl IntoElement {
    amplefile_desktop::ui::icons::glyph(name, Pixels::from(pixels)).text_color(rgb(color))
}
fn tint(color: u32, target: u32, amount: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |result, s| {
        let component =
            (((color >> s) & 255) * (100 - amount) + ((target >> s) & 255) * amount) / 100;
        result | (component << s)
    })
}
#[cfg(target_os = "linux")]
pub(super) fn entry_glyph(path: &Path, folder: bool, size: f32) -> Div {
    if folder {
        glyph(true, false, size)
    } else {
        div()
            .size(Pixels::from(size))
            .flex_shrink_0()
            .child(crate::file_icons::file(path, size))
    }
}

pub(super) fn file_glyph(path: &Path, folder: bool, size: f32) -> Div {
    if folder {
        file_folder_art(false, None, Pixels::from(size))
    } else {
        amplefile_desktop::ui::FileArtwork::from_path(path)
            .render(Pixels::from(size), Pixels::from(size) > tokens::ICON_GUTTER)
    }
}

pub(super) fn file_folder_art(
    connected: bool,
    style: Option<&crate::folder_panel::FolderStyle>,
    size: Pixels,
) -> Div {
    if style.is_some_and(|style| style.icon.is_some()) {
        return styled_glyph(true, connected, style, f32::from(size * 1.16));
    }
    let (tab, front) = folder_fills(connected, style);
    amplefile_desktop::ui::FileArtwork::folder(size, gpui::rgb(tab), gpui::rgb(front))
}

fn folder_fills(connected: bool, style: Option<&crate::folder_panel::FolderStyle>) -> (u32, u32) {
    use crate::appearance::{Accent, selection_color, settings, theme};
    let base = match style {
        Some(style) => Some(style.color),
        None if connected => Some(theme::CONNECTED_FOLDER_ART),
        None if settings().accent != Accent::System => Some(selection_color(true)),
        None => None,
    };
    base.map_or(theme::FOLDER_ART, |color| {
        (
            amplefile_core::mix_color(color, theme::ON_ACCENT, 0.80),
            amplefile_core::mix_color(color, theme::ON_ACCENT, 0.62),
        )
    })
}
pub(super) fn glyph(folder: bool, connected: bool, n: f32) -> Div {
    styled_glyph(folder, connected, None, n)
}
pub(super) fn styled_glyph(
    folder: bool,
    connected: bool,
    style: Option<&crate::folder_panel::FolderStyle>,
    n: f32,
) -> Div {
    let width = Pixels::from(n);
    let shell = div().relative().w(width).flex_shrink_0();
    if !folder {
        return shell.h(width * 0.82).flex().justify_center().child(
            div()
                .w(width * 0.60)
                .h(width * 0.8)
                .rounded(width * 0.06)
                .bg(rgb(Color::DocumentPaper))
                .flex()
                .flex_col()
                .justify_end()
                .gap(width * 0.08)
                .p(width * 0.08)
                .child(div().h(width * 0.045).bg(rgb(Color::DocumentRule)))
                .child(div().h(width * 0.09).bg(rgb(Color::DocumentInk))),
        );
    }
    let (tab, front) = folder_fills(connected, style);
    // The released .fm-ic-folder is 1.16em wide with a tab
    // extending 0.10em above the body and a front inset by 0.13em.
    let em = width / 1.16;
    shell
        .h(em * 0.94)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(em * 0.44)
                .h(em * 0.16)
                .rounded_tl(em * 0.07)
                .rounded_tr(em * 0.07)
                .bg(gpui::rgb(tab)),
        )
        .child(
            div()
                .absolute()
                .top(em * 0.10)
                .left_0()
                .bottom_0()
                .w_full()
                .rounded(em * 0.08)
                .bg(gpui::rgb(tab)),
        )
        .child(
            div()
                .absolute()
                .top(em * 0.23)
                .bottom_0()
                .left_0()
                .w_full()
                .rounded(em * 0.08)
                .bg(gpui::rgb(front))
                .border_t(em * 0.03)
                .border_color(gpui::Rgba {
                    a: 0.35,
                    ..gpui::rgb(crate::appearance::theme::ON_ACCENT)
                })
                .when_some(style.and_then(|s| s.icon), |d, glyph| {
                    d.flex().items_center().justify_center().child(
                        crate::connected_folder_icons::glyph(
                            glyph,
                            true,
                            n * 0.31,
                            gpui::rgb(style.map_or(
                                crate::appearance::theme::FOLDER_SYMBOL_INK,
                                |s| {
                                    tint(s.color, crate::appearance::theme::FOLDER_SYMBOL_SHADE, 24)
                                },
                            )),
                        ),
                    )
                }),
        )
}
pub(super) fn caption(text: impl Into<SharedString>) -> Div {
    crate::appearance::geometry()
        .text(div(), tokens::Text::Compact)
        .text_color(rgb(MUTED))
        .child(text.into())
}
impl FileManager {
    fn info(
        &mut self,
        pane: &gpui::ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.nav.is_trash() {
            return self.trash_info();
        }
        if self.nav.special.is_some() {
            return self.recents_info();
        }
        if let Some((path, kind)) = self.search.inspected_path() {
            return self.entry_info(
                &FileEntry {
                    name: places::folder_name(path),
                    path: path.to_owned(),
                    kind,
                    size_bytes: None,
                    modified: None,
                },
                cx,
            );
        }
        if self.browser.selected.len() > 1 {
            return self.selection_info();
        }
        if let Some(entry) = self.browser.single_selected_entry().cloned() {
            return self.entry_info(&entry, cx);
        }
        let connected = self
            .nav
            .folder
            .as_ref()
            .is_some_and(|folder| folder.root == self.nav.path);
        if self.current_folder_has_item_details(cx) {
            return self.entry_info(
                &FileEntry {
                    name: self.nav.place_name(),
                    path: self.nav.path.clone(),
                    kind: EntryKind::Folder,
                    size_bytes: None,
                    modified: None,
                },
                cx,
            );
        }
        let (heading, layout, tile_height) = self.folder_heading(connected, pane, window, cx);
        let count = places::item_count(self.browser.entries.len());
        let ui = crate::appearance::ui();
        let scroll = &crate::semantics::FocusScroll::Pane(pane.clone());
        let mut content = column()
            .w_full()
            .items_center()
            .px(tokens::SPACE_16)
            .pt(tokens::SPACE_6 + tokens::BORDER)
            .pb(tokens::SPACE_12)
            .child(heading)
            .child(
                ui.metrics
                    .text(row(), tokens::Text::Compact)
                    .gap(tokens::SPACE_8)
                    .mt(tokens::SPACE_3)
                    .mb(layout.summary_gap)
                    .justify_center()
                    .text_color(ui.palette.muted)
                    .child(crate::semantics::text(
                        "folder-item-count",
                        count.clone(),
                        count,
                    ))
                    .child("·")
                    .child(self.size_value(&self.nav.path, cx)),
            );
        if connected {
            let mut controls = row()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .gap(tokens::SPACE_8)
                .justify_center();
            if self
                .search
                .smart
                .status
                .as_ref()
                .is_some_and(|status| status.master_enabled)
                || self.search.smart.error.is_some()
            {
                controls = controls.child(self.smart_search_tile(tile_height, scroll, cx));
            }
            if let Some(e) = &self.search.smart.error {
                content = content.child(caption(e.clone()));
            }
            controls = controls.child(
                crate::semantics::Description::new(
                    "customize-connected-folder",
                    accesskit::Role::Button,
                    "Customize",
                )
                .reveal_in(scroll)
                .press(
                    DesignButton::new(ui, "customize-connected-folder", "Customize")
                        .size(ButtonSize::Tile)
                        .icon("options")
                        .fill_row()
                        .build()
                        .into_element()
                        .min_h(tile_height),
                    cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.nav.folder.clone() {
                            crate::customize::open(f, this.state.clone(), cx)
                        }
                    }),
                ),
            );
            content = content.child(controls);
            content = content.children(self.automation_read_notice(cx));
            let all_templates = self.inspector.folder_panel.templates.clone();
            if !all_templates.is_empty() {
                use crate::controls::{
                    AutomationSwitch, DisclosureBody, DisclosureRows, disclosure_caret,
                };
                use amplefile_desktop::ui::motion::DISCLOSURE_HOVER_MS;

                let automations_focus = self
                    .inspector
                    .folder_panel
                    .automations_focus
                    .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone();
                let templates = self.suggested_automations(cx);
                let expanded = !self.inspector.folder_panel.templates_collapsed;
                let hide_generate = self.hide_generate_automations(cx);
                let has_hidden = templates.len() < all_templates.len();
                let group = SharedString::from("automation-disclosure");
                let owner = cx.weak_entity();
                let template_menu_items: Vec<(String, String, bool)> = all_templates
                    .iter()
                    .filter(|t| t["existing"] != true)
                    .filter_map(|t| {
                        let id = t["templateId"].as_str()?.to_owned();
                        let title = t["title"].as_str().unwrap_or("Automation").to_owned();
                        let hidden = !templates.iter().any(|row| row["templateId"] == id);
                        Some((id, title, hidden))
                    })
                    .collect();
                let settings_menu = crate::menus::MenuButton::popup(
                    "automation-settings-menu",
                    "Automation Options",
                    "",
                    self.focus.clone(),
                    move |mut menu, _, _| {
                        for (id, title, hidden) in &template_menu_items {
                            let owner = owner.clone();
                            let id = id.clone();
                            let show = *hidden;
                            menu = menu.entry(
                                crate::menus::PopupMenuItem::new(title.clone())
                                    .checked(!hidden)
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |v, cx| {
                                            v.set_automation_visibility(id.clone(), show, cx);
                                        });
                                    }),
                            );
                        }
                        if has_hidden {
                            let owner = owner.clone();
                            menu = menu.entry(
                                crate::menus::PopupMenuItem::new("Show All Automations").on_click(
                                    move |_, _, cx| {
                                        let _ = owner.update(cx, |v, cx| {
                                            v.restore_all_automations(cx);
                                        });
                                    },
                                ),
                            );
                        }
                        if !template_menu_items.is_empty() {
                            menu = menu.separator();
                        }
                        let owner = owner.clone();
                        menu.entry(
                            crate::menus::PopupMenuItem::new("Show “Generate Automation Ideas”")
                                .checked(!hide_generate)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |v, cx| {
                                        v.toggle_generate_automations_button(cx);
                                    });
                                }),
                        )
                    },
                )
                .icon(
                    "options",
                    amplefile_desktop::ui::IconButtonSize::ChatHeading,
                )
                .reveal_in("automation-disclosure", automations_focus.clone());
                let heading = row()
                    .id("automation-disclosure-row")
                    .group(group.clone())
                    .w_full()
                    .items_center()
                    .gap(tokens::SPACE_4)
                    .child(
                        div().flex_1().min_w_0().child(
                            Description::new("info-automations", Role::Button, "Automations")
                                .focused_with(automations_focus)
                                .reveal_in(scroll)
                                .properties(|node| node.set_expanded(expanded))
                                .press(
                                    ui.metrics
                                        .text(row(), tokens::Text::Compact)
                                        .id("automation-disclosure")
                                        .w_full()
                                        .h(ui.metrics.automation_heading())
                                        .pl(tokens::SPACE_4)
                                        .pr(tokens::SPACE_6)
                                        .rounded(tokens::RADIUS_COMPACT)
                                        .justify_between()
                                        .hover(|style| style.bg(ui.palette.hover))
                                        .transition_feedback(DISCLOSURE_HOVER_MS, None)
                                        .font_family(crate::appearance::interface_semibold_family())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Automations")
                                        .child(disclosure_caret(group, expanded)),
                                    cx.listener(|v, _, _, cx| v.toggle_automation_list(cx)),
                                )
                                .inset_focus(),
                        ),
                    )
                    .child(settings_menu);
                let switches_busy = self.inspector.folder_panel.changing
                    || self.inspector.folder_panel.templates_loading
                    || self.inspector.folder_panel.templates_error.is_some();
                let can_generate = self.can_generate_automation_ideas(cx);
                let rows = DisclosureRows::default();
                let (min_row, padding) = amplefile_desktop::ui::FolderHeader::automation_row(
                    pane.bounds().size.height,
                    ui.metrics,
                    templates.len(),
                );
                let body = expanded.then(|| {
                    let mut wrapper = column()
                        .w_full()
                        .min_w_0()
                        .pt(tokens::SPACE_4)
                        .gap(tokens::SPACE_8);
                    if !templates.is_empty() {
                        let card = column()
                            .w_full()
                            .min_w_0()
                            .rounded(tokens::RADIUS_CARD)
                            .border(tokens::BORDER)
                            .border_color(ui.palette.card_border)
                            .bg(ui.palette.card)
                            .children(templates.into_iter().enumerate().map(|(i, t)| {
                                let template = t.clone();
                                let enabled = t["enabled"].as_bool().unwrap_or(false);
                                let existing = t["existing"] == true;
                                let template_id = t["templateId"].as_str().map(str::to_owned);
                                let title = t["title"].as_str().unwrap_or("Automation").to_string();
                                // Enabling a suggestion can move it ahead of other
                                // suggestions. Keep its motion and focus with the Automation.
                                let id: gpui::ElementId = t["automationId"].as_str().map_or_else(
                                    || ("template", i).into(),
                                    |id| {
                                        (gpui::ElementId::from("automation"), id.to_owned()).into()
                                    },
                                );
                                let row_group = SharedString::from(format!("automation-row-{i}"));
                                let switch = AutomationSwitch {
                                    ui,
                                    checked: enabled,
                                };
                                let hide_button =
                                    (!existing).then_some(template_id).flatten().map(|tid| {
                                        div()
                                            .id(("hide-automation", i))
                                            .size(tokens::SPACE_20)
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .text_color(ui.palette.muted)
                                            .opacity(0.)
                                            .group_hover(row_group.clone(), |s| s.opacity(1.))
                                            .hover(|s| {
                                                s.bg(ui.palette.hover).text_color(ui.palette.text)
                                            })
                                            .tooltip(|_, cx| {
                                                crate::controls::tooltip("Hide automation", cx)
                                            })
                                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.set_automation_visibility(
                                                    tid.clone(),
                                                    false,
                                                    cx,
                                                );
                                            }))
                                            .child(amplefile_desktop::ui::icons::glyph(
                                                "close-12",
                                                tokens::SPACE_10,
                                            ))
                                    });
                                let trailing = row()
                                    .items_center()
                                    .gap(tokens::SPACE_6)
                                    .flex_shrink_0()
                                    .children(hide_button)
                                    .child(switch);
                                let control = Toggle::render(ui, title.clone(), trailing)
                                    .id(id.clone())
                                    .group(row_group)
                                    .min_h(min_row)
                                    .py(padding)
                                    .line_height(ui.metrics.line(tokens::Text::Body).ceil())
                                    .border_b(Pixels::ZERO)
                                    .rounded(tokens::RADIUS_CARD)
                                    .control_feedback()
                                    .when_some(
                                        t["description"].as_str().map(str::to_owned),
                                        |row, description| {
                                            row.tooltip(move |_, cx| {
                                                crate::controls::tooltip(description.clone(), cx)
                                            })
                                        },
                                    );
                                Description::new(id, Role::Switch, title)
                                    .reveal_in(scroll)
                                    .properties(|node| {
                                        node.set_toggled(enabled.into());
                                        if switches_busy {
                                            node.set_disabled();
                                        }
                                    })
                                    .press(
                                        control,
                                        cx.listener(move |this, _, _, cx| {
                                            this.toggle_template(template.clone(), !enabled, cx)
                                        }),
                                    )
                            }));
                        wrapper = wrapper.child(rows.track(card));
                    }
                    if !hide_generate {
                        let description = Description::new(
                            "generate-automation-ideas",
                            Role::Button,
                            "Generate Automation Ideas",
                        )
                        .reveal_in(scroll);
                        let button = row()
                            .id("generate-automation-ideas")
                            .w_full()
                            .min_w_0()
                            .min_h(ui.metrics.chip())
                            .py(tokens::SPACE_6)
                            .px(tokens::SPACE_8)
                            .gap(tokens::SPACE_5)
                            .justify_center()
                            .rounded(tokens::RADIUS_CONTROL)
                            .border(tokens::BORDER)
                            .border_color(ui.palette.card_border)
                            .bg(ui.palette.control)
                            .text_color(ui.palette.text)
                            .child(
                                amplefile_desktop::ui::icons::glyph("sparkle", tokens::SMALL_ICON)
                                    .text_color(ui.palette.link),
                            )
                            .child(
                                ui.metrics
                                    .text(div(), tokens::Text::Body)
                                    .min_w_0()
                                    .text_center()
                                    .whitespace_normal()
                                    .child("Generate Automation Ideas"),
                            );
                        wrapper = if can_generate {
                            wrapper.child(description.press(
                                button.control_feedback(),
                                cx.listener(|this, _, w, cx| this.generate_automation_ideas(w, cx)),
                            ))
                        } else {
                            wrapper.child(
                                description
                                    .properties(|node| node.set_disabled())
                                    .wrap(button.opacity(0.5)),
                            )
                        };
                    }
                    wrapper.into_any_element()
                });
                content = content.child(
                    column()
                        .w_full()
                        .min_w_0()
                        .mt(layout.section_gap)
                        .child(heading)
                        .child(
                            DisclosureBody::new("automation-body", body)
                                .with_rows(rows)
                                .reveal_in(scroll, ui.metrics.automation_heading()),
                        ),
                );
            }
        }
        content
    }

    pub(super) fn inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.resize_composer_hint(window, cx);
        let view = self.inspector_contents(window, cx);
        let generation = (self.chat.tab == PanelTab::Chat).then_some(self.chat.generation);
        let agent = self.agent;
        let width = self.panel_width(window);
        self.chat.swap.apply(
            generation,
            || {
                column()
                    .h_full()
                    .flex_shrink_0()
                    .w(Pixels::from(width))
                    .when(agent, |column| column.w_full())
            },
            view,
            window,
        )
    }

    fn inspector_contents(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let frame = self.inspector.motion.sample(Some(self.chat.tab), window);
        let tab = self.chat.tab;
        let connected = self.nav.folder.is_some() || self.agent;
        let panel_width = Pixels::from(self.panel_width(window));
        let inner_width = panel_width - tokens::BORDER;
        let tab_width =
            (inner_width - tokens::SPACE_16 * 2.).clamp(tokens::SPACE_4, tokens::INFO_TABS_WIDTH);
        let composer_bounds = self.chat.models.panel_bounds.clone();
        let menus_open = self.chat.models.open || self.chat.models.context_open;
        let owner = cx.entity_id();
        let mut view = frame
            .arrival
            .apply(column())
            .overflow_x_hidden()
            .w(panel_width)
            .flex_shrink_0()
            .h_full()
            .bg(rgb(INSPECT))
            .when(connected, |pane| {
                pane.relative().child(
                    gpui::canvas(
                        move |bounds, w, _| {
                            if composer_bounds.replace(bounds) != bounds && menus_open {
                                w.on_next_frame(move |_, cx| cx.notify(owner));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .when(!self.agent, |pane| with_separator(pane, Placement::Left))
            .when(
                !self.agent && self.nav.folder.is_some() && tab != PanelTab::Chat,
                |d| {
                    d.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(tokens::TOOLBAR_HEIGHT)
                            .child(self.inspector_tabs(tab_width, frame.thumb, cx)),
                    )
                },
            )
            .when(
                !self.agent && tab == PanelTab::Chat && self.chat.child.is_none(),
                |d| d.child(self.worker_chat_header(cx)),
            )
            .when(self.agent, |d| d.w_full());
        if let Some(child) = self
            .selected_child()
            .cloned()
            .filter(|_| tab == PanelTab::Chat)
        {
            let parent = self.parent_chat_title(&child);
            let depth = self
                .chat
                .branches
                .find(&child.folder, &child.parent)
                .is_some();
            view = view
                .when(!self.agent, |view| {
                    view.capture_key_down(cx.listener(|v, event: &gpui::KeyDownEvent, w, cx| {
                        if event.keystroke.key == "escape"
                            && !event.keystroke.modifiers.modified()
                            && !v
                                .chat
                                .form
                                .as_ref()
                                .is_some_and(|form| form.composing(w, cx))
                        {
                            v.chat_back(w, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        row()
                            .h(tokens::TAB_BAR_HEIGHT)
                            .px(tokens::SPACE_8)
                            .gap(tokens::SPACE_4)
                            .child(self.child_breadcrumb(parent, cx)),
                    )
                })
                .child(
                    column()
                        .px(tokens::SPACE_12)
                        .gap(tokens::SPACE_3)
                        .when(!self.agent, |column| {
                            column.child(
                                Description::new(
                                    "worker-child-title",
                                    Role::Heading,
                                    child.title.clone(),
                                )
                                .wrap(
                                    div()
                                        .id("worker-child-heading")
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .whitespace_normal()
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(child.title.clone())
                                        .tooltip({
                                            let title = child.title.clone();
                                            move |_, cx| crate::controls::tooltip(title.clone(), cx)
                                        }),
                                ),
                            )
                        })
                        .child(self.child_status(&child)),
                );
            if let Some((task, key)) = &child.native {
                let current = self
                    .chat
                    .turns
                    .iter()
                    .find(|t| t.request.id == *task)
                    .and_then(|t| t.native_children.iter().find(|n| n.id == *key));
                let scroll = window
                    .use_keyed_state(
                        SharedString::from(format!("native-steps-{}", child.chat)),
                        cx,
                        |_, _| gpui::ScrollHandle::new(),
                    )
                    .read(cx)
                    .clone();
                let focus = self.chat.transcript.focus.clone();
                let page = scroll.clone();
                let keyboard = focus.clone();
                let mut steps = column()
                    .id("native-child-steps")
                    .track_focus(&focus)
                    .on_key_down(move |event, w, cx| {
                        if !keyboard.is_focused(w) || event.keystroke.modifiers.modified() {
                            return;
                        }
                        let max = page.max_offset().height;
                        let offset = page.offset();
                        let amount = page.bounds().size.height * 0.8;
                        let y = match event.keystroke.key.as_str() {
                            "pageup" => offset.y + amount,
                            "pagedown" => offset.y - amount,
                            "home" => Pixels::ZERO,
                            "end" => -max,
                            "up" => offset.y + tokens::SPACE_24,
                            "down" => offset.y - tokens::SPACE_24,
                            _ => return,
                        };
                        page.set_offset(gpui::point(offset.x, y.clamp(-max, Pixels::ZERO)));
                        cx.stop_propagation();
                        w.refresh();
                    })
                    .track_scroll(&scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(tokens::SPACE_12)
                    .gap(tokens::SPACE_9);
                let child_chats = self.child_links(None, cx);
                if let Some(current) = current {
                    if !current.prompt.is_empty() {
                        steps = steps
                            .child(caption("Assignment"))
                            .child(crate::semantics::text(
                                "native-assignment",
                                current.prompt.clone(),
                                div().child(current.prompt.clone()),
                            ));
                    }
                    steps = steps.children(self.native_steps(&child.chat, &current.steps, cx));
                    if current.steps.is_empty() && child_chats.is_none() {
                        steps = steps.child(caption("No steps recorded yet."));
                    }
                } else {
                    steps = steps.child(caption(if self.chat.opening {
                        "Loading Chat…"
                    } else {
                        "No steps recorded yet."
                    }));
                }
                steps = steps.children(child_chats);
                let mut footer = None;
                if let Some(question) = self.interaction_form(
                    crate::semantics::FocusScroll::Pane(scroll.clone()),
                    window,
                    cx,
                ) {
                    steps = steps.child(question.body);
                    footer = question.footer;
                }
                let steps = Description::new("child-steps", Role::Group, child.title.clone())
                    .focused_with(focus)
                    .wrap(steps);
                view = view.child(column().relative().flex_1().min_h_0().child(steps).child(
                    crate::controls::scrollbar(
                        "child-steps-scroll",
                        &scroll,
                        self.chat.transcript.focus.clone(),
                    ),
                ));
                if let Some(button) = footer {
                    return view.child(
                        row()
                            .flex_shrink_0()
                            .justify_end()
                            .border_t(tokens::BORDER)
                            .border_color(rgb(LINE))
                            .px(tokens::SPACE_12)
                            .py(tokens::SPACE_9)
                            .child(button),
                    );
                }
            } else {
                view = view.child(self.transcript(window, cx));
            }
            return view.child(
                div()
                    .px(tokens::SPACE_12)
                    .py(tokens::SPACE_8)
                    .child(caption(if depth {
                        "Follow up in the original Chat."
                    } else {
                        "Follow up in the parent Chat."
                    })),
            );
        }
        match tab {
            PanelTab::Info => {
                let scroll = inspector::page_scroll("info-scroll", window, cx);
                // Give wrapped text the same width during intrinsic measurement
                // as during paint, even when the scroll view has no height yet.
                let mut info = column().w(inner_width).flex_shrink_0();
                if self.inspector.folder_panel.setup_offer
                    && self.nav.folder.is_some()
                    && !self.agent
                {
                    info = info.child(self.setup_offer_card(cx));
                }
                let content = self.info(&scroll, window, cx);
                let connect = self.connect_card(cx);
                let page = amplefile_desktop::ui::ItemInfo::scroll("folder-info", connected)
                    .child(info.child(content).children(connect));
                view = view.child(frame.page.apply(inspector::page(
                    "info-bar",
                    page,
                    scroll,
                    self.inspector.focus[0].clone(),
                )));
            }
            PanelTab::Chat => {
                view = view
                    .children(self.chat_notice(cx))
                    .child(frame.page.apply(self.transcript(window, cx)));
            }
            PanelTab::History => {
                let scroll = inspector::page_scroll("history-scroll", window, cx);
                let focus_scroll = crate::semantics::FocusScroll::Pane(scroll.clone());
                let page = amplefile_desktop::ui::ItemInfo::scroll("history", true).child(
                    self.history_contents(&focus_scroll, cx)
                        .w(inner_width)
                        .flex_shrink_0(),
                );
                view = view.child(frame.page.apply(inspector::page(
                    "history-bar",
                    page,
                    scroll,
                    self.inspector.focus[1].clone(),
                )));
            }
        }
        if tab != PanelTab::Chat {
            view = view.children(self.chat_notice(cx));
        }
        if self.chat.unavailable {
            return view;
        }
        if let Some(banner) = self.lifecycle_banner(cx) {
            return view.child(banner);
        }
        if connected {
            let ui = crate::appearance::ui();
            let mut footer = Field::composer();
            if !self.agent && self.chat.tab == PanelTab::Info && !self.chat.has_message {
                let dismissible = self.reference_summary().0 == 0;
                let prompts = self.suggested_requests(cx);
                let show_suggestions = !prompts.is_empty();
                let mut suggestions = Chip::stack();
                for (i, label) in prompts.into_iter().enumerate() {
                    let prompt = label.clone();
                    let dismiss_label = label.clone();
                    let chip_group = SharedString::from(format!("suggestion-chip-{i}"));
                    let tooltip = SharedString::from(label.clone());
                    let chip = Chip::render(ui, ("suggestion", i), label.clone(), false)
                        .tooltip(move |_, cx| crate::controls::tooltip(tooltip.clone(), cx))
                        .group(chip_group.clone())
                        .when(dismissible, |chip| {
                            chip.pr(tokens::SPACE_6).child(
                                div()
                                    .id(("dismiss-suggestion", i))
                                    .size(tokens::SPACE_20)
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .text_color(ui.palette.muted)
                                    .opacity(0.)
                                    .group_hover(chip_group, |s| s.opacity(1.))
                                    .hover(|s| s.bg(ui.palette.hover).text_color(ui.palette.text))
                                    .tooltip(|_, cx| {
                                        crate::controls::tooltip("Dismiss suggestion", cx)
                                    })
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.dismiss_suggested_prompt(dismiss_label.clone(), cx);
                                    }))
                                    .child(amplefile_desktop::ui::icons::glyph(
                                        "close-12",
                                        tokens::SPACE_10,
                                    )),
                            )
                        });
                    suggestions = suggestions.child(crate::motion::suggestion(
                        Description::new(("suggested-request", i), Role::Button, label).press(
                            chip,
                            cx.listener(move |this, _, w, cx| {
                                this.send_suggestion(prompt.clone(), w, cx)
                            }),
                        ),
                        i,
                    ));
                }
                if show_suggestions {
                    footer = footer.child(suggestions);
                }
            }
            footer = self.composer(footer, window, cx);
            view = view.child(footer)
        }
        view
    }
}
impl Render for FileManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.chrome.boot_loading {
            let progress = if crate::appearance::reduce_motion() {
                1.
            } else {
                self.chrome.boot_brand_started.map_or(0., |started| {
                    (started.elapsed().as_secs_f32() / 0.460).min(1.)
                })
            };
            if progress < 1. {
                window.request_animation_frame();
            }
            return crate::file_list::boot_loading(progress).into_any_element();
        }
        if self.agent {
            let content = self
                .render_agent(window, cx)
                .relative()
                .child(self.announcements());
            return crate::accessibility::file_window(content).into_any_element();
        }
        let tour = self.tour_overlay(window, cx);
        if !self.inspector.visible {
            self.inspector.motion.sample(None, window);
        }
        let panel = self.inspector.visible.then(|| {
            self.inspector(window, cx)
                .track_focus(&self.inspector.panel_focus)
        });
        let preview = self.preview_overlay(window, cx);
        let notices = self.notice_cards(window, cx);
        let inline_error = self
            .chrome
            .error
            .as_ref()
            .filter(|_| self.has_inline_folder_error())
            .map(|text| {
                if self.nav.is_trash() {
                    format!("Couldn’t load the Trash. {text}")
                } else {
                    text.clone()
                }
            });
        self.bind_file_actions(self.bind_places(row(), cx), cx)
            .capture_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, w, cx| s.tour_key(e, w, cx)))
            .relative()
            .on_action(cx.listener(|this, _: &crate::preview::PreviewFile, w, cx| {
                this.show_preview(0, w, cx)
            }))
            .size_full()
            .items_start()
            .bg(rgb(MAIN))
            .text_color(rgb(TEXT))
            .font_family(crate::appearance::interface_family())
            .map(|root| crate::appearance::geometry().text(root, tokens::Text::Body))
            .on_action(cx.listener(|s, _: &OpenFolder, w, cx| s.pick(false, w, cx)))
            .on_action(cx.listener(|s, _: &ConnectExistingFolder, w, cx| s.pick(true, w, cx)))
            .on_action(cx.listener(|this, _: &super::search::FindFiles, w, cx| {
                this.focus_search(w, cx);
            }))
            .on_action(cx.listener(|this, _: &super::search::CloseSearch, w, cx| {
                this.end_search(w, cx);
            }))
            .on_action(cx.listener(|v, _: &crate::file_actions::OpenTrash, w, cx| {
                v.go_special(SpecialPlace::Trash, w, cx)
            }))
            .on_action(cx.listener(|_, _: &crate::trash::OpenTrashTab, _, cx| {
                cx.emit(tabs::TabEvent::OpenSpecial(SpecialPlace::Trash))
            }))
            .on_action(cx.listener(|this, _: &Refresh, w, cx| {
                this.read_sidebar_chats(true, cx);
                this.load(w, cx)
            }))
            .on_action(cx.listener(|this, _: &Back, w, cx| this.history_back(w, cx)))
            .on_action(cx.listener(|this, _: &Forward, w, cx| this.history_forward(w, cx)))
            .on_action(cx.listener(|this, _: &Up, w, cx| {
                if this.nav.special.is_some() {
                    if let Some(path) = this
                        .file_action_row()
                        .and_then(|i| this.browser.entries.get(i))
                        .map(|e| e.path.clone())
                        && let Some(parent) = path.parent()
                    {
                        this.nav.reveal_on_load = Some(path.clone());
                        this.go(parent.to_path_buf(), w, cx);
                    }
                    return;
                }
                if let Some(parent) = this.nav.path.parent() {
                    this.go(parent.to_owned(), w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &NextRow, w, cx| this.step(1, false, w, cx)))
            .on_action(cx.listener(|this, _: &PreviousRow, w, cx| this.step(-1, false, w, cx)))
            .on_action(cx.listener(|this, _: &ExtendDown, w, cx| this.step(1, true, w, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, w, cx| this.step(-1, true, w, cx)))
            .on_action(cx.listener(|this, _: &FirstRow, w, cx| this.select(0, false, false, w, cx)))
            .on_action(cx.listener(|this, _: &LastRow, w, cx| {
                let len = if this.nav.is_trash() {
                    this.browser.trash.visible.len()
                } else {
                    this.browser.entries.len()
                };
                this.select(len.saturating_sub(1), false, false, w, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenSelection, w, cx| {
                if let Some(i) = this.file_action_row() {
                    this.open_entry(i, w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                if this.nav.is_trash() {
                    this.browser.trash.select_all();
                    cx.notify();
                    return;
                }
                this.browser.selected = this
                    .browser
                    .entries
                    .iter()
                    .map(|e| e.path.clone())
                    .collect();
                this.refresh_item_info(cx);
                if this.chat.tab == PanelTab::History {
                    this.show_history(cx);
                }
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &ShowHidden, w, cx| {
                this.browser.hidden = !this.browser.hidden;
                cx.emit(tabs::TabEvent::HiddenFiles(this.browser.hidden));
                this.load(w, cx);
                if this.search.has_query {
                    this.search_files(false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TogglePanel, w, cx| this.toggle_right_panel(w, cx)))
            .on_action(cx.listener(|v, _: &GoToFolder, w, cx| v.open_path_sheet(w, cx)))
            .on_action(cx.listener(|v, _: &NewConnectedFolder, w, cx| {
                v.name(file_actions::NameAction::NewConnectedFolder, w, cx)
            }))
            .on_action(cx.listener(|v, _: &NewWorkerChat, w, cx| v.new_worker_message(w, cx)))
            .on_action(cx.listener(|v, _: &StopWorker, w, cx| v.stop(w, cx)))
            .on_action(cx.listener(|v, _: &GetInfo, w, cx| {
                v.inspector.panel_before_special = None;
                v.inspector.visible = true;
                v.show_folder_panel(false, w, cx);
                cx.notify()
            }))
            .when(
                self.nav.folder.is_none() && self.can_connect_here(cx),
                |view| {
                    view.on_action(
                        cx.listener(|this, _: &ConnectFolder, w, cx| this.connect(w, cx)),
                    )
                },
            )
            .on_action(cx.listener(|this, _: &FocusChat, w, cx| {
                if this.nav.folder.is_some() {
                    this.inspector.visible = true;
                    this.chat.input.update(cx, |input, cx| input.focus(w, cx));
                    cx.notify();
                }
            }))
            .child(self.sidebar(window, cx))
            .child(self.files(window, cx))
            .children(panel)
            .child(self.divider(panes::Pane::Sidebar, window, cx))
            .when(self.inspector.visible, |d| {
                d.child(self.divider(panes::Pane::Inspector, window, cx))
            })
            .children(if !self.nav.is_trash() && !self.search.has_query {
                self.browser.background_menu.render()
            } else {
                None
            })
            .children(
                self.nav
                    .special
                    .is_none()
                    .then(|| self.browser.item_menu.render())
                    .flatten(),
            )
            .children(self.drag_surface(cx))
            .children(self.history_toast(cx))
            .children(preview)
            .children(tour)
            .children(notices)
            .children(inline_error.map(|text| announcement("window-error", Role::Alert, &text)))
            .into_any_element()
    }
}
