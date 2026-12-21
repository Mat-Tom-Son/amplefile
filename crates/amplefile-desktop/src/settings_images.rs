use super::*;
use amplefile_desktop::ui::ModelCatalog;
use amplefile_engine::ImageModelChoice;

pub(super) struct ImageOption {
    name: String,
    choice: Option<ImageModelChoice>,
    selected: bool,
}

pub(super) struct Controls {
    pub(super) key: Entity<InputState>,
    pub(super) editing: Option<String>,
    pub(super) saving: bool,
    pub(super) revealed: bool,
    revision_on_edit: Option<String>,
    removing: bool,
    conflict: bool,
    feedback: Option<(String, String)>,
}

fn revision<'a>(data: &'a Value, id: &str) -> Option<&'a str> {
    data["providers"]
        .as_array()?
        .iter()
        .find(|provider| provider["id"] == id)?
        .get("revision")?
        .as_str()
}

impl Controls {
    pub fn new(w: &mut Window, cx: &mut Context<Settings>) -> Self {
        let key = cx.new(|cx| InputState::new(w, cx).placeholder("API Key").masked(true));
        cx.subscribe_in(&key, w, |s, _, e, w, cx| match e {
            InputEvent::PressEnter { secondary: false } => {
                if let Some(id) = s.images.editing.clone() {
                    s.save_image_key(id, false, w, cx)
                }
            }
            InputEvent::Change => cx.notify(),
            _ => (),
        })
        .detach();
        Self {
            key,
            editing: None,
            saving: false,
            revealed: false,
            revision_on_edit: None,
            removing: false,
            conflict: false,
            feedback: None,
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
        if self.images.saving {
            return;
        }
        let revision = provider.as_deref().and_then(|id| revision(&self.data, id));
        if provider.is_some() && revision.is_none() {
            return;
        }
        self.images.revealed = false;
        self.images.feedback = None;
        self.images.conflict = false;
        self.images.revision_on_edit = revision.map(str::to_owned);
        self.images.key.update(cx, |field, cx| {
            field.set_value("", w, cx);
            field.set_masked(true, w, cx);
            if let Some(id) = &provider {
                let label = if id == "openai" { "OpenAI" } else { "Google" };
                field.set_placeholder(format!("Paste {label} API key"), w, cx);
                field.focus(w, cx);
            }
        });
        self.images.editing = provider;
        cx.notify();
    }
    pub(super) fn reveal_image_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.images.saving || self.images.editing.is_none() {
            return;
        }
        self.images.revealed = !self.images.revealed;
        self.images.key.update(cx, |field, cx| {
            field.set_masked(!self.images.revealed, w, cx);
            field.focus(w, cx)
        });
        cx.notify();
    }
    pub(super) fn save_image_key(
        &mut self,
        provider: String,
        remove: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy
            || self.images.saving
            || self.images.editing.as_ref() != Some(&provider)
            || self.images.conflict
            || revision(&self.data, &provider) != self.images.revision_on_edit.as_deref()
        {
            return;
        }
        let Some(revision) = self.images.revision_on_edit.clone() else {
            return;
        };
        let key = if remove {
            None
        } else {
            let entered = self.images.key.read(cx).value().trim().to_string();
            if entered.is_empty() {
                return;
            }
            Some(entered)
        };
        self.images.saving = true;
        self.images.removing = remove;
        self.images.feedback = None;
        let state = self.state.clone();
        let id = provider.clone();
        let save = cx.background_executor().spawn(async move {
            let host = HostClient::connect(&state)?;
            let applied = host.change_image_provider_key(id, key, revision)?;
            Ok::<_, std::io::Error>((applied, read(&host)))
        });
        cx.spawn_in(w, async move |view, w| {
            let result = save.await;
            let _ = view.update_in(w, |s, w, cx| {
                s.images.saving = false;
                match result {
                    Ok((true, data)) => {
                        s.edit_image_key(None, w, cx);
                        if s.page == Page::Providers || s.page == Page::Models {
                            s.data = data;
                        }
                        s.images.feedback = Some((
                            provider,
                            if remove {
                                "API key removed"
                            } else {
                                "API key saved"
                            }
                            .into(),
                        ));
                    }
                    Ok((false, data)) => {
                        if data["providers"].is_array() && s.page == Page::Providers {
                            s.data = data;
                        }
                        s.images.conflict = true;
                    }
                    Err(e) => s.images.feedback = Some((provider, e.to_string())),
                }
                s.refresh_returned_accounts(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn choose_image_model(
        &mut self,
        choice: Option<ImageModelChoice>,
        cx: &mut Context<Self>,
    ) {
        self.model_row = None;
        self.change(move |h| h.set_image_model(choice), cx);
    }
    pub(super) fn image_providers(&self, cx: &Context<Self>) -> Div {
        let mut section = col()
            .gap(SPACE_8)
            .child(
                Description::new("image-providers-heading", Role::Heading, "Image Providers")
                    .wrap(settings_heading("Image Providers")),
            )
            .child(note(
                "Optional. Codex makes pictures with your ChatGPT sign-in when it’s ready.",
            ));
        let error = self.data["error"].as_str();
        if let Some(error) = error {
            section = section.child(
                Description::new("image-provider-read-error", Role::Alert, error.to_owned())
                    .properties(|node| node.set_live(accesskit::Live::Assertive))
                    .wrap(
                        col().gap(SPACE_4).child(note(error.to_owned())).child(
                            Button::new("retry-image-providers")
                                .design(ButtonSize::Settings)
                                .label("Try Again")
                                .accessible()
                                .disabled(self.busy)
                                .on_click(
                                    cx.listener(|s, _, _, cx| s.load(Page::Providers, true, cx)),
                                ),
                        ),
                    ),
            );
        }
        let Some(providers) = self.data["providers"].as_array() else {
            return section.when(error.is_none(), |section| {
                section.child(
                    row()
                        .gap(SPACE_6)
                        .child(crate::controls::spinner("image-providers-busy", 16.))
                        .child(note("Loading Image Providers…")),
                )
            });
        };
        if providers
            .iter()
            .any(|provider| provider["requiresReentry"] == true)
        {
            let message = "Saved API keys could not be read. Add your keys again.";
            section = section.child(
                Description::new("image-provider-credentials", Role::Status, message)
                    .properties(|node| node.set_live(accesskit::Live::Polite))
                    .wrap(note(message)),
            );
        }
        let changed = self.images.conflict
            || self.images.editing.as_deref().is_some_and(|id| {
                revision(&self.data, id) != self.images.revision_on_edit.as_deref()
            });
        if changed {
            section = section.child(
                row()
                    .child(note("Image keys changed in another window."))
                    .child(
                        Button::new("reload-image-key")
                            .design(ButtonSize::Compact)
                            .compact()
                            .label("Reload")
                            .accessible()
                            .disabled(self.busy || self.images.saving)
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.edit_image_key(None, w, cx);
                                s.load(Page::Providers, true, cx);
                            })),
                    ),
            );
        }
        let mut list = settings_card().overflow_hidden();
        for (i, provider) in providers.iter().enumerate() {
            let (Some(id), Some(name)) = (provider["id"].as_str(), provider["name"].as_str())
            else {
                continue;
            };
            let id = id.to_owned();
            let saved = provider["configured"] == true;
            let editing = self.images.editing.as_ref() == Some(&id);
            let disabled = self.images.saving || self.busy;
            let status = if saved {
                "API Key Saved"
            } else {
                "Not Connected"
            };
            let mut actions = row().flex_shrink_0();
            if !editing {
                let edit = id.clone();
                actions = actions.child(
                    settings_action(
                        ("image-provider", i),
                        if saved { "Change Key" } else { "Add Key" },
                    )
                    .accessible_as(
                        Role::Button,
                        format!("{} {name} API Key", if saved { "Change" } else { "Add" }),
                    )
                    .disabled(disabled || revision(&self.data, &id).is_none())
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.edit_image_key(Some(edit.clone()), w, cx)),
                    ),
                );
            }
            let mut provider_row = harness_setup::provider_row(
                name.to_owned(),
                &match id.as_str() {
                    "google" => "Makes pictures with a Google API key.".into(),
                    "openai" => "Makes pictures with an OpenAI API key.".into(),
                    _ => format!("Makes pictures with a {name} API key."),
                },
                status.to_owned(),
                saved,
                actions,
            );
            if editing {
                provider_row = provider_row
                    .when(provider["previousReleaseKeyRetained"] == true, |row| {
                        let message = "If you go back to AmpleFile 0.4.1, it will still use the API key saved there.";
                        row.child(semantics::text(("image-key-downgrade", i), message, note(message)))
                    })
                    .child(
                        note(if saved { "New API Key" } else { "API Key" }),
                    )
                    .child(
                        row()
                            .child(
                                div().min_w_0().flex_1().child(
                                    semantics::input(
                                        ("image-key", i),
                                        format!("{name} API Key"),
                                        &self.images.key,
                                        cx,
                                        Field::input(crate::appearance::ui(), FieldKind::Settings, Input::new(&self.images.key).disabled(self.images.saving)),
                                    )
                                    .properties(|node| {
                                        node.set_role(Role::PasswordInput);
                                        node.clear_value();
                                        if self.images.saving {
                                            node.set_disabled();
                                            node.remove_action(accesskit::Action::SetValue);
                                        }
                                    }),
                                ),
                            )
                            .child(
                                Button::new(("image-key-show", i))
                                    .design(ButtonSize::Compact)
                                    .compact()
                                    .ghost()
                                    .xsmall()
                                    .label(if self.images.revealed { "Hide" } else { "Show" })
                                    .accessible_as(
                                        Role::Button,
                                        format!(
                                            "{} {name} API Key",
                                            if self.images.revealed { "Hide" } else { "Show" }
                                        ),
                                    )
                                    .tooltip(if self.images.revealed {
                                        "Hide API Key"
                                    } else {
                                        "Show API Key"
                                    })
                                    .disabled(disabled)
                                    .on_click(cx.listener(|s, _, w, cx| s.reveal_image_key(w, cx))),
                            ),
                    );
                let save = id.clone();
                let mut buttons = row();
                if saved {
                    let id = id.clone();
                    buttons = buttons.child(
                        Button::new(("image-key-remove", i))
                            .accessible_as(Role::Button, format!("Remove {name} API Key"))
                            .compact()
                            .label(if self.images.saving && self.images.removing {
                                "Removing…"
                            } else {
                                "Remove Key"
                            })
                            .disabled(disabled || changed)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.save_image_key(id.clone(), true, w, cx)
                            })),
                    );
                }
                provider_row = provider_row.child(
                    buttons
                        .child(div().flex_1())
                        .child(
                            Button::new(("image-key-cancel", i))
                                .design(ButtonSize::Compact)
                                .accessible()
                                .compact()
                                .label("Cancel")
                                .disabled(disabled)
                                .on_click(cx.listener(|s, _, w, cx| s.edit_image_key(None, w, cx))),
                        )
                        .child(
                            Button::new(("image-key-save", i))
                                .accessible_as(Role::Button, format!("Save {name} API Key"))
                                .compact()
                                .primary()
                                .label(if self.images.saving && !self.images.removing {
                                    "Saving…"
                                } else {
                                    "Save Key"
                                })
                                .disabled(
                                    disabled
                                        || changed
                                        || self.images.key.read(cx).value().trim().is_empty(),
                                )
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.save_image_key(save.clone(), false, w, cx)
                                })),
                        ),
                );
            }
            if let Some((who, feedback)) = &self.images.feedback
                && who == &id
            {
                provider_row = provider_row.child(note(feedback.clone()));
            }
            list = list.child(provider_row);
        }
        section = section.child(list);
        section
    }
    pub(super) fn image_choices(&self) -> Vec<ImageOption> {
        let current = &self.data["selected"];
        let auto = self.data["automatic"]["name"]
            .as_str()
            .map(|s| format!("Automatic · {s}"))
            .unwrap_or_else(|| "Automatic".to_owned());
        let mut choices = vec![ImageOption {
            name: auto,
            choice: None,
            selected: current.is_null() || self.data["selectedAvailable"] == false,
        }];
        for m in self.data["models"].as_array().into_iter().flatten() {
            if let (Some(provider), Some(id), Some(name)) =
                (m["provider"].as_str(), m["id"].as_str(), m["name"].as_str())
            {
                choices.push(ImageOption {
                    name: name.to_owned(),
                    choice: Some(ImageModelChoice {
                        provider: provider.to_owned(),
                        id: id.to_owned(),
                    }),
                    selected: current["id"] == id && current["provider"] == provider,
                });
            }
        }
        choices
    }
    pub(super) fn image_models(
        &self,
        columns: amplefile_desktop::ui::ModelColumns,
        cx: &Context<Self>,
    ) -> Div {
        let choices = self.image_choices();
        let label = choices
            .iter()
            .find(|option| option.selected)
            .map(|option| option.name.as_str())
            .unwrap_or("Automatic");
        let i = self.model_rows.len();
        let open = self.model_row == Some(i);
        let trigger = model_page::model_trigger(
            columns,
            "image-model-menu",
            label.to_owned(),
            None,
            choices.len() > 1,
            open,
        )
        .accessible_as(Role::ComboBox, "Image Model")
        .accessible_properties({
            let label = label.to_owned();
            move |node| {
                node.set_expanded(open);
                node.set_has_popup(accesskit::HasPopup::Listbox);
                node.set_value(label);
            }
        })
        .on_click(cx.listener(move |s, event: &gpui::ClickEvent, w, cx| {
            if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                s.open_model_row(i, !open, w, cx);
            }
        }));
        let mut menu = crate::motion::MotionPopover::new(
            "image-model-picker",
            open,
            trigger,
            cx.listener(move |s, open, w, cx| s.open_model_row(i, *open, w, cx)),
        )
        .align_right()
        .track_focus(&self.filter.read(cx).focus_handle(cx));
        if open {
            let query = self.filter.read(cx).value().to_lowercase();
            let mut list = ListBox::scrollable("image-options").max_h(SETTINGS_MODEL_LIST_HEIGHT);
            let mut any = false;
            for (
                n,
                ImageOption {
                    name,
                    choice,
                    selected,
                },
            ) in choices.into_iter().enumerate()
            {
                if !name.to_lowercase().contains(&query) {
                    continue;
                }
                any = true;
                let id = ("image-model", n);
                list = list.child(
                    Description::new(id, Role::RadioButton, format!("Image Model, {name}"))
                        .properties(move |node| node.set_toggled(selected.into()))
                        .press(
                            ModelCatalog::option(
                                crate::appearance::overlay_ui(),
                                id,
                                name.clone(),
                                selected,
                            )
                            .tooltip(move |_, cx| crate::controls::tooltip(name.clone(), cx)),
                            cx.listener(move |s, _, _, cx| {
                                s.choose_image_model(choice.clone(), cx)
                            }),
                        ),
                );
            }
            if !any {
                list = list.child(note("No matching models"));
            }
            menu = menu.child(
                Description::new("image-model-options", Role::Group, "Image Model Choices")
                    .with_parent(page_panel_id())
                    .wrap(
                        col()
                            .min_h_0()
                            .w(SETTINGS_MODEL_MENU_WIDTH)
                            .child(semantics::input(
                                "image-model-search",
                                "Search Models",
                                &self.filter,
                                cx,
                                Field::input(
                                    crate::appearance::ui(),
                                    FieldKind::Settings,
                                    Input::new(&self.filter),
                                )
                                .flex_shrink_0(),
                            ))
                            .child(
                                Description::new("image-model-list", Role::ListBox, "Image Models")
                                    .wrap(list),
                            ),
                    ),
            );
        }
        let mut panel = settings_card().child(
            columns
                .row(crate::appearance::ui(), false)
                .child(columns.label().child("Image Model"))
                .child(columns.controls().child(menu)),
        );
        if let Some(error) = self.data["error"].as_str() {
            let text = format!("Image Model · {error}");
            panel = panel
                .child(
                    Description::new("image-model-read-error", Role::Alert, text.clone())
                        .properties(|node| node.set_live(accesskit::Live::Assertive))
                        .wrap(note(text)),
                )
                .child(
                    row().child(
                        settings_action("retry-image-models", "Try Again")
                            .disabled(self.busy)
                            .on_click(cx.listener(|s, _, _, cx| s.load(Page::Models, true, cx))),
                    ),
                );
        }
        if self.data["selectedAvailable"] == false && !self.data["selected"].is_null() {
            panel = panel.child(note(
                "Automatic is in use until the selected image model is available again.",
            ));
        }
        panel
    }
}
