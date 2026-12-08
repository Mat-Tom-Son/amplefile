use super::*;
use crate::{
    folder_panel::FolderStyle,
    views::{caption, styled_glyph},
};
use gpui_component::{
    Disableable as _, Selectable as _,
    color_picker::{ColorPicker, ColorPickerEvent},
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};
use serde_json::json;
use std::io;

pub(super) const COLORS: [(&str, u32); 24] = [
    ("Slate", 0x64748b),
    ("Stone", 0xa8a29e),
    ("Sand", 0xd6a46b),
    ("Cocoa", 0xa47551),
    ("Rose", 0xf43f5e),
    ("Coral", 0xfb7185),
    ("Orange", 0xf97316),
    ("Amber", 0xf59e0b),
    ("Yellow", 0xeab308),
    ("Lime", 0x84cc16),
    ("Sage", 0x84a98c),
    ("Green", 0x22c55e),
    ("Forest", 0x15803d),
    ("Mint", 0x6ee7b7),
    ("Teal", 0x14b8a6),
    ("Cyan", 0x06b6d4),
    ("Sky", 0x38bdf8),
    ("Blue", 0x3b82f6),
    ("Indigo", 0x6366f1),
    ("Violet", 0x8b5cf6),
    ("Lavender", 0xc4b5fd),
    ("Plum", 0xa855f7),
    ("Pink", 0xf472b6),
    ("Fuchsia", 0xd946ef),
];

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
                    .child(h_flex().justify_between().child("Name").children(
                        match self.name_save {
                            FieldSave::Saving => Some(caption("Saving…")),
                            FieldSave::Saved => Some(caption("Saved")),
                            FieldSave::Pristine => None,
                        },
                    ))
                    .child(Input::new(&self.name).disabled(self.name_save == FieldSave::Saving))
                    .children(self.name_error.as_ref().map(|error| {
                        h_flex().gap(px(4.)).child(caption(error.clone())).child(
                            Button::new("retry-folder-name")
                                .label("Try Again")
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
            .disabled(self.busy)
            .dropdown_menu(move |menu, _, _| {
                let (undo_view, reset_view, import_view, export_view) =
                    (owner.clone(), owner.clone(), owner.clone(), owner.clone());
                menu.item(
                    PopupMenuItem::new("Undo Appearance")
                        .disabled(!undo)
                        .on_click(move |_, w, cx| {
                            let _ = undo_view.update(cx, |view, cx| {
                                view.change_appearance(AppearanceAct::Undo, w, cx)
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("Reset Appearance")
                        .disabled(!reset)
                        .on_click(move |_, w, cx| {
                            let _ = reset_view.update(cx, |view, cx| {
                                view.change_appearance(AppearanceAct::Reset, w, cx)
                            });
                        }),
                )
                .item(PopupMenuItem::new("Import").on_click(move |_, w, cx| {
                    let _ = import_view.update(cx, |view, cx| view.import(w, cx));
                }))
                .item(PopupMenuItem::new("Export").on_click(move |_, w, cx| {
                    let _ = export_view.update(cx, |view, cx| view.export(w, cx));
                }))
            })
    }

    pub(super) fn color_section(&self, cx: &Context<Self>) -> gpui::Div {
        let current = self.folder_style().color;
        v_flex()
            .gap(px(8.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Color"))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(5.))
                    .children(COLORS.into_iter().enumerate().map(|(i, (label, color))| {
                        let active = color == current;
                        Button::new(("color", i))
                            .compact()
                            .selected(active)
                            .disabled(self.busy)
                            .child(
                                h_flex()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .size(px(16.))
                                            .rounded_full()
                                            .bg(rgb(color))
                                            .flex()
                                            .justify_center()
                                            .items_center()
                                            .text_size(px(11.))
                                            .when(active, |dot| dot.child("✓")),
                                    )
                                    .child(label),
                            )
                            .on_click(
                                cx.listener(move |view, _, w, cx| view.set_color(color, w, cx)),
                            )
                    })),
            )
            .child(
                h_flex().justify_between().child("Custom Color").child(
                    h_flex()
                        .gap(px(8.))
                        .child(caption(format!("#{current:06X}")))
                        .child(ColorPicker::new(&self.color)),
                ),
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
                .spawn(async move {
                    let mut bytes = serde_json::to_vec_pretty(&proposal?)?;
                    bytes.push(b'\n');
                    std::fs::write(path, bytes)
                })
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

fn proposal(folder: &ConnectedFolder, appearance: &Value, color: u32) -> io::Result<Value> {
    let upgraded = amplefile_core::normalize_appearance(appearance, true);
    let mut customization = upgraded.as_object().cloned().unwrap_or_default();
    customization.insert("schema".into(), json!(2));
    if !customization.contains_key("primary") {
        customization.insert(
            "primary".into(),
            amplefile_core::accent(&format!("#{color:06x}"))?,
        );
    }
    let name: String = format!("{} appearance", folder.name)
        .chars()
        .take(80)
        .collect();
    Ok(json!({
        "kind": "amplefile.connected-folder-appearance",
        "version": 1,
        "name": name,
        "description": "A safe, code-free Connected Folder appearance preset.",
        "target": { "connectedFolderId": folder.id, "connectedFolderName": folder.name },
        "customization": customization,
        "createdBy": "human",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_upgrades_a_legacy_preset_and_keeps_its_banner_and_icon() {
        let folder: ConnectedFolder = serde_json::from_value(json!({
            "id": "space-0000000000000001", "name": "Field Notes!", "connectedFolderRoot": "/tmp/field-notes", "location": {"kind":"linked","storage":"local"},
            "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z",
        })).unwrap();
        let input = json!({
            "schema": 1, "color": "#388ea5", "color2": "#b90000",
            "iconName": "coffee", "bannerPreset": "ember", "css": "discard me",
        });
        let value = proposal(&folder, &input, 0xfaabba).unwrap();
        assert_eq!(
            export_name(&folder.name),
            "field-notes-appearance.connected-folder.json"
        );
        assert_eq!(value["kind"], "amplefile.connected-folder-appearance");
        assert_eq!(value["version"], 1);
        assert_eq!(value["customization"]["schema"], 2);
        assert_eq!(value["customization"]["primary"]["referenceHex"], "#388ea5");
        assert_eq!(
            value["customization"]["secondary"]["referenceHex"],
            "#b90000"
        );
        assert_eq!(value["customization"]["iconName"], "coffee");
        assert_eq!(value["customization"]["bannerPreset"], "ember");
        assert!(value["customization"].get("css").is_none());
    }
}
