use super::*;
use crate::appearance::theme::Color;
use crate::appearance::{self as app, Appearance, Palette, Preset};
use crate::menus::PopupMenuItem;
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
        let presets = app::store::presets(state);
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
    Button::new(id)
        .small()
        .w(px(206.))
        .h(px(28.))
        .rounded(theme::CONTROL_RADIUS)
        .border_1()
        .border_color(crate::appearance::rgb(Color::Border))
        .max_w_full()
        .child(
            row()
                .w_full()
                .justify_between()
                .gap(px(5.))
                .child(div().min_w_0().truncate().child(caption.into()))
                .child(
                    gpui_component::Icon::new(gpui_component::IconName::ChevronsUpDown)
                        .size(px(12.))
                        .text_color(crate::appearance::rgb(Color::TextMuted)),
                ),
        )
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
        match app::store::presets(&self.state) {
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
    pub(super) fn appearance(&self, cx: &Context<Self>) -> Div {
        let p = app::settings();

        let preview_heading = row()
            .child(div().flex_1().child(settings_heading("Preview")))
            .child(
                Button::new("appearance-undo")
                    .small()
                    .h(px(34.))
                    .label("Undo")
                    .accessible_as(Role::Button, "Undo Appearance")
                    .disabled(!self.can_undo_appearance())
                    .on_click(cx.listener(|s, _, _, cx| s.undo_appearance(cx))),
            )
            .child(
                Button::new("appearance-reset")
                    .small()
                    .h(px(34.))
                    .label("Reset")
                    .accessible_as(Role::Button, "Reset Appearance")
                    .disabled(p == Appearance::default())
                    .on_click(
                        cx.listener(|s, _, _, cx| s.save_appearance(Appearance::default(), cx)),
                    ),
            );
        let mut presets = row().gap_2().w_full();
        for (i, (v, label)) in app::PRESETS.into_iter().enumerate() {
            let (canvas, surface, ink) = v.swatch(app::is_light());
            let selected = p.preset(v) == p;
            let accent = match p.preset(v).accent {
                app::Accent::Hex(color) => color,
                app::Accent::System => theme::PREVIEW_SYSTEM_ACCENT,
            };
            let sample = div()
                .w_full()
                .h(px(53.))
                .p_2()
                .flex()
                .flex_col()
                .gap(px(5.))
                .bg(gpui::rgb(surface))
                .rounded(px(4.))
                .child(
                    div()
                        .w(px(30.))
                        .h(px(4.))
                        .bg(gpui::rgb(accent))
                        .rounded_md(),
                )
                .child(
                    div()
                        .w(px(44.))
                        .max_w_full()
                        .h(px(4.))
                        .bg(gpui::rgb(ink))
                        .rounded_md(),
                )
                .child(
                    div()
                        .w(px(36.))
                        .max_w_full()
                        .h(px(4.))
                        .bg(gpui::rgb(ink))
                        .rounded_md(),
                );
            let button = Button::new(("appearance-preset", i))
                .w_full()
                .h(px(75.))
                .p_2()
                .bg(gpui::rgb(canvas))
                .child(sample)
                .accessible_as(Role::RadioButton, label)
                .accessible_properties(move |node| node.set_toggled(selected.into()))
                .when(selected, |b| {
                    b.border_2()
                        .border_color(crate::appearance::rgb(Color::AccentText))
                })
                .on_click(cx.listener(move |s, _, _, cx| s.apply_builtin(v, cx)));
            presets = presets.child(
                col()
                    .min_w_0()
                    .flex_1()
                    .items_center()
                    .gap_1()
                    .child(button)
                    .child(note(label).text_size(px(11.))),
            );
        }
        let mut body = col().gap_3().child(
            settings_card()
                .px(px(14.))
                .py(px(15.))
                .gap(px(10.))
                .child(preview_heading)
                .child(preview())
                .child(settings_heading("Presets"))
                .child(presets),
        );
        if let Some(error) = app::issue() {
            let text = format!("{} {error}", Page::Appearance.read_failure());
            body = body.child(
                Description::new("appearance-read-error", Role::Alert, text.clone())
                    .properties(|node| node.set_live(accesskit::Live::Assertive))
                    .wrap(col().gap_1().child(note(text)).child(row().child(
                        settings_action("retry-appearance", "Try Again").on_click(cx.listener(
                            |s, _, _, cx| {
                                app::refresh_saved(&s.state, cx);
                                cx.notify();
                            },
                        )),
                    ))),
            );
        }
        let mut last = "";
        let mut section = settings_card();
        for (index, choice) in app::CHOICES.iter().enumerate() {
            let first = last != choice.section;
            if first {
                if !last.is_empty() {
                    body = body.child(section);
                }
                body = body.child(settings_heading(choice.section));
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
            section = section.child(
                row()
                    .px(px(14.))
                    .py(px(6.))
                    .when(!first, |row| {
                        row.border_t_1()
                            .border_color(crate::appearance::rgb(Color::Border))
                    })
                    .justify_between()
                    .child(choice.label)
                    .child(control),
            );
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
                section = section.child(
                    row()
                        .px(px(14.))
                        .py(px(6.))
                        .border_t_1()
                        .border_color(crate::appearance::rgb(Color::Border))
                        .justify_between()
                        .child("Accent")
                        .child(source),
                );
                if let app::Accent::Hex(value) = p.accent {
                    section = section.child(
                        row()
                            .px_3()
                            .py_1()
                            .justify_end()
                            .flex_wrap()
                            .child(div().size(px(18.)).rounded_sm().bg(gpui::rgb(value)))
                            .child(div().relative().w(px(102.)).child(semantics::input(
                                "accent-input",
                                "Accent Hex Color",
                                &self.style.accent,
                                cx,
                                Input::new(&self.style.accent),
                            )))
                            .child(
                                Button::new("apply-accent")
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
            .child(section)
            .child(settings_heading("Saved Presets"))
            .when_some(self.style.presets_error.as_ref(), |body, error| {
                let text = format!("Couldn’t read saved appearance presets. {error}");
                body.child(
                    Description::new("appearance-presets-error", Role::Alert, text.clone())
                        .properties(|node| node.set_live(accesskit::Live::Assertive))
                        .wrap(col().gap_1().child(note(text)).child(row().child(
                            settings_action("retry-appearance-presets", "Try Again").on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.reload_presets();
                                    cx.notify();
                                }),
                            ),
                        ))),
                )
            })
            .child(
                row()
                    .flex_wrap()
                    .child(div().relative().w(px(160.)).child(semantics::input(
                        "preset-name",
                        "Preset Name",
                        &self.style.name,
                        cx,
                        Input::new(&self.style.name),
                    )))
                    .child(
                        Button::new("save-preset")
                            .compact()
                            .label("Save Preset")
                            .accessible()
                            .on_click(cx.listener(|s, _, w, cx| s.save_named_preset(w, cx))),
                    )
                    .child(
                        Button::new("import-preset")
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
                            .compact()
                            .label("Apply")
                            .accessible_as(Role::Button, format!("Apply {name}"))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.save_appearance(app::settings().apply_preset(p.preferences), cx)
                            })),
                    )
                    .child(
                        Button::new(("export-preset", i))
                            .compact()
                            .label("Export")
                            .accessible_as(Role::Button, format!("Export {name}"))
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.export_preset(f.clone(), w, cx)),
                            ),
                    )
                    .child(
                        Button::new(("remove-preset", i))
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
fn preview() -> Div {
    let size = (app::text_size() - 3.).clamp(10., 15.);
    let file_line = |name: &'static str, date: &'static str, icon: &'static str, selected: bool| {
        row()
            .gap_1()
            .px_1()
            .h(px(size + 10.))
            .rounded_sm()
            .when(selected, |r| {
                r.bg(crate::appearance::rgb(Color::ActiveSelection))
                    .text_color(gpui::rgb(app::selection_text()))
            })
            .child(gpui::svg().path(icon).size(px(size + 2.)).text_color(rgb(
                if icon == "folder" {
                    Color::AccentText
                } else {
                    Color::Text
                },
            )))
            .child(div().min_w_0().flex_1().truncate().child(name))
            .child(div().w(px(85.)).truncate().child(date))
    };
    let sidebar = col()
        .gap_1()
        .w(px(108.))
        .p_2()
        .flex_shrink_0()
        .rounded_md()
        .bg(crate::appearance::rgb(Color::Sidebar))
        .child(note("Connected Folders"))
        .child(
            row()
                .gap_1()
                .child(
                    gpui::svg()
                        .path("folder")
                        .size(px(13.))
                        .text_color(rgb(Color::PreviewWorkshop)),
                )
                .child("Workshop"),
        )
        .child(
            row()
                .gap_1()
                .child(
                    gpui::svg()
                        .path("folder")
                        .size(px(13.))
                        .text_color(rgb(Color::PreviewGarden)),
                )
                .child("Garden"),
        );
    let table = col()
        .min_w_0()
        .flex_1()
        .gap_1()
        .p_1()
        .child(
            row()
                .child(div().flex_1().child(note("Name")))
                .child(div().w(px(85.)).child(note("Date Modified"))),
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
            .max_w(px(150.))
            .gap_1()
            .p_2()
            .bg(crate::appearance::rgb(Color::Panel))
            .font_family(app::reading_family())
            .text_size(px((app::reading_size() - 3.).clamp(10., 16.)))
            .child(
                div()
                    .w_full()
                    .p_1()
                    .rounded_md()
                    .bg(app::chat_bubble())
                    .child("Plan a workshop for 12 people."),
            )
            .child(
                div().min_w_0().w_full().flex_1().overflow_hidden().child(
                    "Your plan is ready. The workshop starts at 10 AM, with a break at noon.",
                ),
            )
            .child(
                div()
                    .rounded_full()
                    .border_1()
                    .border_color(crate::appearance::rgb(Color::Border))
                    .px_2()
                    .child(note("Reply")),
            );
    div()
        .flex()
        .w_full()
        .h(px(166.))
        .min_w_0()
        .gap_1()
        .p_1()
        .rounded_md()
        .overflow_hidden()
        .border_1()
        .border_color(crate::appearance::rgb(Color::Border))
        .bg(crate::appearance::rgb(Color::Window))
        .font_family(app::interface_family())
        .text_size(px(size))
        .text_color(crate::appearance::rgb(Color::Text))
        .child(sidebar)
        .child(table)
        .child(chat)
}
