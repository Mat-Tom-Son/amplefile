use super::*;
use amplefile_platform::linux_file_manager::{LinuxFileManager, OpenTarget, Setting};
use gpui::Global;
pub struct Service(pub Result<LinuxFileManager, String>);
impl Global for Service {}
pub fn start(state: PathBuf, cx: &mut App) {
    let (tx, rx) = async_channel::unbounded();
    let init = cx.background_executor().spawn(async move {
        LinuxFileManager::open(&std::env::current_exe()?, &state, move |targets| {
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
        label: "Show Files from Other Apps",
        key: "showFiles",
        description: "When another app asks to show a file, open its folder in AmpleFile with the file selected.",
    },
    Row {
        setting: Setting::OpenFolders,
        label: "Open Folders with AmpleFile",
        key: "openFolders",
        description: "Folders you open from the desktop and other apps open in AmpleFile.",
    },
    Row {
        setting: Setting::FilePicker,
        label: "Choose Files in Other Apps",
        key: "filePicker",
        description: "Use AmpleFile for Open File, Select Folder, and Save As in apps that use the desktop picker.",
    },
];

impl Row {
    pub fn detail(&self, data: &serde_json::Value) -> Option<String> {
        match self.setting {
            Setting::ShowFiles => {
                data["showFilesState"]
                    .as_str()
                    .filter(|s| *s != "Off")
                    .map(|s| {
                        if s == "Ready" {
                            "AmpleFile is answering.".into()
                        } else {
                            s.into()
                        }
                    })
            }
            Setting::OpenFolders if data[self.key] == true => {
                let previous = data["previousFolderHandlerName"]
                    .as_str()
                    .unwrap_or("your desktop’s default");
                Some(format!(
                    "Turning this off gives folders back to {previous}."
                ))
            }
            Setting::OpenFolders => Some(
                data["folderHandlerName"]
                    .as_str()
                    .map(|name| format!("Folders open with {name} now."))
                    .unwrap_or_else(|| {
                        if data["folderHandler"].is_string() {
                            "The desktop’s folder handler could not be identified.".into()
                        } else {
                            "No app is set to open folders now.".into()
                        }
                    }),
            ),
            Setting::FilePicker => Some("Changes take effect at your next sign-in.".into()),
        }
    }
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
    let mut block=div().flex().flex_col().gap_2()
        .child("Let other apps use AmpleFile as your file manager. Each choice changes only your own settings and turns off here.")
        .child(crate::settings::settings_heading("Other Apps"));
    let mut card = crate::settings::settings_card();
    for (index, row) in ROWS.iter().enumerate() {
        let label = row.label;
        let setting = row.setting;
        let description = row.description;
        let enabled = settings.data[row.key] == true;
        let detail = row.detail(&settings.data);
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
            text = text.child(crate::settings::note(d));
        }
        card = card.child(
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
                    .disabled(settings.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let manager = service(cx);
                        this.change(move |_| manager?.set(setting, !enabled).map(|_| ()), cx)
                    })),
                ),
        );
    }
    block = block.child(card);
    block
}
pub(super) fn observe(
    settings: &crate::settings::Settings,
    version: u64,
    cx: &mut Context<crate::settings::Settings>,
) {
    if settings.data.is_object() {
        return;
    }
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
pub(super) fn reveal(
    target: OpenTarget,
    tabs: &mut crate::tabs::FileTabs,
    w: &mut Window,
    cx: &mut Context<crate::tabs::FileTabs>,
) {
    tabs.handed_target(target.folder, target.selected, w, cx)
}
