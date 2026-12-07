use super::*;
use amplefile_engine::ImageModelChoice;

pub(super) struct Controls {
    pub(super) key: Entity<InputState>,
    pub(super) editing: Option<String>,
}
impl Controls {
    pub fn new(w: &mut Window, cx: &mut Context<Settings>) -> Self {
        Self {
            key: cx.new(|cx| InputState::new(w, cx).placeholder("API Key").masked(true)),
            editing: None,
        }
    }
}
pub(super) fn read(client: &HostClient) -> Value {
    client
        .image_settings()
        .unwrap_or_else(|e| serde_json::json!({"error":e.to_string()}))
}

impl Settings {
    pub(super) fn edit_image_key(
        &mut self,
        provider: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.images.key.update(cx, |i, cx| {
            i.set_value("", w, cx);
            if provider.is_some() {
                i.focus(w, cx);
            }
        });
        self.images.editing = provider;
        cx.notify();
    }
    pub(super) fn save_image_key(
        &mut self,
        provider: String,
        remove: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = if remove {
            None
        } else {
            let entered = self.images.key.read(cx).value().trim().to_string();
            if entered.is_empty() {
                return;
            }
            Some(entered)
        };
        self.edit_image_key(None, w, cx);
        self.change(
            move |client| client.set_image_provider_key(provider, key),
            cx,
        );
    }
    pub(super) fn choose_image_model(
        &mut self,
        choice: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        self.change(
            move |h| {
                h.set_image_model(choice.map(|(provider, id)| ImageModelChoice { provider, id }))
            },
            cx,
        );
    }
    pub(super) fn image_providers(&self, cx: &Context<Self>) -> Div {
        let mut list = col().mt_3().child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Image Providers"),
        );
        if let Some(error) = self.data["error"].as_str() {
            return list.child(note(error.to_owned()));
        }
        for (i, provider) in self.data["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let (Some(id), Some(name)) = (provider["id"].as_str(), provider["name"].as_str())
            else {
                continue;
            };
            let id = id.to_owned();
            let saved = provider["configured"] == true;
            let status = if provider["requiresReentry"] == true {
                "Enter API Key Again"
            } else if saved {
                "API Key Saved"
            } else {
                "Not Connected"
            };
            let edit = id.clone();
            list = list.child(
                row()
                    .justify_between()
                    .child(div().child(name.to_owned()))
                    .child(note(status))
                    .child(
                        Button::new(("image-provider", i))
                            .label(if saved { "Manage" } else { "Set Up" })
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.edit_image_key(Some(edit.clone()), w, cx)
                            })),
                    ),
            );
            if self.images.editing.as_ref() == Some(&id) {
                let save = id.clone();
                let mut buttons = row()
                    .child(
                        Button::new(("image-key-save", i))
                            .label("Save API Key")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.save_image_key(save.clone(), false, w, cx)
                            })),
                    )
                    .child(
                        Button::new(("image-key-cancel", i))
                            .label("Cancel")
                            .on_click(cx.listener(|s, _, w, cx| s.edit_image_key(None, w, cx))),
                    );
                if saved {
                    buttons = buttons.child(
                        Button::new(("image-key-remove", i))
                            .label("Remove API Key")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.save_image_key(id.clone(), true, w, cx)
                            })),
                    );
                }
                list = list.child(Input::new(&self.images.key)).child(buttons);
            }
        }
        list
    }
    pub(super) fn image_choices(&self) -> Vec<(String, Option<(String, String)>, bool)> {
        let current = &self.data["selected"];
        let auto = self.data["automatic"]["name"]
            .as_str()
            .map(|s| format!("Automatic · {s}"))
            .unwrap_or_else(|| "Automatic".to_owned());
        let mut choices = vec![(
            auto,
            None,
            current.is_null() || self.data["selectedAvailable"] == false,
        )];
        for m in self.data["models"].as_array().into_iter().flatten() {
            if let (Some(provider), Some(id), Some(name)) =
                (m["provider"].as_str(), m["id"].as_str(), m["name"].as_str())
            {
                choices.push((
                    name.to_owned(),
                    Some((provider.to_owned(), id.to_owned())),
                    current["id"] == id && current["provider"] == provider,
                ));
            }
        }
        choices
    }
    pub(super) fn image_models(&self, cx: &Context<Self>) -> Div {
        let mut panel = col()
            .mt_3()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Image Model"));
        if let Some(error) = self.data["error"].as_str() {
            return panel.child(note(error.to_owned()));
        }
        if self.data["selectedAvailable"] == false && !self.data["selected"].is_null() {
            panel = panel.child(note("The saved image model is unavailable."));
        }
        for (i, (name, choice, selected)) in self.image_choices().into_iter().enumerate() {
            panel = panel.child(
                Button::new(("image-model", i))
                    .label(name)
                    .when(selected, |b| b.bg(rgb(0x3d546b)))
                    .on_click(
                        cx.listener(move |s, _, _, cx| s.choose_image_model(choice.clone(), cx)),
                    ),
            );
        }
        panel
    }
}
