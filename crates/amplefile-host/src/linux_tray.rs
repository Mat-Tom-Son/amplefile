//! The Linux panel belongs to the Engine so it survives the last GPU window.
//! An activation asks the native single-instance UI to show the requested view.
use ksni::blocking::TrayMethods;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
};
struct Item {
    desktop: PathBuf,
    profile: PathBuf,
}
impl Item {
    fn open(&self, args: &[&str]) {
        let process = Command::new(&self.desktop)
            .args(args)
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &self.profile)
            .stdin(Stdio::null())
            .spawn();
        if let Ok(mut child) = process {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}
impl ksni::Tray for Item {
    fn id(&self) -> String {
        "amplefile-agent".into()
    }
    fn title(&self) -> String {
        "AmpleFile Agent".into()
    }
    fn icon_name(&self) -> String {
        "folder".into()
    }
    fn activate(&mut self, x: i32, y: i32) {
        self.open(&["--agent", &x.to_string(), &y.to_string()]);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "AmpleFile Agent".into(),
                activate: Box::new(|s: &mut Self| s.open(&["--agent"])),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "New Window".into(),
                activate: Box::new(|s: &mut Self| s.open(&["--new-window"])),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Quit AmpleFile".into(),
                activate: Box::new(|s: &mut Self| s.open(&["--quit"])),
                ..Default::default()
            }
            .into(),
        ]
    }
}
pub(super) fn start(root: &Path) -> Option<mpsc::Sender<()>> {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let desktop = std::env::current_exe()
        .ok()?
        .with_file_name("amplefile-desktop");
    if !desktop.is_file() {
        return None;
    }
    let item = Item {
        desktop,
        profile: root.to_owned(),
    };
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("AmpleFile status item".into())
        .spawn(move || {
            if let Ok(_item) = item.spawn() {
                let _ = rx.recv();
            }
        })
        .ok()?;
    Some(tx)
}
