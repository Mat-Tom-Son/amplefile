use super::*;
use amplefile_platform::linux_file_manager::{LinuxFileManager, OpenTarget, Setting};
use gpui::Global;
use gpui_component::button::Button;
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
pub fn render(
    settings: &crate::settings::Settings,
    cx: &Context<crate::settings::Settings>,
) -> gpui::Div {
    use gpui::{div, rgb};
    let mut block = div().flex().flex_col().gap(px(12.));
    for (index, (label, setting, key)) in [
        (
            "Show Files from Other Apps",
            Setting::ShowFiles,
            "showFiles",
        ),
        (
            "Open Folders with AmpleFile",
            Setting::OpenFolders,
            "openFolders",
        ),
        (
            "Use AmpleFile as the File Picker",
            Setting::FilePicker,
            "filePicker",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let enabled = settings.data[key].as_bool().unwrap_or(false);
        block = block.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(label)
                .child(
                    Button::new(("desktop-setting", index))
                        .label(if enabled { "On" } else { "Off" })
                        .when(enabled, |b| b.bg(rgb(0x365b82)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let manager = service(cx);
                            this.change(move |_| manager?.set(setting, !enabled).map(|_| ()), cx)
                        })),
                ),
        );
    }
    if let Some(handler) = settings.data["folderHandler"].as_str() {
        block = block.child(format!("Folder handler · {handler}"));
    }
    if let Some(state) = settings.data["showFilesState"].as_str() {
        block = block.child(format!("Show Files · {state}"));
    }
    block
}
pub(super) fn reveal(
    target: OpenTarget,
    tabs: &mut crate::tabs::FileTabs,
    w: &mut Window,
    cx: &mut Context<crate::tabs::FileTabs>,
) {
    tabs.handed_target(target.folder, target.selected, w, cx)
}
