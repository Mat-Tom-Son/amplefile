//! Keep the selected file pinned while the person chooses an application.
use super::{FileManager, OperationNotice};
use crate::menus::PopupMenuItem;
use block2::RcBlock;
use gpui::WeakEntity;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseCancel, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_uniform_type_identifiers::UTTypeApplicationBundle;
use std::{io, path::PathBuf};

pub(super) fn item(view: WeakEntity<FileManager>, target: PathBuf) -> PopupMenuItem {
    PopupMenuItem::new("Open With…").on_click(move |_, _, cx| {
        let Some(view) = view.upgrade() else { return };
        view.update(cx, |_, cx| {
            let path = target.clone();
            let pin = cx
                .background_executor()
                .spawn(async move { amplefile_platform::open_with::Document::open(&path) });
            cx.spawn(async move |view, cx| {
                let result = async {
                    let file = pin.await?;
                    if view.upgrade().is_none() {
                        return Ok(());
                    }
                    let Some(app) = choose_app().await? else {
                        return Ok(());
                    };
                    if view.upgrade().is_none() {
                        return Ok(());
                    }
                    cx.background_executor()
                        .spawn(async move { file.open_with(&app) })
                        .await
                }
                .await;
                if let Err(error) = result {
                    let _ = view.update(cx, |this, cx| {
                        this.chrome.operation_notice =
                            Some(OperationNotice::Error(error.to_string()));
                        cx.notify();
                    });
                }
            })
            .detach();
        });
    })
}

async fn choose_app() -> io::Result<Option<PathBuf>> {
    let main = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("Open With needs the main window."))?;
    let panel = NSOpenPanel::openPanel(main);
    panel.setTitle(Some(&NSString::from_str("Choose an App")));
    panel.setPrompt(Some(&NSString::from_str("Open")));
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(false);
    panel.setTreatsFilePackagesAsDirectories(false);
    panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(
        "/Applications",
    ))));
    // SAFETY: UniformTypeIdentifiers exports this immutable type on every supported Mac.
    panel.setAllowedContentTypes(&NSArray::from_slice(&[unsafe { UTTypeApplicationBundle }]));

    let (sender, receiver) = async_channel::bounded(1);
    panel.beginWithCompletionHandler(&RcBlock::new(move |response| {
        let _ = sender.try_send(response);
    }));
    match receiver.recv().await.ok() {
        Some(result) if result == NSModalResponseCancel => Ok(None),
        Some(result) if result == NSModalResponseOK => panel
            .URL()
            .and_then(|app| app.to_file_path())
            .map(Some)
            .ok_or_else(|| io::Error::other("Choose a local application.")),
        _ => Err(io::Error::other("Could not open the application picker.")),
    }
}
