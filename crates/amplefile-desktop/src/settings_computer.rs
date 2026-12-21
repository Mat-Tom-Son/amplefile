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
    if !matches!(state, "requesting" | "active" | "stopping") {
        lines.push(if niri {
            "Sharing lets AmpleFile see the selected display and control its mouse and keyboard. Locking the screen or Stop Sharing ends access."
        } else {
            "Choose Allow interaction to enable clicks and typing."
        });
    }
    if active && (session["pointer"] != true || session["keyboard"] != true) {
        lines.push("Full control is off. Share again with Allow interaction.");
    }
    if let Some(scope) = session["owner"]["scope"].as_str() {
        lines.push(if scope == "management" {
            "AmpleFile Agent is using your screen."
        } else {
            "Worker is using your screen."
        });
    }
    match state {
        "requesting" => lines.push("Choose a screen in the Linux dialog."),
        "stopping" => lines.push("Stopping sharing…"),
        _ => (),
    }
    lines
}

fn computer_action_enabled(
    other_settings_busy: bool,
    pending: Option<ComputerControlAction>,
    session: &Value,
    action: ComputerControlAction,
) -> bool {
    if other_settings_busy
        || (matches!(action, ComputerControlAction::StopSharing) && session["state"] == "stopping")
    {
        return false;
    }
    match pending {
        None => true,
        Some(ComputerControlAction::StartSharing)
            if matches!(action, ComputerControlAction::StopSharing) =>
        {
            matches!(session["state"].as_str(), Some("requesting" | "active"))
        }
        _ => false,
    }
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
        let label = if cfg!(target_os = "macos") {
            "Check Permissions"
        } else {
            "Check Accessibility"
        };
        let mut actions = vec![(label.into(), ComputerControlAction::Check)];
        #[cfg(target_os = "macos")]
        if matches!(
            self.data["state"].as_str(),
            Some("setup_required" | "unknown")
        ) {
            actions.push((
                "Allow Computer Control…".into(),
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
        #[cfg(target_os = "macos")]
        if let Some(ax) = self.data["facts"]["accessibility"].as_bool() {
            return vec![
                if ax {
                    "Accessibility granted"
                } else {
                    "Accessibility needed for input and controls"
                },
                if self.data["facts"]["screenRecording"] == true {
                    "Screen Recording granted"
                } else {
                    "Screen Recording needed for screenshots"
                },
            ];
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
        if matches!(
            action,
            ComputerControlAction::StartSharing | ComputerControlAction::StopSharing
        ) {
            self.change_sharing(action, cx);
            return;
        }
        self.change(
            move |client| client.computer_control(action).map(|_| ()),
            cx,
        );
    }
    fn change_sharing(&mut self, action: ComputerControlAction, cx: &mut Context<Self>) {
        self.sharing_action = Some(action);
        self.error = None;
        // A cancelled Start reply may arrive after another Start. Only the
        // operation that owns the current page version can update it.
        self.version += 1;
        let version = self.version;
        self.observe_computer(version, cx);
        let state = self.state.clone();
        let work = cx
            .background_executor()
            .spawn(async move { HostClient::launch(&state)?.computer_control(action) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |settings, cx| {
                if settings.version != version {
                    return;
                }
                settings.version += 1;
                settings.observe_computer(settings.version, cx);
                settings.sharing_action = None;
                match result {
                    Ok(data) => settings.data = data,
                    Err(error) => settings.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn computer_action_disabled(&self, action: ComputerControlAction) -> bool {
        !computer_action_enabled(
            self.busy,
            self.sharing_action,
            &self.data["computerSession"],
            action,
        )
    }
    pub(super) fn computer(&self, cx: &Context<Self>) -> Div {
        let mut actions = row().flex_wrap().justify_end();
        let mut sharing_action = None;
        for (index, (label, action)) in self.computer_actions().into_iter().enumerate() {
            let sharing = matches!(
                action,
                ComputerControlAction::StartSharing | ComputerControlAction::StopSharing
            );
            let button = settings_action(("computer-control-action", index), label)
                .disabled(self.computer_action_disabled(action))
                .on_click(cx.listener(move |s, _, _, cx| s.computer_action(action, cx)));
            if sharing {
                sharing_action = Some(button.when(
                    matches!(action, ComputerControlAction::StartSharing),
                    Button::primary,
                ));
            } else {
                actions = actions.child(button);
            }
        }
        let heading = row()
            .justify_between()
            .child(
                Description::new("computer-title", Role::Status, self.computer_title())
                    .properties(|node| node.set_live(accesskit::Live::Polite))
                    .wrap(settings_heading(self.computer_title())),
            )
            .child(actions);
        let mut body = settings_card().p(SPACE_14).gap(SPACE_10).child(heading);
        if let Some(detail) = self.data["detail"].as_str() {
            body = body.child(semantics::text(
                "computer-detail",
                detail,
                note(detail.to_owned()),
            ));
        }
        for (index, line) in self.computer_sharing_lines().into_iter().enumerate() {
            body = body.child(semantics::text(
                ("computer-sharing", index),
                line,
                note(line),
            ));
        }
        if let Some(button) = sharing_action {
            body = body.child(row().child(button));
        }
        let session = &self.data["computerSession"];
        if self.error.is_none()
            && session["state"] == "error"
            && let Some(detail) = session["detail"].as_str()
        {
            body = body.child(
                crate::semantics::Description::new(
                    "screen-sharing-error",
                    accesskit::Role::Alert,
                    detail,
                )
                .wrap(
                    note(detail.to_owned())
                        .text_color(rgb(crate::appearance::theme::Color::DangerText)),
                ),
            );
        }
        body
    }
    pub(super) fn observe_computer(&self, version: u64, cx: &mut Context<Self>) {
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(delay) = this.read_with(cx, |settings, _| {
                    if matches!(
                        settings.sharing_action,
                        Some(ComputerControlAction::StartSharing)
                    ) {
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
                        if s.version == version && !s.busy && (s.read_failed || s.data != data) {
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
    fn stop_is_available_while_the_desktop_chooser_is_open() {
        let stop = ComputerControlAction::StopSharing;
        let opening = Some(ComputerControlAction::StartSharing);
        assert!(computer_action_enabled(
            false,
            opening,
            &serde_json::json!({"state":"requesting"}),
            stop
        ));
        assert!(!computer_action_enabled(
            false,
            opening,
            &serde_json::json!({"state":"idle"}),
            stop
        ));
        assert!(!computer_action_enabled(
            false,
            Some(stop),
            &serde_json::json!({"state":"requesting"}),
            stop
        ));
    }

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
