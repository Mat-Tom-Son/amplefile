use super::*;

#[cfg(target_os = "linux")]
fn niri() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| {
        desktops
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("niri"))
    })
}

#[cfg(target_os = "linux")]
fn sharing_lines(session: &Value, state: &str, niri: bool) -> Vec<&'static str> {
    let active = state == "active";
    let mut lines = vec![if active {
        "Shared with all Chats and the AmpleFile Agent."
    } else {
        "Share your screen with a Chat."
    }];
    match state {
        "requesting" => lines.push("Choose a screen in the Linux dialog."),
        "stopping" => lines.push("Stopping sharing…"),
        "active" => {
            if session["pointer"] != true || session["keyboard"] != true {
                lines.push("Full control is off. Share again with Allow interaction.");
            }
        }
        _ if niri => lines.push("Sharing lets AmpleFile see the selected display and control its mouse and keyboard. Locking the screen or Stop Sharing ends access."),
        _ => lines.push("Choose Allow interaction to enable clicks and typing."),
    }
    if let Some(scope) = session["owner"]["scope"].as_str() {
        lines.push(if scope == "management" {
            "AmpleFile Agent is using your screen."
        } else {
            "Worker is using your screen."
        });
    }
    lines
}

impl Settings {
    pub(super) fn computer_title(&self) -> &'static str {
        match self.data["state"].as_str() {
            Some("ready") => "Ready",
            Some("setup_required") => "Setup Needed",
            Some("unavailable") => "Unavailable",
            Some("last_check_passed") => "Last Check Passed",
            _ => "Not Checked",
        }
    }
    pub(super) fn computer_actions(&self) -> Vec<(String, ComputerControlAction)> {
        let mut actions = vec![("Check Accessibility".into(), ComputerControlAction::Check)];
        #[cfg(target_os = "macos")]
        if self.data["state"] == "setup_required" && self.data["facts"]["accessibility"] != true {
            actions.push((
                "Allow Accessibility…".into(),
                ComputerControlAction::RequestPermissions,
            ));
        }
        #[cfg(target_os = "linux")]
        if self.wayland_sharing() {
            let state = self.sharing_state();
            actions.push(if matches!(state, "active" | "requesting" | "stopping") {
                ("Stop sharing".into(), ComputerControlAction::StopSharing)
            } else {
                (
                    if niri() {
                        "Share and Allow Control"
                    } else {
                        "Share desktop"
                    }
                    .into(),
                    ComputerControlAction::StartSharing,
                )
            });
        }
        for turn in self.data["activeTurns"].as_array().into_iter().flatten() {
            if let (Some(key), Some(name)) = (turn["taskId"].as_str(), turn["name"].as_str())
                && let Ok(task) = key.parse()
            {
                actions.push((
                    format!("Take Over · {name}"),
                    ComputerControlAction::TakeOver { task },
                ));
            }
        }
        actions
    }
    #[cfg(target_os = "linux")]
    fn wayland_sharing(&self) -> bool {
        self.data["facts"]["sessionType"] == "wayland"
            || std::env::var_os("WAYLAND_DISPLAY").is_some()
    }

    #[cfg(target_os = "linux")]
    fn sharing_state(&self) -> &str {
        match self.sharing_action {
            Some(ComputerControlAction::StartSharing) => "requesting",
            Some(ComputerControlAction::StopSharing) => "stopping",
            _ => self.data["computerSession"]["state"]
                .as_str()
                .unwrap_or("idle"),
        }
    }

    pub(super) fn computer_sharing_lines(&self) -> Vec<&'static str> {
        #[cfg(target_os = "linux")]
        if self.wayland_sharing() {
            return sharing_lines(&self.data["computerSession"], self.sharing_state(), niri());
        }
        Vec::new()
    }

    pub(super) fn computer_action(
        &mut self,
        action: ComputerControlAction,
        cx: &mut Context<Self>,
    ) {
        if self.computer_action_disabled(action) {
            return;
        }
        if self.busy || matches!(action, ComputerControlAction::StartSharing) {
            // Stop can supersede a portal request. Its reply owns the page,
            // even if the cancelled Start returns later.
            self.version += 1;
            self.busy = false;
            self.observe_computer(self.version, cx);
        }
        self.sharing_action = Some(action);
        self.change(
            move |client| client.computer_control(action).map(|_| ()),
            cx,
        );
    }
    pub(super) fn computer_action_disabled(&self, action: ComputerControlAction) -> bool {
        self.busy
            && !(matches!(action, ComputerControlAction::StopSharing)
                && matches!(
                    self.sharing_action,
                    Some(ComputerControlAction::StartSharing)
                )
                && matches!(
                    self.data["computerSession"]["state"].as_str(),
                    Some("requesting" | "active")
                ))
    }
    pub(super) fn computer(&self, cx: &Context<Self>) -> Div {
        let mut actions = row().flex_wrap().justify_end();
        for (index, (label, action)) in self.computer_actions().into_iter().enumerate() {
            actions = actions.child(
                settings_action(("computer-control-action", index), label)
                    .disabled(self.computer_action_disabled(action))
                    .on_click(cx.listener(move |s, _, _, cx| s.computer_action(action, cx))),
            );
        }
        let heading = row()
            .justify_between()
            .child(settings_heading(self.computer_title()))
            .child(actions);
        let mut body = settings_card().p(px(14.)).gap(px(8.)).child(heading);
        if self.computer_title() == "Not Checked" && cfg!(target_os = "linux") {
            body = body.child(note("Check Linux accessibility in this desktop session."));
        } else if let Some(detail) = self.data["detail"].as_str() {
            body = body.child(note(detail.to_owned()));
        }
        for line in self.computer_sharing_lines() {
            body = body.child(note(line));
        }
        body
    }
    pub(super) fn observe_computer(&self, version: u64, cx: &mut Context<Self>) {
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(delay) = this.read_with(cx, |s, _| {
                    if matches!(s.sharing_action, Some(ComputerControlAction::StartSharing)) {
                        std::time::Duration::from_millis(500)
                    } else {
                        std::time::Duration::from_secs(2)
                    }
                }) else {
                    break;
                };
                cx.background_executor().timer(delay).await;
                if !this
                    .read_with(cx, |s, _| {
                        s.version == version && s.page == Page::ComputerControl
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                let path = state.clone();
                let update = cx
                    .background_executor()
                    .spawn(async move {
                        HostClient::connect(&path)?.computer_control(ComputerControlAction::Status)
                    })
                    .await;
                if let Ok(data) = update {
                    let _ = this.update(cx, |s, cx| {
                        let starting =
                            matches!(s.sharing_action, Some(ComputerControlAction::StartSharing));
                        if s.version == version
                            && (!s.busy || starting)
                            && (s.read_failed || s.data != data)
                        {
                            if s.read_failed {
                                s.error = None;
                                s.read_failed = false;
                            }
                            s.data = data;
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn screen_sharing_guidance_uses_the_actual_permissions_and_owner() {
        let session =
            serde_json::json!({"pointer":true, "keyboard":false, "owner":{"scope":"management"}});
        assert_eq!(
            sharing_lines(&session, "active", false),
            [
                "Shared with all Chats and the AmpleFile Agent.",
                "Full control is off. Share again with Allow interaction.",
                "AmpleFile Agent is using your screen.",
            ]
        );
        for (state, line) in [
            ("requesting", "Choose a screen in the Linux dialog."),
            ("stopping", "Stopping sharing…"),
            (
                "idle",
                "Choose Allow interaction to enable clicks and typing.",
            ),
        ] {
            assert_eq!(
                sharing_lines(&Value::Null, state, false),
                ["Share your screen with a Chat.", line]
            );
        }
        assert!(sharing_lines(&Value::Null, "idle", true)[1].contains("Locking the screen"));
    }
}
