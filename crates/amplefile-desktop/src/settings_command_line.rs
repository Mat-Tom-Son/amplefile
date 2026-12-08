use super::*;
impl Settings {
    pub(super) fn command_line(&self, cx: &Context<Self>) -> Div {
        if !self.data.is_object() {
            return col().child(if self.busy {
                "Checking Command Line Setup…"
            } else {
                "Command Line setup is unavailable."
            });
        }
        let installed = self.data["installed"] == true;
        let path = self.data["commandPath"].as_str().unwrap_or("amplefile");
        let packaged = self.data["packagedCommand"].as_str();
        let mut terminal = row().child(
            div().flex_1().child(
                packaged
                    .and_then(|p| Path::new(p).file_name()?.to_str())
                    .unwrap_or("amplefile")
                    .to_owned(),
            ),
        );
        if installed {
            terminal = terminal.child(note("Added")).child(
                settings_action("remove-command", "Remove")
                    .disabled(self.busy)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.act(ManagementAct::RemoveCommandLine { target: None }, cx)
                    })),
            );
        } else if packaged.is_none() {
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
                .p_3()
                .child(terminal)
                .child(note(if let Some(p) = packaged {
                    format!("This Linux package installs {p} for Terminal.")
                } else {
                    path.to_owned()
                })),
        );
        if installed && self.data["onPath"] == false {
            panel = panel.child(note(
                "Add the command’s directory to your PATH to use amplefile in Terminal.",
            ));
        }
        panel = panel.child(settings_heading("AI Agents"));
        let mut agents = settings_card().p_3().gap_2();
        for (i, (id, label)) in [("claude", "Claude Code"), ("codex", "Codex")]
            .into_iter()
            .enumerate()
        {
            let skill = &self.data["skills"][id];
            let status = skill["installed"].as_str().unwrap_or("none");
            let mut line = row().child(div().flex_1().child(label));
            if status == "current" {
                line = line.child(note("Skill Added")).child(
                    settings_action(("remove-skill", i), "Remove")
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
            } else if status == "occupied" {
                line = line.child(note("The Skill location is occupied."));
            } else {
                line = line.child(
                    settings_action(
                        ("install-skill", i),
                        if status == "outdated" {
                            "Update Skill"
                        } else {
                            "Add Skill"
                        },
                    )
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
                row()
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
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.show_outside_skill = !s.show_outside_skill;
                            cx.notify()
                        })),
                    )
                    .child(
                        settings_action("copy-outside-skill", "Copy Skill").on_click(|_, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                amplefile_host::OUTSIDE_AGENT_SKILL.into(),
                            ))
                        }),
                    ),
            )
            .child(note(
                "Copy the Skill into the agent’s skills folder or instructions.",
            ));
        panel = panel.child(agents);
        if self.show_outside_skill {
            panel = panel.child(div().p_2().child(amplefile_host::OUTSIDE_AGENT_SKILL));
        }
        panel
    }
}
