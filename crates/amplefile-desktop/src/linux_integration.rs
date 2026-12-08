use super::*;
use crate::appearance::theme::Color;
use amplefile_platform::linux_file_manager::{LinuxFileManager, Setting};
use gpui::Global;
pub struct Service(pub Result<LinuxFileManager, String>);
impl Global for Service {}
pub fn start(state: PathBuf, cx: &mut App) {
    let (tx, rx) = async_channel::unbounded();
    let init = cx.background_executor().spawn(async move {
        let launcher = match amplefile_platform::appimage::image_for_current_binary() {
            Some(image) => image,
            None => std::env::current_exe()?,
        };
        LinuxFileManager::open(&launcher, &state, move |targets| {
            let _ = tx.try_send(targets);
        })
    });
    cx.spawn(async move |cx| {
        let service = init.await.map_err(|e| e.to_string());
        let _ = cx.update(|cx| cx.set_global(Service(service)));
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Ok(targets) = rx.recv().await {
            if cx
                .update(|cx| crate::window_book::receive_targets(targets, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}
pub fn service(cx: &App) -> std::io::Result<LinuxFileManager> {
    cx.try_global::<Service>()
        .ok_or_else(|| std::io::Error::other("Desktop integration is starting."))?
        .0
        .clone()
        .map_err(std::io::Error::other)
}
pub(super) struct Row {
    pub setting: Setting,
    pub label: &'static str,
    pub key: &'static str,
    description: &'static str,
}

pub(super) const ROWS: [Row; 3] = [
    Row {
        setting: Setting::ShowFiles,
        label: "Preview File Reveal",
        key: "showFiles",
        description: "Apps that address this preview can ask it to show a file in its folder.",
    },
    Row {
        setting: Setting::OpenFolders,
        label: "Open Folders with This Preview",
        key: "openFolders",
        description: "Folders you open from the desktop and other apps open in this preview.",
    },
    Row {
        setting: Setting::FilePicker,
        label: "Choose Files in Other Apps",
        key: "filePicker",
        description: "Use AmpleFile for Open File, Select Folder, and Save As in apps that use the desktop picker.",
    },
];

impl Row {
    pub fn disabled(&self, data: &serde_json::Value) -> bool {
        match self.setting {
            Setting::ShowFiles => data["showFilesState"].as_str().is_some_and(|state| {
                state == "Elsewhere"
                    || (!data["showFiles"].as_bool().unwrap_or(false)
                        && state.starts_with("Unavailable"))
            }),
            Setting::OpenFolders => data["openFoldersAvailable"] == false,
            Setting::FilePicker => data["filePickerAvailable"] == false,
        }
    }

    fn warning(&self, data: &serde_json::Value) -> bool {
        self.disabled(data)
            || (matches!(self.setting, Setting::ShowFiles)
                && data["showFilesState"]
                    .as_str()
                    .is_some_and(|state| state == "Elsewhere" || state.starts_with("Unavailable")))
    }

    pub fn detail(&self, data: &serde_json::Value) -> Option<String> {
        match self.setting {
            Setting::ShowFiles => {
                let state = data["showFilesState"].as_str()?;
                Some(
                    match state {
                        "Ready" => "The preview service is answering.",
                        "Waiting for the current file manager to close" => {
                            "The preview service is waiting for its bus name."
                        }
                        "Elsewhere" => "The preview service belongs to another installation.",
                        "Off" => "Off.",
                        _ => "The preview service can’t answer right now.",
                    }
                    .into(),
                )
            }
            Setting::OpenFolders if self.disabled(data) => {
                Some(data["folderHandlerName"].as_str().map_or_else(
                    || "The preview’s folder-handler setting is unavailable.".into(),
                    |name| format!("Folders open with {name} now."),
                ))
            }
            Setting::OpenFolders if data[self.key] == true => {
                let previous = data["previousFolderHandlerName"]
                    .as_str()
                    .unwrap_or("your desktop's default");
                Some(format!(
                    "Turning this off gives folders back to {previous}."
                ))
            }
            Setting::OpenFolders => Some(data["folderHandlerName"].as_str().map_or_else(
                || "No app is set to open folders now.".into(),
                |name| format!("Folders open with {name} now."),
            )),
            Setting::FilePicker if self.disabled(data) => {
                Some("Another installation owns the preview picker entry.".into())
            }
            Setting::FilePicker if data["filePickerBehindRelease"] == true => {
                Some("The released AmpleFile has priority in the desktop picker.".into())
            }
            Setting::FilePicker => None,
        }
    }
}
#[derive(Default)]
pub(super) struct Feedback {
    pub error: Option<(usize, String)>,
    picker_changed: bool,
}

pub(super) fn change(
    settings: &mut crate::settings::Settings,
    index: usize,
    enabled: bool,
    cx: &mut Context<crate::settings::Settings>,
) {
    let Some(row) = ROWS.get(index) else { return };
    if settings.busy || row.disabled(&settings.data) {
        return;
    }
    let version = settings.version;
    let setting = row.setting;
    let manager = service(cx);
    let work = cx.background_executor().spawn(async move {
        let manager = match manager {
            Ok(manager) => manager,
            Err(error) => return (None, Some(error.to_string())),
        };
        match manager.set(setting, enabled) {
            Ok(status) => (Some(status), None),
            Err(error) => (manager.status().ok(), Some(error.to_string())),
        }
    });
    settings.busy = true;
    settings.notice = None;
    settings.file_manager_feedback.error = None;
    cx.spawn(async move |view, cx| {
        let (status, error) = work.await;
        let _ = view.update(cx, |s, cx| {
            if s.version != version {
                return;
            }
            s.busy = false;
            if let Some(status) = status.and_then(|status| serde_json::to_value(status).ok()) {
                s.data = status;
            }
            if let Some(error) = error {
                s.file_manager_feedback.error = Some((index, error));
            } else if matches!(setting, Setting::FilePicker) {
                s.file_manager_feedback.picker_changed = true;
            } else {
                let state = if enabled { "on" } else { "off" };
                s.notice = Some(format!("{}: {state}", ROWS[index].label));
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

pub fn render(
    settings: &crate::settings::Settings,
    cx: &Context<crate::settings::Settings>,
) -> gpui::Div {
    use gpui::div;
    use gpui_component::Disableable;
    if !settings.data.is_object() {
        return div().child(if settings.busy {
            "Checking File Manager settings…"
        } else {
            "File Manager settings are unavailable."
        });
    }
    let mut block = div()
        .flex()
        .flex_col()
        .gap_2()
        .child("Choose how other apps can use this preview.")
        .child(crate::settings::settings_heading("Other Apps"));
    let mut card = crate::settings::settings_card();
    for (index, row) in ROWS.iter().enumerate() {
        let label = row.label;
        let description = row.description;
        let enabled = settings.data[row.key] == true;
        let detail = row.detail(&settings.data).or_else(|| {
            (matches!(row.setting, Setting::FilePicker)
                && settings.file_manager_feedback.picker_changed)
                .then(|| "Your choice takes effect at your next sign-in.".into())
        });
        let accessible_description = detail.as_deref().unwrap_or(description).to_owned();
        let mut text = div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .w_0()
            .flex_1()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(label))
            .child(crate::settings::note(description));
        if let Some(d) = detail {
            let warning = row.warning(&settings.data);
            text = text.child(crate::settings::note(d).when(warning, |line| {
                line.text_color(crate::appearance::rgb(Color::DangerText))
            }));
        }
        if let Some((failed, error)) = &settings.file_manager_feedback.error
            && *failed == index
        {
            text = text.child(
                crate::semantics::Description::new(
                    ("file-manager-row-error", index),
                    accesskit::Role::Alert,
                    error.clone(),
                )
                .properties(|node| node.set_live(accesskit::Live::Assertive))
                .wrap(
                    crate::settings::note(error.clone())
                        .text_color(crate::appearance::rgb(Color::DangerText)),
                ),
            );
        }
        card = card.child(
            crate::semantics::Description::new(
                ("file-manager-row", index),
                accesskit::Role::Group,
                format!("{label} settings"),
            )
            .wrap(
                div()
                    .p_3()
                    .flex()
                    .gap_3()
                    .items_center()
                    .child(text)
                    .child(if enabled { "On" } else { "Off" })
                    .child(
                        crate::settings::settings_action(
                            ("desktop-setting", index),
                            if enabled { "Turn Off" } else { "Turn On" },
                        )
                        .w(px(120.))
                        .flex_shrink_0()
                        .disabled(settings.busy || row.disabled(&settings.data))
                        .accessible_as(accesskit::Role::Switch, label)
                        .accessible_properties(move |node| {
                            node.set_toggled(enabled.into());
                            node.set_description(accessible_description);
                        })
                        .on_click(
                            cx.listener(move |this, _, _, cx| change(this, index, !enabled, cx)),
                        ),
                    ),
            ),
        );
    }
    block = block.child(card);
    block
}
pub(super) fn observe(version: u64, cx: &mut Context<crate::settings::Settings>) {
    let Ok(manager) = service(cx) else { return };
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(10))
                .await;
            if !this
                .read_with(cx, |s, _| {
                    s.version == version && s.page == crate::settings::Page::FileManager
                })
                .unwrap_or(false)
            {
                break;
            }
            let worker = manager.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    worker
                        .status()
                        .and_then(|s| serde_json::to_value(s).map_err(std::io::Error::other))
                })
                .await;
            if let Ok(fresh) = result {
                let _ = this.update(cx, |s, cx| {
                    if s.version == version && !s.busy && (s.read_failed || s.data != fresh) {
                        if s.read_failed {
                            s.error = None;
                            s.read_failed = false;
                        }
                        s.data = fresh;
                        cx.notify()
                    }
                });
            }
        }
    })
    .detach();
}
