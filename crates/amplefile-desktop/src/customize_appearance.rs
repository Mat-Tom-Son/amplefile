use super::*;
use crate::menus::PopupMenuItem;
use crate::{
    folder_panel::FolderStyle,
    views::{caption, styled_glyph},
};
use amplefile_desktop::ui::{Button as DesignButton, ButtonSize, ButtonVariant, icons, tokens};
use gpui::Focusable as _;
use gpui_component::{
    Selectable as _,
    color_picker::{ColorPicker, ColorPickerEvent},
    h_flex, v_flex,
};
use serde::{Serialize, Serializer, ser::SerializeMap};
use std::io;

pub(super) use crate::appearance::theme::FOLDER_COLOR_PRESETS as COLORS;

pub(super) fn color_picker(
    w: &mut Window,
    cx: &mut Context<Customize>,
) -> Entity<ColorPickerState> {
    let picker = cx.new(|cx| ColorPickerState::new(w, cx));
    cx.subscribe_in(&picker, w, |view: &mut Customize, _, event, w, cx| {
        if let ColorPickerEvent::Change(Some(color)) = event {
            let color: gpui::Rgba = (*color).into();
            let bytes = [color.r, color.g, color.b].map(|value| (value * 255.).round() as u8);
            view.set_color(u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]), w, cx);
        }
    })
    .detach();
    picker
}

impl Customize {
    pub(super) fn refresh_contrast_warning(&mut self) {
        let active =
            self.appearance.get("primary").is_some() || self.appearance.get("color").is_some();
        let color = self.folder_style().color;
        self.contrast_warning =
            active && !amplefile_core::connected_folder_accent_meets_contrast_targets(color);
    }

    pub(super) fn folder_style(&self) -> FolderStyle {
        FolderStyle::from_record(&self.folder.id, &self.appearance)
    }

