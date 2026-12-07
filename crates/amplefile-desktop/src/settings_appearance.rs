use super::*;
use crate::appearance::{self as app, Appearance, Palette, Preset};
use std::{collections::VecDeque, io};
pub(super) struct Controls {
    pub name: Entity<InputState>,
    pub accent: Entity<InputState>,
    undo: VecDeque<Appearance>,
    revision: u64,
    pub(super) preset_revision: u64,
    pub presets: Vec<Preset>,
    pub notice: Option<String>,
}
impl Controls {
    pub fn new(state: &Path, w: &mut Window, cx: &mut Context<Settings>) -> Self {
        let name = cx.new(|cx| InputState::new(w, cx).placeholder("Name this look"));
        let accent = cx.new(|cx| InputState::new(w, cx).placeholder("#RRGGBB"));
        let presets = app::store::presets(state);
        let notice = presets
            .as_ref()
            .err()
            .map(|e| e.to_string())
            .or_else(app::issue);
        Self {
            name,
            accent,
            undo: VecDeque::new(),
            revision: app::revision(),
            preset_revision: app::preset_revision(),
            presets: presets.unwrap_or_default(),
            notice,
        }
    }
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
            Ok(v) => self.style.presets = v,
            Err(e) => self.error = Some(e.to_string()),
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

        let mut body = col()
            .gap_3()
            .child(
                row()
                    .flex_wrap()
                    .child("Preview")
                    .child(
                        Button::new("appearance-undo")
                            .compact()
                            .label("Undo")
                            .disabled(!self.can_undo_appearance())
                            .on_click(cx.listener(|s, _, _, cx| s.undo_appearance(cx))),
                    )
                    .child(
                        Button::new("appearance-reset")
                            .compact()
                            .label("Reset")
                            .disabled(p == Appearance::default())
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.save_appearance(Appearance::default(), cx)
                            })),
                    ),
            )
            .child(preview())
            .child("Presets");
        let mut presets = row().flex_wrap();
        for (i, (v, label)) in app::PRESETS.into_iter().enumerate() {
            presets = presets.child(
                Button::new(("appearance-preset", i))
                    .compact()
                    .label(label)
                    .when(p.preset(v) == p, |b| {
                        b.bg(rgb(0x3d546b))
                            .text_color(gpui::rgb(app::selection_text()))
                    })
                    .on_click(cx.listener(move |s, _, _, cx| s.apply_builtin(v, cx))),
            );
        }
        body = body.child(presets);
        let mut last = "";
        for (index, choice) in app::CHOICES.iter().enumerate() {
            if last != choice.section {
                body = body.child(
                    div()
                        .mt_2()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(choice.section),
                );
                last = choice.section;
            }
            let mut controls = row().flex_wrap().gap_1();
            let current = p.choice(choice.key);
            for (i, &(value, label)) in choice.options.iter().enumerate() {
                if cfg!(target_os = "macos") && choice.key == "font" && value == "stable" {
                    continue;
                }
                let active = current == value;
                controls = controls.child(
                    Button::new(("appearance-choice", index * 32 + i))
                        .compact()
                        .label(label)
                        .when(active, |b| {
                            b.bg(rgb(0x3d546b))
                                .text_color(gpui::rgb(app::selection_text()))
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.choose_appearance(choice.key, value, cx)
                        })),
                );
            }
            body = body.child(col().gap_1().child(note(choice.label)).child(controls));
            if choice.key == "palette" {
                let accent = match p.accent {
                    app::Accent::System => "Device Setting".to_owned(),
                    app::Accent::Hex(v) => format!("#{v:06x}"),
                };
                body = body.child(
                    col()
                        .gap_1()
                        .child(note(format!("Accent · {accent}")))
                        .child(
                            row()
                                .flex_wrap()
                                .child(
                                    Button::new("system-accent")
                                        .compact()
                                        .label("Device Setting")
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.choose_appearance("accent", "system", cx)
                                        })),
                                )
                                .child(div().w(px(125.)).child(Input::new(&self.style.accent)))
                                .child(
                                    Button::new("use-accent")
                                        .compact()
                                        .label("Apply Color")
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            let color = s.style.accent.read(cx).value().to_string();
                                            s.choose_appearance("accent", &color, cx)
                                        })),
                                ),
                        ),
                );
            }
        }
        body = body.child("Saved Presets").child(
            row()
                .flex_wrap()
                .child(div().w(px(160.)).child(Input::new(&self.style.name)))
                .child(
                    Button::new("save-preset")
                        .compact()
                        .label("Save Preset")
                        .on_click(cx.listener(|s, _, w, cx| s.save_named_preset(w, cx))),
                )
                .child(
                    Button::new("import-preset")
                        .compact()
                        .label("Import…")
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
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.save_appearance(app::settings().apply_preset(p.preferences), cx)
                            })),
                    )
                    .child(
                        Button::new(("export-preset", i))
                            .compact()
                            .label("Export…")
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.export_preset(f.clone(), w, cx)),
                            ),
                    )
                    .child(
                        Button::new(("remove-preset", i))
                            .compact()
                            .label("Remove")
                            .on_click(cx.listener(move |s, _, _, cx| s.remove_preset(&name, cx))),
                    ),
            );
        }
        if let Some(folder) = self.folder.clone() {
            body = body.child(
                Button::new("customize-this-folder")
                    .label("Customize This Connected Folder")
                    .on_click(cx.listener(move |s, _, _, cx| {
                        crate::customize::open(folder.clone(), s.state.clone(), cx)
                    })),
            );
        }
        body.when_some(self.style.notice.clone(), |d, n| d.child(note(n)))
    }
}
fn preview() -> Div {
    let fg = rgb(0xf1f1f3);
    let tile = |label: &str| {
        div()
            .h(px(app::row_height()))
            .flex()
            .items_center()
            .child(label.to_owned())
    };
    row()
        .w_full()
        .gap_0()
        .border_1()
        .border_color(rgb(0x37373c))
        .rounded_md()
        .overflow_hidden()
        .font_family(app::interface_family())
        .text_size(px(app::text_size()))
        .text_color(fg)
        .child(
            col()
                .p_2()
                .bg(rgb(0x27272a))
                .child("Workshop")
                .child("Garden"),
        )
        .child(
            col()
                .flex_1()
                .p_2()
                .bg(rgb(0x202024))
                .child(tile("Notes.md"))
                .child(
                    tile("Next steps.pdf")
                        .bg(rgb(0x365b82))
                        .text_color(gpui::rgb(app::selection_text())),
                )
                .child(tile("Quotes")),
        )
        .child(
            col()
                .flex_1()
                .p_2()
                .bg(rgb(0x19191d))
                .font_family(app::reading_family())
                .text_size(px(app::reading_size()))
                .child("Plan a workshop for 12 people.")
                .child("Your workshop starts at 10 AM."),
        )
}
