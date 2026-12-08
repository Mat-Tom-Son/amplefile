use super::*;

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
        if self.data["facts"]["sessionType"] == "wayland"
            || std::env::var_os("WAYLAND_DISPLAY").is_some()
        {
            let session = &self.data["computerSession"];
            if session["capture"] == true
                || session["pointer"] == true
                || session["keyboard"] == true
                || session["state"] == "requesting"
            {
                actions.push(("Stop Sharing".into(), ComputerControlAction::StopSharing));
            } else {
                actions.push(("Share Screen…".into(), ComputerControlAction::StartSharing));
            }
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
    pub(super) fn computer_action(
        &mut self,
        action: ComputerControlAction,
        cx: &mut Context<Self>,
    ) {
        self.change(
            move |client| client.computer_control(action).map(|_| ()),
            cx,
        );
    }
    pub(super) fn computer(&self, cx: &Context<Self>) -> Div {
        let mut actions = row().flex_wrap().justify_end();
        for (index, (label, action)) in self.computer_actions().into_iter().enumerate() {
            actions = actions.child(
                settings_action(("computer-control-action", index), label)
                    .disabled(self.busy)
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
        if let Some(detail) = self.data["computerSession"]["detail"].as_str()
            && (self.data["computerSession"]["state"] != "off"
                || self.computer_title() != "Not Checked")
        {
            body = body.child(note(detail.to_owned()));
        }
        body
    }
    pub(super) fn observe_computer(&self, version: u64, cx: &mut Context<Self>) {
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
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