    pub(super) fn identity(&self, cx: &Context<Self>) -> gpui::Div {
        let style = self.folder_style();
        h_flex()
            .gap(px(16.))
            .child(styled_glyph(true, true, Some(&style), 84.))
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(5.))
                    .child(
                        h_flex()
                            .justify_between()
                            .child("Name")
                            .children(self.name_save.status("customize-name-save")),
                    )
                    .child(crate::semantics::input(
                        "connected-folder-name",
                        format!("Connected Folder name for {}", self.folder.name),
                        &self.name,
                        cx,
                        Input::new(&self.name).disabled(self.name_save == FieldSave::Saving),
                    ))
                    .children(self.name_error.as_ref().map(|error| {
                        h_flex().gap(px(4.)).child(caption(error.clone())).child(
                            Button::new("retry-folder-name")
                                .label("Try Again")
                                .accessible()
                                .compact()
                                .on_click(cx.listener(|view, _, w, cx| view.save_name(w, cx))),
                        )
                    }))
                    .child(self.appearance_options(cx)),
            )
    }

    fn appearance_options(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let undo = self.can_undo;
        let reset = !self.appearance.is_null();
        Button::new("appearance-options")
            .compact()
            .label("Appearance Options")
            .accessible()
            .disabled(self.busy)
            .dropdown_menu("Appearance Options", move |menu, _, _| {
                let (undo_view, reset_view, import_view, export_view) =
                    (owner.clone(), owner.clone(), owner.clone(), owner.clone());
                menu.entry(
                    PopupMenuItem::new("Undo Appearance")
                        .disabled(!undo)
                        .on_click(move |_, w, cx| {
                            let _ = undo_view.update(cx, |view, cx| {
                                view.change_appearance(AppearanceAct::Undo, w, cx)
                            });
                        }),
                )
                .entry(
                    PopupMenuItem::new("Reset Appearance")
                        .disabled(!reset)
                        .on_click(move |_, w, cx| {
                            let _ = reset_view.update(cx, |view, cx| {
                                view.change_appearance(AppearanceAct::Reset, w, cx)
                            });
                        }),
                )
                .entry(PopupMenuItem::new("Import").on_click(move |_, w, cx| {
                    let _ = import_view.update(cx, |view, cx| view.import(w, cx));
                }))
                .entry(PopupMenuItem::new("Export").on_click(move |_, w, cx| {
                    let _ = export_view.update(cx, |view, cx| view.export(w, cx));
                }))
            })
    }

    pub(super) fn color_section(&self, cx: &Context<Self>) -> gpui::Div {
        let current = self.folder_style().color;
        let hex = format!("#{current:06X}");
        let ui = crate::appearance::ui();
        let picker = ColorPicker::new(&self.color);
        let focus = picker.focus_handle(cx);
        let activate: crate::semantics::Click = std::rc::Rc::new({
            let focus = focus.clone();
            move |_, w, cx| {
                focus.focus(w);
                if let Ok(enter) = gpui::Keystroke::parse("enter") {
                    w.dispatch_keystroke(enter, cx);
                }
            }
        });
        let trigger = crate::semantics::Description::new(
            "custom-color",
            accesskit::Role::ColorWell,
            "Choose Connected Folder Color",
        )
        .properties(|node| {
            let [_, red, green, blue] = current.to_be_bytes();
            node.set_color_value(accesskit::Color {
                red,
                green,
                blue,
                alpha: 255,
            });
            node.set_description(hex.clone());
        })
        .focused_with(focus)
        .click(activate.clone())
        // The shared picker handles Confirm but only binds Escape. The
        // component library's Dialog context supplies the Enter binding.
        .wrap(
            h_flex()
                .id("custom-color-trigger")
                .key_context("Dialog")
                .gap(tokens::SPACE_8)
                .child(
                    DesignButton::new(ui, "custom-color-value", hex)
                        .variant(ButtonVariant::Tool)
                        .size(ButtonSize::Compact)
                        .build()
                        .into_element()
                        .on_click(move |event, w, cx| activate(event, w, cx)),
                )
                .child(picker),
        );
        v_flex()
            .gap(tokens::SPACE_8)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Color"))
            .child(h_flex().flex_wrap().gap(tokens::SPACE_5).children(
                COLORS.into_iter().enumerate().map(|(i, (label, color))| {
                    let active = color == current;
                    Button::new(("color", i))
                        .compact()
                        .without_press_scale()
                        .feedback_timing(120, crate::motion::ease)
                        .accessible_as(accesskit::Role::Button, format!("Use {label} Color"))
                        .accessible_properties(move |node| node.set_toggled(active.into()))
                        .selected(active)
                        .disabled(self.busy)
                        .child(
                            h_flex()
                                .gap(tokens::SPACE_5)
                                .child(
                                    div()
                                        .size(tokens::ICON)
                                        .rounded_full()
                                        .bg(gpui::rgb(color))
                                        .flex()
                                        .justify_center()
                                        .items_center()
                                        .when(active, |dot| {
                                            dot.child(icons::glyph("check", tokens::SPACE_12))
                                        }),
                                )
                                .child(label),
                        )
                        .on_click(cx.listener(move |view, _, w, cx| view.set_color(color, w, cx)))
                }),
            ))
            .child(
                h_flex()
                    .justify_between()
                    .child("Custom Color")
                    .child(trigger),
            )
    }

    pub(super) fn export(&mut self, w: &Window, cx: &mut Context<Self>) {
        let proposal = proposal(&self.folder, &self.appearance, self.folder_style().color);
        let name = export_name(&self.folder.name);
        let directory = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.folder.root.clone());
        let path = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(w, async move |this, cx| {
            let path = match path.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => return,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |view, _, cx| {
                        view.notice = Some(format!("Couldn’t export appearance. {error}"));
                        cx.notify();
                    });
                    return;
                }
                Err(_) => return,
            };
            let result = cx
                .background_executor()
                .spawn(async move { std::fs::write(path, proposal?) })
                .await;
            let _ = this.update_in(cx, |view, _, cx| {
                view.notice = result
                    .err()
                    .map(|error| format!("Couldn’t export appearance. {error}"));
                cx.notify();
            });
        })
        .detach();
    }
}

