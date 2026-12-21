use super::*;
impl Settings {
    pub(super) fn copy_skill(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.data["skillText"].as_str() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
            self.notice = Some("Skill copied".into());
            cx.notify();
        }
    }

    pub(super) fn command_line(&self, cx: &Context<Self>) -> Div {
        if !self.data.is_object() {
            return col().child(if self.busy {
                "Checking Command Line Setup…"
            } else {
                "Command Line setup is unavailable."
            });
        }
        let ui = crate::appearance::ui();
        let installed = self.data["installed"] == true;
        let command = self.data["command"]
            .as_str()
            .unwrap_or(amplefile_core::identity::CLI_COMMAND);
        let path = self.data["commandPath"].as_str().unwrap_or(command);
        let packaged = self.data["packagedCommand"].as_str();
        let skill_text = self.data["skillText"].as_str().unwrap_or_default();
        let mut terminal =
            SettingsRow::layout(ui, false).child(div().flex_1().child(command.to_owned()));
        if installed || self.data["legacyLink"].is_string() {
            terminal = terminal
                .child(note(if installed {
                    "Added"
                } else {
                    "Old Terminal Link"
                }))
                .child(
                    settings_action("remove-command", "Remove")
                        .accessible_as(Role::Button, "Remove Terminal Command")
                        .disabled(self.busy)
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.act(ManagementAct::RemoveCommandLine { target: None }, cx)
                        })),
                );
        } else if packaged.is_none() && self.data["binary"].is_string() {
            terminal = terminal.child(
                settings_action("install-command", "Add to Terminal")
                    .disabled(self.busy)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.act(ManagementAct::InstallCommandLine { targets: vec![] }, cx)
                    })),
            );
        }
        let mut panel = col().child(settings_heading("Terminal")).child(
            settings_card()
                .child(terminal)
                .child(note(if packaged.is_some() {
                    if cfg!(target_os = "macos") {
                        format!("{command} is already available in new Terminal windows through this app’s login shell entry.")
                    } else {
                        format!("Linux packages add {command} to Terminal automatically. AppImage users can use the bundled command. Worker shells already have it on PATH.")
                    }
                } else if installed {
                    "Open a new Terminal window to use it.".into()
                } else {
                    path.to_owned()
                }).px(SPACE_14).pb(SPACE_8)),
        );
        if installed && packaged.is_none() && self.data["onPath"] == false {
            panel = panel.child(note(format!(
                "If Terminal can’t find {command}, add ~/.local/bin to your PATH."
            )));
        }
        for key in ["shadowWarning", "setupMessage"] {
            if let Some(message) = self.data[key].as_str() {
                panel = panel.child(note(message.to_owned()));
            }
        }
        panel = panel.child(settings_heading("AI Agents"));
        let mut agents = settings_card();
        for (i, (id, label)) in [("claude", "Claude Code"), ("codex", "Codex")]
            .into_iter()
            .enumerate()
        {
            let skill = &self.data["skills"][id];
            let status = skill["installed"].as_str().unwrap_or("none");
            let mut line = SettingsRow::detail(ui, i > 0).child(div().flex_1().child(label));
            if matches!(status, "current" | "outdated") {
                line = line.child(
                    settings_action(("remove-skill", i), "Remove")
                        .accessible_as(Role::Button, format!("Remove {label} Skill"))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.act(
                                ManagementAct::RemoveCommandLine {
                                    target: Some(id.into()),
                                },
                                cx,
                            )
                        })),
                );
            }
            if status == "current" {
                line = line.child(note("Skill Added"));
            } else if status == "occupied" {
                line = line.child(note("The Skill location is occupied."));
            } else if skill["available"] == false {
                line = line.child(semantics::text(
                    ("agent-skill-status", i),
                    "Not Installed",
                    note("Not Installed"),
                ));
            } else if !skill_text.is_empty() {
                let action = if status == "outdated" {
                    "Update"
                } else {
                    "Add"
                };
                line = line.child(
                    settings_action(
                        ("install-skill", i),
                        if status == "outdated" {
                            "Update Skill"
                        } else {
                            "Add Skill"
                        },
                    )
                    .accessible_as(Role::Button, format!("{action} {label} Skill"))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.act(
                            ManagementAct::InstallCommandLine {
                                targets: vec![id.into()],
                            },
                            cx,
                        )
                    })),
                );
            }
            agents = agents.child(line);
        }
        agents = agents
            .child(
                SettingsRow::layout(ui, true)
                    .child(div().flex_1().child("Any Other Agent"))
                    .child(
                        settings_action(
                            "show-outside-skill",
                            if self.show_outside_skill {
                                "Hide Skill"
                            } else {
                                "Show Skill"
                            },
                        )
                        .disabled(skill_text.is_empty())
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.show_outside_skill = !s.show_outside_skill;
                            cx.notify()
                        })),
                    )
                    .child(
                        settings_action("copy-outside-skill", "Copy Skill")
                            .disabled(skill_text.is_empty())
                            .on_click(cx.listener(|s, _, _, cx| s.copy_skill(cx))),
                    ),
            )
            .child(
                note("Copy the skill into the agent’s skills folder or instructions.")
                    .px(SPACE_14)
                    .pb(SPACE_8),
            );
        panel = panel.child(agents);
        if self.show_outside_skill {
            panel = panel.child(
                crate::semantics::Description::new(
                    "outside-skill-text",
                    accesskit::Role::Document,
                    "The skill file",
                )
                .properties(|node| node.set_description(skill_text.to_owned()))
                .wrap(div().p(SPACE_8).child(skill_text.to_owned())),
            );
        }
        panel
    }
}
