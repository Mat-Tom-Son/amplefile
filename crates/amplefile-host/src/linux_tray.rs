//! The Linux panel belongs to the Engine so it survives the last GPU window.
use ksni::blocking::TrayMethods;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
};

struct Item {
    desktop: PathBuf,
    profile: PathBuf,
    icon: Vec<ksni::Icon>,
    active: usize,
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
        "AmpleFile".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: match self.active {
                0 => "AmpleFile".into(),
                1 => "AmpleFile — working on a task".into(),
                count => format!("AmpleFile — working on {count} tasks"),
            },
            ..Default::default()
        }
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.open(&[]);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "AmpleFile Agent".into(),
                activate: Box::new(|s: &mut Self| s.open(&["--agent", "0", "0"])),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Open AmpleFile".into(),
                activate: Box::new(|s: &mut Self| s.open(&[])),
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

fn icon() -> Vec<ksni::Icon> {
    [
        include_bytes!("../../../desktop/assets/brand/AmpleFile.iconset/icon_16x16.png").as_slice(),
        include_bytes!("../../../desktop/assets/brand/AmpleFile.iconset/icon_32x32.png").as_slice(),
    ]
    .into_iter()
    .filter_map(|bytes| {
        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .ok()?
            .into_rgba8();
        let (width, height) = image.dimensions();
        let mut data = image.into_raw();
        for pixel in data.chunks_exact_mut(4) {
            pixel.rotate_right(1);
        }
        Some(ksni::Icon {
            width: width as i32,
            height: height as i32,
            data,
        })
    })
    .collect()
}

pub(super) struct Session {
    turns: mpsc::Sender<Option<usize>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.turns.send(None);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) fn start(root: &Path, engine: &amplefile_engine::Engine) -> Option<Session> {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let tray = start_tray(root);
    let (turns, updates) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("AmpleFile turn activity".into())
        .spawn(move || {
            let mut inhibitor = None;
            let mut was_running = false;
            while let Ok(Some(count)) = updates.recv() {
                if let Some(tray) = &tray {
                    let _ = tray.send(count);
                }
                if count == 0 {
                    inhibitor = None;
                } else if !was_running {
                    inhibitor = amplefile_platform::linux_power::inhibit_idle_sleep().ok();
                }
                was_running = count > 0;
            }
            drop(inhibitor);
        })
        .ok()?;
    engine.observe_running_turn_count(turns.clone());
    Some(Session {
        turns,
        worker: Some(worker),
    })
}

fn start_tray(root: &Path) -> Option<mpsc::Sender<usize>> {
    let executable = std::env::current_exe().ok()?;
    let desktop = amplefile_platform::appimage::image_for_current_binary()
        .unwrap_or_else(|| executable.with_file_name("amplefile-desktop"));
    if !desktop.is_file() {
        return None;
    }
    let item = Item {
        desktop,
        profile: root.to_owned(),
        icon: icon(),
        active: 0,
    };
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("AmpleFile status item".into())
        .spawn(move || {
            if let Ok(item) = item.spawn() {
                while let Ok(count) = rx.recv() {
                    item.update(|item| item.active = count);
                }
            }
        })
        .ok()?;
    Some(tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray;

    #[test]
    fn linux_status_item_exposes_brand_pixels_release_menu_and_task_counts() {
        let mut item = Item {
            desktop: PathBuf::new(),
            profile: PathBuf::new(),
            icon: icon(),
            active: 0,
        };
        assert_eq!(
            item.icon
                .iter()
                .map(|icon| (icon.width, icon.height))
                .collect::<Vec<_>>(),
            [(16, 16), (32, 32)]
        );
        assert!(
            item.icon
                .iter()
                .all(|icon| icon.data.chunks_exact(4).any(|pixel| pixel[0] > 0))
        );
        let labels: Vec<_> = item
            .menu()
            .into_iter()
            .filter_map(|entry| match entry {
                ksni::MenuItem::Standard(item) => Some(item.label),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            ["AmpleFile Agent", "Open AmpleFile", "Quit AmpleFile"]
        );
        for (count, expected) in [
            (0, "AmpleFile"),
            (1, "AmpleFile — working on a task"),
            (3, "AmpleFile — working on 3 tasks"),
        ] {
            item.active = count;
            assert_eq!(item.tool_tip().title, expected);
        }
    }
}
