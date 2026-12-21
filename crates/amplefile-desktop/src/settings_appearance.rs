use super::*;
use crate::appearance::theme::Color;
use crate::appearance::{self as app, Appearance, Palette, Preset};
use crate::menus::PopupMenuItem;
use amplefile_desktop::ui::{AppearancePreview, PresetSwatch};
use gpui::PathPromptOptions;
use std::{collections::VecDeque, io};
pub(super) struct Controls {
    pub name: Entity<InputState>,
    pub accent: Entity<InputState>,
    undo: VecDeque<Appearance>,
    revision: u64,
    pub(super) preset_revision: u64,
    pub presets: Vec<Preset>,
    presets_error: Option<String>,
    pub notice: Option<String>,
}
impl Controls {
    pub fn new(state: &Path, w: &mut Window, cx: &mut Context<Settings>) -> Self {
        let name = cx.new(|cx| InputState::new(w, cx).placeholder("Name this look"));
        let accent = cx.new(|cx| InputState::new(w, cx).placeholder("#RRGGBB"));
        let presets = app::store::saved_presets(state);
        let presets_error = presets.as_ref().err().map(ToString::to_string);
        Self {
            name,
            accent,
            undo: VecDeque::new(),
            revision: app::revision(),
            preset_revision: app::preset_revision(),
            presets: presets.unwrap_or_default(),
            presets_error,
            notice: None,
        }
    }
}
fn appearance_selector(
    id: impl Into<gpui::ElementId>,
    caption: impl Into<gpui::SharedString>,
) -> Button {
    let ui = crate::appearance::ui();
    Select::style(ui, Button::new(id))
        .w(SETTINGS_SELECT_WIDTH)
        .child(Select::label(ui, caption).w(Select::content_width(SETTINGS_SELECT_WIDTH)))
}

