use async_channel::Sender;
use gpui::App;
use notify::{RecursiveMode, Watcher};
use std::{
    io::{self, Read},
    process::{Child, Command, Stdio},
};

pub(super) struct Monitors {
    children: Vec<Child>,
    _directories: Option<notify::RecommendedWatcher>,
}

fn command(program: &str, args: &[&str], refresh: Sender<()>) -> io::Result<Child> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut output) = child.stdout.take() {
        let reader = std::thread::Builder::new()
            .name(format!("AmpleFile {program} monitor"))
            .spawn(move || {
                let mut buffer = [0; 4096];
                while let Ok(count) = output.read(&mut buffer) {
                    if count == 0 || refresh.is_closed() {
                        break;
                    }
                    let _ = refresh.try_send(());
                }
            });
        if let Err(error) = reader {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    }
    Ok(child)
}

impl Monitors {
    pub(super) fn start(refresh: Sender<()>, cx: &mut App) -> Self {
        let children = [
            (
                "udevadm",
                &["monitor", "--udev", "--subsystem-match=block"][..],
            ),
            (
                "findmnt",
                &["--poll", "--raw", "--noheadings", "--output", "ACTION"][..],
            ),
        ]
        .into_iter()
        .filter_map(|(program, args)| command(program, args, refresh.clone()).ok())
        .collect();
        let signal = refresh.clone();
        let directories =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.is_ok_and(|event| {
                    event.kind.is_create() || event.kind.is_remove() || event.need_rescan()
                }) {
                    let _ = signal.try_send(());
                }
            })
            .ok()
            .map(|mut watcher| {
                for path in [
                    "/dev/disk",
                    "/dev/disk/by-uuid",
                    "/run/media",
                    "/media",
                    "/mnt",
                    "/run/mount",
                ] {
                    let _ = watcher.watch(path.as_ref(), RecursiveMode::NonRecursive);
                }
                watcher
            });
        let executor = cx.background_executor().clone();
        cx.background_executor()
            .spawn(async move {
                while !refresh.is_closed() {
                    executor.timer(std::time::Duration::from_secs(30)).await;
                    let _ = refresh.try_send(());
                }
            })
            .detach();
        Self {
            children,
            _directories: directories,
        }
    }

    pub(super) fn stop(&mut self) {
        for mut child in self.children.drain(..) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Monitors {
    fn drop(&mut self) {
        self.stop();
    }
}
