use super::*;
use crate::appearance::theme::Color;
use amplefile_desktop::ui::tokens::{SETTINGS_COMMAND_WIDTH, SPACE_4, SPACE_8, SPACE_12};
use amplefile_platform::linux_file_manager::{
    LinuxFileManager, Setting, ShowFiles, ShowFilesState,
};
use gpui::Global;
use serde::Deserialize as _;
pub struct Service(pub Result<LinuxFileManager, String>);
impl Global for Service {}
pub fn start(state: PathBuf, cx: &mut App) {
    let (open, targets) = async_channel::bounded(16);
    let init = cx.background_executor().spawn(async move {
        let launcher = match amplefile_platform::appimage::image_for_current_binary() {
            Some(image) => image,
            None if amplefile_core::rpm_installation::running().is_some() => {
                PathBuf::from(amplefile_core::identity::INSTALLED_DESKTOP)
            }
            None => std::env::current_exe()?,
        };
        let open_files = std::sync::Arc::new(move |targets| {
            let _ = open.try_send(targets);
        });
        LinuxFileManager::open_with_file_manager(&launcher, &state, Some(open_files))
    });
    cx.spawn(async move |cx| {
        let service = init.await.map_err(|e| e.to_string());
        let _ = cx.update(|cx| cx.set_global(Service(service)));
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Ok(targets) = targets.recv().await {
            if cx
                .update(|cx| window_book::receive_targets(targets, cx))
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

pub(super) const ROWS: [Row; 2] = [
    Row {
        setting: Setting::OpenFolders,
        label: if amplefile_core::identity::RELEASED_LINUX {
            "Open Folders with AmpleFile"
        } else {
            "Open Folders with This Preview"
        },
        key: "openFolders",
        description: if amplefile_core::identity::RELEASED_LINUX {
            "Folders you open from the desktop and other apps open in AmpleFile."
        } else {
            "Folders you open from the desktop and other apps open in this preview."
        },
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
            Setting::OpenFolders => data["openFoldersAvailable"] == false,
            Setting::FilePicker => data["filePickerAvailable"] == false,
            Setting::ShowFiles => false,
        }
    }

    pub fn detail(&self, data: &serde_json::Value) -> Option<String> {
        match self.setting {
            Setting::OpenFolders if self.disabled(data) => {
                let reason = "This desktop doesn't let AmpleFile change how folders open.";
                Some(data["folderHandlerName"].as_str().map_or_else(
                    || reason.into(),
                    |name| format!("{reason} Folders open with {name} now."),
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
                Some("Another installation owns the AmpleFile picker entry.".into())
            }
            Setting::FilePicker if data["filePickerBehindRelease"] == true => {
                Some("The released AmpleFile has priority in the desktop picker.".into())
            }
            Setting::FilePicker | Setting::ShowFiles => None,
        }
    }
}

const SHOW_FILES_INDEX: usize = ROWS.len();

fn show_files_row(
    status: Option<ShowFiles>,
    error: Option<&str>,
    busy: bool,
    cx: &Context<crate::settings::Settings>,
) -> impl IntoElement {
    use ShowFilesState::*;
    use gpui_component::Disableable;
    const LABEL: &str = "Show Files from Other Apps";
    const DESCRIPTION: &str = "When an app, such as your browser's downloads list, asks to show a file in its folder, AmpleFile opens the folder with the file selected, starting if it isn't running.";
    let view = status.map(|status| {
        let other = status.replaced.or(status.custom).or(status.system);
        let checked = !matches!(&status.state, Off | Elsewhere(_));
        let warning = matches!(&status.state, Unavailable | Elsewhere(_));
        let detail = match status.state {
            Off => other.map_or_else(|| "Off.".into(), |name| format!("Off: {name} shows them.")),
            Answering => {
                let give_back = other.map_or_else(String::new, |name| {
                    format!(" Turning this off gives them back to {name}.")
                });
                format!("AmpleFile is answering.{give_back}")
            }
            Starting => "AmpleFile is getting ready to answer.".into(),
            Waiting(owner) => {
                let owner = owner.as_deref().unwrap_or("Another file manager");
                format!("{owner} is answering for now. AmpleFile takes over when it closes.")
            }
            Elsewhere(path) => {
                let action = if amplefile_core::identity::RELEASED_LINUX {
                    " Turn this on to use this copy."
                } else {
                    ""
                };
                format!(
                    "Set up for another copy of AmpleFile ({}).{action}",
                    path.display()
                )
            }
            Unavailable => "AmpleFile can't answer right now.".into(),
        };
        (detail, warning, checked)
    });
    let release_note = "Change this setting in the released AmpleFile.";
    let state = match &view {
        Some((_, _, true)) => "On",
        Some((_, _, false)) => "Off",
        None => "Checking",
    };
    let toggle = view
        .as_ref()
        .and_then(|(_, _, checked)| amplefile_core::identity::RELEASED_LINUX.then_some(!checked));
    crate::semantics::Description::new("show-files-settings", accesskit::Role::Group, LABEL).wrap(
        gpui::div()
            .p(SPACE_12)
            .flex()
            .gap(SPACE_12)
            .items_center()
            .child(
                gpui::div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_4)
                    .min_w_0()
                    .flex_1()
                    .child(
                        gpui::div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(LABEL),
                    )
                    .child(crate::semantics::text(
                        "show-files-description",
                        DESCRIPTION,
                        crate::settings::note(DESCRIPTION),
                    ))
                    .when_some(view, |row, (detail, warning, _)| {
                        row.child(
                            crate::semantics::Description::new(
                                "show-files-detail",
                                accesskit::Role::Status,
                                detail.clone(),
                            )
                            .properties(|node| node.set_live(accesskit::Live::Polite))
                            .wrap(
                                crate::settings::note(detail).when(warning, |line| {
                                    line.text_color(crate::appearance::rgb(Color::DangerText))
                                }),
                            ),
                        )
                    })
                    .when_some(error, |row, error| {
                        row.child(
                            crate::semantics::Description::new(
                                "show-files-error",
                                accesskit::Role::Alert,
                                error.to_owned(),
                            )
                            .properties(|node| node.set_live(accesskit::Live::Assertive))
                            .wrap(
                                crate::settings::note(error.to_owned())
                                    .text_color(crate::appearance::rgb(Color::DangerText)),
                            ),
                        )
                    })
                    .when(!amplefile_core::identity::RELEASED_LINUX, |row| {
                        row.child(crate::semantics::text(
                            "show-files-release-note",
                            release_note,
                            crate::settings::note(release_note),
                        ))
                    }),
            )
            .child(crate::semantics::text(
                "show-files-state",
                state,
                gpui::div().child(state),
            ))
            .when_some(toggle, |row, enabled| {
                row.child(
                    crate::settings::settings_action(
                        "toggle-show-files",
                        if enabled { "Turn On" } else { "Turn Off" },
                    )
                    .w(SETTINGS_COMMAND_WIDTH)
                    .flex_shrink_0()
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |s, _, _, cx| change(s, SHOW_FILES_INDEX, enabled, cx)),
                    ),
                )
            }),
    )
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
    let row = ROWS.get(index);
    if settings.busy || row.is_some_and(|row| row.disabled(&settings.data)) {
        return;
    }
    let version = settings.version;
    let setting = match row {
        Some(row) => row.setting,
        None if index == SHOW_FILES_INDEX => Setting::ShowFiles,
        None => return,
    };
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
            } else if let Some(row) = ROWS.get(index) {
                let state = if enabled { "on" } else { "off" };
                s.notice = Some(format!("{}: {state}", row.label));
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
    let known = settings.data.is_object();
    let mut block = div()
        .flex()
        .flex_col()
        .gap(SPACE_8)
        .child(if amplefile_core::identity::RELEASED_LINUX {
            "Choose how other apps can use AmpleFile."
        } else {
            "Choose how other apps can use this preview."
        })
        .child(crate::settings::settings_heading("Other Apps"));
    let show_files = settings
        .data
        .get("showFiles")
        .and_then(|status| ShowFiles::deserialize(status).ok());
    let read_error = if settings.read_failed {
        settings.error.as_deref()
    } else if known && show_files.is_none() {
        Some("AmpleFile couldn't read the file manager settings.")
    } else {
        None
    };
    let show_files_error = settings
        .file_manager_feedback
        .error
        .as_ref()
        .filter(|(index, _)| *index == SHOW_FILES_INDEX)
        .map(|(_, error)| error.as_str())
        .or(read_error);
    let mut card = crate::settings::settings_card().child(show_files_row(
        show_files,
        show_files_error,
        settings.busy,
        cx,
    ));
    for (index, row) in ROWS.iter().enumerate() {
        let label = row.label;
        let description = row.description;
        let enabled = settings.data[row.key] == true;
        let state = if !known {
            "Checking"
        } else if enabled {
            "On"
        } else {
            "Off"
        };
        let detail = known
            .then(|| row.detail(&settings.data))
            .flatten()
            .or_else(|| {
                (matches!(row.setting, Setting::FilePicker)
                    && settings.file_manager_feedback.picker_changed)
                    .then(|| "Your choice takes effect at your next sign-in.".into())
            });
        let mut text = div()
            .flex()
            .flex_col()
            .gap(SPACE_4)
            .min_w_0()
            .w(gpui::Pixels::ZERO)
            .flex_1()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(label))
            .child(crate::settings::note(description));
        if let Some(d) = detail {
            let warning = row.disabled(&settings.data);
            text = text.child(crate::semantics::text(
                ("file-manager-detail", index),
                d.clone(),
                crate::settings::note(d).when(warning, |line| {
                    line.text_color(crate::appearance::rgb(Color::DangerText))
                }),
            ));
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
        card =
            card.child(
                crate::semantics::Description::new(
                    ("file-manager-row", index),
                    accesskit::Role::Group,
                    format!("{label} settings"),
                )
                .wrap(
                    div()
                        .p(SPACE_12)
                        .flex()
                        .gap(SPACE_12)
                        .items_center()
                        .child(text)
                        .child(crate::semantics::text(
                            ("file-manager-state", index),
                            state,
                            div().child(state),
                        ))
                        .when(known, |row_view| {
                            row_view.child(
                                crate::settings::settings_action(
                                    ("desktop-setting", index),
                                    if enabled { "Turn Off" } else { "Turn On" },
                                )
                                .w(SETTINGS_COMMAND_WIDTH)
                                .flex_shrink_0()
                                .disabled(settings.busy || row.disabled(&settings.data))
                                .accessible_as(accesskit::Role::Switch, label)
                                .accessible_properties(move |node| {
                                    node.set_toggled(enabled.into());
                                    node.set_description(description);
                                })
                                .on_click(cx.listener(
                                    move |this, _, _, cx| change(this, index, !enabled, cx),
                                )),
                            )
                        }),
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
            let _ = this.update(cx, |s, cx| {
                if s.version != version || s.busy {
                    return;
                }
                match result {
                    Ok(fresh) if s.read_failed || s.data != fresh => {
                        if s.read_failed {
                            s.error = None;
                            s.read_failed = false;
                        }
                        s.data = fresh;
                        cx.notify()
                    }
                    Err(error) => {
                        let error = error.to_string();
                        if !s.read_failed || s.error.as_deref() != Some(&error) {
                            s.read_failed = true;
                            s.error = Some(error);
                            cx.notify();
                        }
                    }
                    Ok(_) => {}
                }
            });
        }
    })
    .detach();
}