fn export_name(name: &str) -> String {
    let slug = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let slug = if slug.is_empty() {
        "connected-folder"
    } else {
        &slug
    };
    format!("{slug}-appearance.connected-folder.json")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Proposal<'a> {
    kind: &'static str,
    version: u8,
    name: String,
    description: &'static str,
    target: Target<'a>,
    customization: OrderedFields<'a>,
    created_by: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Target<'a> {
    connected_folder_id: &'a str,
    connected_folder_name: &'a str,
}

// The exported wire format owns key order independently of serde_json features.
struct OrderedFields<'a>(&'a Value, &'static [&'static str]);

impl Serialize for OrderedFields<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for &key in self.1 {
            let Some(value) = self.0.get(key) else {
                continue;
            };
            match key {
                "primary" | "secondary" => {
                    map.serialize_entry(
                        key,
                        &OrderedFields(value, &["schema", "hue", "chroma", "referenceHex"]),
                    )?;
                }
                "bannerFraming" => {
                    map.serialize_entry(key, &OrderedFields(value, &["x", "y", "zoom"]))?;
                }
                "x" | "y" | "zoom" if value.as_f64().is_some_and(|n| n.fract() == 0.) => {
                    map.serialize_entry(key, &(value.as_f64().unwrap_or_default() as u64))?;
                }
                _ => map.serialize_entry(key, value)?,
            }
        }
        map.end()
    }
}

fn proposal(folder: &ConnectedFolder, appearance: &Value, color: u32) -> io::Result<Vec<u8>> {
    let mut customization = amplefile_core::normalize_appearance(appearance, true);
    customization["schema"] = 2.into();
    if customization.get("primary").is_none() {
        customization["primary"] = amplefile_core::accent(&format!("#{color:06x}"))?;
    }
    let mut remaining = 80;
    let name = format!("{} appearance", folder.name)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take_while(|character| {
            let n = character.len_utf16();
            if remaining < n {
                return false;
            }
            remaining -= n;
            true
        })
        .collect();
    let export = Proposal {
        kind: "amplefile.connected-folder-appearance",
        version: 1,
        name,
        description: "A safe, code-free Connected Folder appearance preset.",
        target: Target {
            connected_folder_id: &folder.id,
            connected_folder_name: &folder.name,
        },
        customization: OrderedFields(
            &customization,
            &[
                "schema",
                "primary",
                "secondary",
                "iconName",
                "bannerName",
                "bannerImage",
                "bannerImagePosition",
                "bannerPreset",
                "bannerFraming",
                "bannerLayout",
                "bannerIconStyle",
                "bannerTitleFill",
            ],
        ),
        created_by: "human",
    };
    let mut bytes = serde_json::to_vec_pretty(&export)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn export_matches_the_fixed_release_proposal_byte_for_byte() {
        let folder: ConnectedFolder = serde_json::from_value(json!({
            "id": "space-0000000000000001", "name": "Field Notes!", "connectedFolderRoot": "/tmp/field-notes", "location": {"kind":"linked","storage":"local"},
            "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z",
        })).unwrap();
        let input = json!({
            "schema": 1, "color": "#388ea5", "color2": "#b90000",
            "iconName": "coffee", "bannerPreset": "ember", "css": "discard me",
            "bannerFraming": {"x": 42, "y": 38.5, "zoom": 1.25},
        });
        let fallback = u32::from_str_radix("faabba", 16).unwrap();
        let value = proposal(&folder, &input, fallback).unwrap();
        assert_eq!(
            export_name(&folder.name),
            "field-notes-appearance.connected-folder.json"
        );
        assert_eq!(
            value,
            include_bytes!("../tests/fixtures/linux-0.4.1-appearance-export.json")
        );
        for (input, expected) in [
            (
                json!({"iconName": "coffee"}),
                &include_bytes!("../tests/fixtures/linux-0.4.1-appearance-export-icon.json")[..],
            ),
            (
                json!({"bannerPreset": "ember"}),
                &include_bytes!("../tests/fixtures/linux-0.4.1-appearance-export-banner.json")[..],
            ),
        ] {
            assert_eq!(proposal(&folder, &input, fallback).unwrap(), expected);
        }
    }
}