impl Settings {
    pub(super) fn save_appearance(&mut self, p: Appearance, cx: &mut Context<Self>) {
        let old = app::settings();
        if old == p {
            return;
        }
        if self.style.revision != app::revision() {
            self.style.undo.clear();
        }
        if self.style.undo.len() == 20 {
            self.style.undo.pop_front();
        }
        self.style.undo.push_back(old);
        let result = app::save(&self.state, p, cx);
        self.style.revision = app::revision();
        self.appearance_result(result, "Appearance saved", cx)
    }
    pub(super) fn choose_appearance(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        match app::settings().patch(key, value) {
            Ok(p) => self.save_appearance(p, cx),
            Err(e) => self.appearance_result(Err(e), "", cx),
        }
    }
    pub(super) fn undo_appearance(&mut self, cx: &mut Context<Self>) {
        if self.style.revision != app::revision() {
            self.style.undo.clear();
        }
        if let Some(p) = self.style.undo.pop_back() {
            let result = app::save(&self.state, p, cx);
            self.style.revision = app::revision();
            self.appearance_result(result, "Previous appearance restored", cx);
        }
    }
    pub(super) fn can_undo_appearance(&self) -> bool {
        self.style.revision == app::revision() && !self.style.undo.is_empty()
    }
    pub(super) fn apply_builtin(&mut self, p: Palette, cx: &mut Context<Self>) {
        self.save_appearance(app::settings().preset(p), cx)
    }
    pub(super) fn appearance_result(
        &mut self,
        outcome: io::Result<()>,
        notice: &str,
        cx: &mut Context<Self>,
    ) {
        self.error = outcome.as_ref().err().map(ToString::to_string);
        self.style.notice = outcome.is_ok().then(|| notice.to_owned());
        cx.notify()
    }
    pub(super) fn save_named_preset(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.style.name.read(cx).value().to_string();
        let result = Preset::new(&name, app::settings())
            .and_then(|p| app::store::save_preset(&self.state, p));
        if result.is_ok() {
            self.style.name.update(cx, |s, cx| s.set_value("", w, cx));
            app::presets_changed(&self.state, cx);
            self.reload_presets();
        }
        self.appearance_result(result, "Preset saved", cx);
    }
    pub(super) fn reload_presets(&mut self) {
        self.style.preset_revision = app::preset_revision();
        match app::store::saved_presets(&self.state) {
            Ok(v) => {
                self.style.presets = v;
                self.style.presets_error = None;
            }
            Err(e) => self.style.presets_error = Some(e.to_string()),
        }
    }
    pub(super) fn import_preset(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let choose = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Appearance Preset".into()),
        });
        cx.spawn_in(w, async move |this, w| {
            if let Ok(Ok(Some(files))) = choose.await
                && let Some(file) = files.into_iter().next()
            {
                let _ = this.update(w, |s, cx| {
                    let result = app::store::import(&s.state, &file);
                    if result.is_ok() {
                        app::presets_changed(&s.state, cx);
                        s.reload_presets();
                    }
                    s.appearance_result(result.map(|_| ()), "Preset imported", cx);
                });
            }
        })
        .detach()
    }
    pub(super) fn export_preset(&mut self, p: Preset, w: &mut Window, cx: &mut Context<Self>) {
        let base = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.state.clone());
        let name = p
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>();
        let file =
            cx.prompt_for_new_path(&base, Some(&format!("{name}.amplefile-appearance.json")));
        cx.spawn_in(w, async move |this, w| {
            if let Ok(Ok(Some(file))) = file.await {
                let _ = this.update(w, |s, cx| {
                    s.appearance_result(app::store::export(&p, &file), "Preset exported", cx)
                });
            }
        })
        .detach()
    }
    pub(super) fn remove_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let result = app::store::remove_preset(&self.state, name);
        if result.is_ok() {
            app::presets_changed(&self.state, cx);
            self.reload_presets();
        }
        self.appearance_result(result, "Preset removed", cx)
    }
    pub(super) fn appearance(&self, content_width: gpui::Pixels, cx: &Context<Self>) -> Div {
        let p = app::settings();
        let ui = app::ui();

        let preview_heading = row()
            .child(div().flex_1().child(settings_heading("Preview")))
            .child(
                Button::new("appearance-undo")
                    .small()
                    .h(ui.metrics.settings_field())
                    .label("Undo")
                    .accessible_as(Role::Button, "Undo Appearance")
                    .disabled(!self.can_undo_appearance())
                    .on_click(cx.listener(|s, _, _, cx| s.undo_appearance(cx))),
            )
            .child(
                Button::new("appearance-reset")
                    .small()
                    .h(ui.metrics.settings_field())
                    .label("Reset")
                    .accessible_as(Role::Button, "Reset Appearance")
                    .disabled(p == Appearance::default())
                    .on_click(
                        cx.listener(|s, _, _, cx| s.save_appearance(Appearance::default(), cx)),
                    ),
            );
        let mut presets = row().gap(SPACE_12).w_full();
        for (i, (v, label)) in app::PRESETS.into_iter().enumerate() {
            let (canvas, surface, ink) = v.swatch(app::is_light());
            let selected = p.preset(v) == p;
            let accent = match p.preset(v).accent {
                app::Accent::Hex(color) => color,
                app::Accent::System => theme::PREVIEW_SYSTEM_ACCENT,
            };
            let id = ("appearance-preset", i);
            let button = PresetSwatch::control(ui, id, gpui::rgb(canvas), selected).child(
                PresetSwatch::artwork(gpui::rgb(surface), gpui::rgb(accent), gpui::rgb(ink)),
            );
            let button = Description::new(id, Role::RadioButton, label)
                .properties(move |node| node.set_toggled(selected.into()))
                .press(
                    button,
                    cx.listener(move |s, _, _, cx| s.apply_builtin(v, cx)),
                )
                .inset_focus();
            presets = presets.child(PresetSwatch::layout(ui, label, selected, button));
        }
        let mut body = col().gap(SPACE_18).child(
            settings_card()
                .px(SPACE_14)
                .pt(SPACE_12)
                .pb(SPACE_14)
                .child(preview_heading.mb(SPACE_10))
                .child(preview(content_width))
                .child(settings_heading("Presets").mt(SPACE_16).mb(SPACE_8))
                .child(presets),
        );
        if let Some(error) = app::issue() {
            body = body.child(
                Description::new("appearance-read-error", Role::Alert, error.clone())
                    .properties(|node| node.set_live(accesskit::Live::Assertive))
                    .wrap(note(error)),
            );
        }
        let mut last = "";
        let mut section = settings_card();
        for (index, choice) in app::CHOICES.iter().enumerate() {
            let first = last != choice.section;
            if first {
                if !last.is_empty() {
                    body = body.child(SettingsRow::section(ui, last, section));
                }
                section = settings_card();
                last = choice.section;
            }
            let current = p.choice(choice.key);
            let label = choice
                .options
                .iter()
                .find(|(value, _)| *value == current)
                .map(|(_, name)| *name)
                .unwrap_or("Default");
            let view = cx.weak_entity();
            let control = appearance_selector(
                ("appearance-choice", index),
                choice_text(choice.key, &current, label),
            )
            .dropdown_menu(choice.label, move |mut menu, _, _| {
                for &(value, label) in choice.options {
                    if cfg!(target_os = "macos") && choice.key == "font" && value == "stable" {
                        continue;
                    }
                    let owned = view.clone();
                    menu = menu.entry(
                        PopupMenuItem::new(choice_text(choice.key, value, label))
                            .radio(value == current)
                            .on_click(move |_, _, cx| {
                                let _ = owned
                                    .update(cx, |s, cx| s.choose_appearance(choice.key, value, cx));
                            }),
                    );
                }
                menu
            });
            section = section.child(SettingsRow::render(ui, choice.label, None, control, !first));
            if choice.key == "palette" {
                let view = cx.weak_entity();
                let custom = matches!(p.accent, app::Accent::Hex(_));
                let source = appearance_selector(
                    "accent-source",
                    if custom {
                        "Custom Color"
                    } else {
                        "Device Accent"
                    },
                )
                .dropdown_menu("Accent Source", move |menu, _, _| {
                    let system = view.clone();
                    let custom_view = view.clone();
                    let value = match p.preset(p.palette).accent {
                        app::Accent::Hex(v) => v,
                        app::Accent::System => theme::PREVIEW_SYSTEM_ACCENT,
                    };
                    menu.entry(PopupMenuItem::new("Device Accent").radio(!custom).on_click(
                        move |_, _, cx| {
                            let _ = system
                                .update(cx, |s, cx| s.choose_appearance("accent", "system", cx));
                        },
                    ))
                    .entry(
                        PopupMenuItem::new("Custom Color").radio(custom).on_click(
                            move |_, w, cx| {
                                let _ = custom_view.update(cx, |s, cx| {
                                    let hex = format!("#{value:06x}");
                                    s.style
                                        .accent
                                        .update(cx, |i, cx| i.set_value(hex.clone(), w, cx));
                                    s.choose_appearance("accent", &hex, cx);
                                });
                            },
                        ),
                    )
                });
                section = section.child(SettingsRow::render(ui, "Accent", None, source, true));
                if let app::Accent::Hex(value) = p.accent {
                    section =
                        section.child(
                            row()
                                .px(SPACE_12)
                                .py(SPACE_4)
                                .justify_end()
                                .flex_wrap()
                                .child(div().size(ICON_GUTTER).rounded_sm().bg(gpui::rgb(value)))
                                .child(div().relative().w(COLOR_VALUE_WIDTH).child(
                                    semantics::input(
                                        "accent-input",
                                        "Accent Hex Color",
                                        &self.style.accent,
                                        cx,
                                        Field::input(
                                            ui,
                                            FieldKind::Settings,
                                            Input::new(&self.style.accent),
                                        ),
                                    ),
                                ))
                                .child(
                                    Button::new("apply-accent")
                                        .design(ButtonSize::Compact)
                                        .small()
                                        .label("Apply Color")
                                        .accessible()
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            let color = s.style.accent.read(cx).value().to_string();
                                            s.choose_appearance("accent", &color, cx)
                                        })),
                                ),
                        );
                }
            }
        }
        body = body
            .child(SettingsRow::section(ui, last, section))
            .child(settings_heading("Saved Presets"))
            .when_some(self.style.presets_error.as_ref(), |body, error| {
                body.child(
                    Description::new("appearance-presets-error", Role::Alert, error.clone())
                        .properties(|node| node.set_live(accesskit::Live::Assertive))
                        .wrap(note(error.clone())),
                )
            })
            .child(
                row()
                    .flex_wrap()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w(PRESET_FIELD_MIN_WIDTH)
                            .child(semantics::input(
                                "preset-name",
                                "Preset Name",
                                &self.style.name,
                                cx,
                                Field::input(ui, FieldKind::Settings, Input::new(&self.style.name)),
                            )),
                    )
                    .child(
                        Button::new("save-preset")
                            .design(ButtonSize::Compact)
                            .compact()
                            .label("Save Preset")
                            .accessible()
                            .on_click(cx.listener(|s, _, w, cx| s.save_named_preset(w, cx))),
                    )
                    .child(
                        Button::new("import-preset")
                            .design(ButtonSize::Compact)
                            .compact()
                            .label("Import")
                            .accessible()
                            .on_click(cx.listener(|s, _, w, cx| s.import_preset(w, cx))),
                    ),
            );
        for (i, preset) in self.style.presets.iter().enumerate() {
            let p = preset.clone();
            let f = p.clone();
            let name = p.name.clone();
            body = body.child(
                row()
                    .flex_wrap()
                    .child(p.name.clone())
                    .child(
                        Button::new(("apply-preset", i))
                            .design(ButtonSize::Compact)
                            .compact()
                            .label("Apply")
                            .accessible_as(Role::Button, format!("Apply {name}"))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.save_appearance(app::settings().apply_preset(p.preferences), cx)
                            })),
                    )
                    .child(
                        Button::new(("export-preset", i))
                            .design(ButtonSize::Compact)
                            .compact()
                            .label("Export")
                            .accessible_as(Role::Button, format!("Export {name}"))
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.export_preset(f.clone(), w, cx)),
                            ),
                    )
                    .child(
                        Button::new(("remove-preset", i))
                            .design(ButtonSize::Compact)
                            .compact()
                            .label("Remove")
                            .accessible_as(Role::Button, format!("Remove {name}"))
                            .on_click(cx.listener(move |s, _, _, cx| s.remove_preset(&name, cx))),
                    ),
            );
        }
        if let Some(folder) = self.folder.clone() {
            body = body.child(
                Button::new("customize-this-folder")
                    .design(ButtonSize::Settings)
                    .label("Customize This Connected Folder")
                    .accessible()
                    .on_click(cx.listener(move |s, _, _, cx| {
                        crate::customize::open(folder.clone(), s.state.clone(), cx)
                    })),
            );
        }
        body.when_some(self.style.notice.clone(), |d, n| d.child(note(n)))
    }
}
fn choice_text(key: &str, value: &str, label: &str) -> String {
    if key == "textSize"
        && let Some(size) = match value {
            "compact" => Some(14),
            "standard" => Some(15),
            "comfortable" => Some(16),
            "large" => Some(18),
            _ => None,
        }
    {
        return format!("{label} · {size} px");
    }
    label.to_owned()
}
fn preview(content_width: gpui::Pixels) -> Div {
    let ui = app::ui();
    let modified = AppearancePreview::shows_modified(content_width);
    let caption = |text: &'static str| div().text_color(ui.palette.muted).child(text);
    let date_cell = |text: &'static str| {
        div()
            .w(AppearancePreview::DATE_COLUMN)
            .flex_shrink_0()
            .child(text)
    };
    let file_line = |name: &'static str, date: &'static str, icon: &'static str, selected: bool| {
        row()
            .gap(SPACE_4)
            .px(SPACE_4)
            .h(AppearancePreview::file_height(ui))
            .rounded_sm()
            .when(selected, |r| {
                r.bg(crate::appearance::rgb(Color::ActiveSelection))
                    .text_color(gpui::rgb(app::selection_text()))
            })
            .child(
                gpui::svg()
                    .path(icon)
                    .size(AppearancePreview::file_glyph(ui))
                    .text_color(if selected {
                        gpui::rgb(app::selection_text())
                    } else {
                        rgb(if icon == "folder" {
                            Color::AccentText
                        } else {
                            Color::Text
                        })
                    }),
            )
            .child(div().min_w_0().flex_1().truncate().child(name))
            .when(modified, |line| line.child(date_cell(date)))
    };
    let sidebar = col()
        .gap(SPACE_4)
        .w(AppearancePreview::SIDEBAR)
        .p(SPACE_8)
        .flex_shrink_0()
        .rounded_md()
        .bg(crate::appearance::rgb(Color::Sidebar))
        .child(caption("Connected Folders"))
        .child(
            row()
                .gap(SPACE_4)
                .child(
                    gpui::svg()
                        .path("folder")
                        .size(ui.metrics.font(Text::Body))
                        .text_color(rgb(Color::PreviewWorkshop)),
                )
                .child("Workshop"),
        )
        .child(
            row()
                .gap(SPACE_4)
                .child(
                    gpui::svg()
                        .path("folder")
                        .size(ui.metrics.font(Text::Body))
                        .text_color(rgb(Color::PreviewGarden)),
                )
                .child("Garden"),
        );
    let table = col()
        .min_w_0()
        .flex_1()
        .gap(SPACE_4)
        .p(SPACE_4)
        .child(
            row()
                .gap(SPACE_4)
                .px(SPACE_4)
                .child(caption("Name").flex_1())
                .when(modified, |line| {
                    line.child(date_cell("Date Modified").text_color(ui.palette.muted))
                }),
        )
        .child(file_line(
            "Notes.md",
            "Today at 9:41 AM",
            "documents",
            false,
        ))
        .child(file_line("Next steps.pdf", "Yesterday", "documents", true))
        .child(file_line("Quotes", "Monday", "folder", false));
    let chat =
        col()
            .min_w_0()
            .flex_1()
            .max_w(AppearancePreview::REPLY_COLUMN)
            .gap(SPACE_4)
            .p(SPACE_8)
            .bg(crate::appearance::rgb(Color::Panel))
            .font_family(app::reading_family())
            .map(|label| AppearancePreview::reading_text(label, app::reading_size()))
            .child(
                div()
                    .w_full()
                    .p(SPACE_4)
                    .rounded_md()
                    .bg(app::chat_bubble())
                    .child("Plan a workshop for 12 people."),
            )
            .child(
                div().min_w_0().w_full().flex_grow().child(
                    "Your plan is ready. The workshop starts at 10 AM, with a break at noon.",
                ),
            )
            .child(
                div()
                    .rounded_full()
                    .border(BORDER)
                    .border_color(crate::appearance::rgb(Color::Border))
                    .px(SPACE_8)
                    .child(caption("Reply")),
            );
    AppearancePreview::layout(ui, rgb(Color::Window))
        .font_family(app::interface_family())
        .child(sidebar)
        .child(table)
        .child(chat)
}
