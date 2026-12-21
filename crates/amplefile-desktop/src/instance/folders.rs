//! Finder can send its first batch before the app has finished launching.
//! Keep those batches separate from the socket's bounded command queue.
//! A slow volume must not block the AppKit thread or hold up Quit.
use super::*;
use amplefile_platform::{OpenFolders, OpenTarget};
use async_channel::{Receiver, Sender};
use gpui::FutureExt as _;

const LOOKUP_LIMIT: Duration = Duration::from_secs(30);

pub(crate) struct OpenRequests {
    sender: Sender<Vec<PathBuf>>,
    pending: Receiver<Vec<PathBuf>>,
}

impl OpenRequests {
    pub(crate) fn new(initial: &Intent) -> Self {
        let (sender, pending) = async_channel::unbounded();
        let paths = initial.paths();
        if !paths.is_empty() {
            let _ = sender.try_send(paths);
        }
        Self { sender, pending }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn sender(&self) -> Sender<Vec<PathBuf>> {
        self.sender.clone()
    }

    pub(crate) fn start(
        self,
        initial: Intent,
        commands: Receiver<Intent>,
        state: PathBuf,
        home: PathBuf,
        cx: &mut App,
    ) {
        let Self { sender, pending } = self;
        // A second launch can arrive while the Engine is acquiring the profile.
        // Give an explicit location precedence over the saved front tab.
        let mut actions = Vec::new();
        for _ in 0..commands.len() {
            let Ok(command) = commands.try_recv() else {
                break;
            };
            if let Intent::Folders(_) = command {
                let _ = sender.try_send(command.paths());
            } else {
                actions.push(command);
            }
        }
        // The initial handoff owns the window that normal startup would
        // restore. Do not reuse a separate New Window opened during lookup.
        let mut initial_window = !pending.is_empty();
        let restore = !initial_window && !matches!(initial, Intent::Agent(_));
        window_book::start(state.clone(), home, restore, cx);
        if let Intent::Agent(at) = initial {
            agent::open_at(state, at, cx);
        }
        for action in actions {
            action.deliver(&sender, cx);
        }
        cx.spawn(async move |cx| {
            while let Ok(command) = commands.recv().await {
                if cx.update(|cx| command.deliver(&sender, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while let Ok(paths) = pending.recv().await {
                // A Dock reopen only needs to restore a window if there's no
                // request waiting to give that window an explicit location.
                if paths.is_empty() && !pending.is_empty() {
                    continue;
                }
                if !open_batch(paths, std::mem::take(&mut initial_window), cx).await {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn finder_preserves_early_batches_without_waiting_on_the_command_socket() {
    let initial = PathBuf::from("/a folder that may be on an offline drive");
    let requests = OpenRequests::new(&Intent::folders(std::slice::from_ref(&initial)));
    let sender = requests.sender();
    // AppKit has no reply on which we can ask it to retry.
    let batches: Vec<_> = (0..64)
        .map(|i| {
            vec![
                PathBuf::from(format!("/Folder {i}")),
                PathBuf::from("/another file"),
            ]
        })
        .collect();
    for paths in &batches {
        sender.try_send(paths.clone()).unwrap();
    }
    assert_eq!(requests.pending.try_recv().unwrap(), [initial]);
    for paths in batches {
        assert_eq!(requests.pending.try_recv().unwrap(), paths);
    }
    assert!(requests.pending.is_empty());
    for launch in [Intent::folders(&[]), Intent::Agent(None), Intent::NewWindow] {
        assert!(OpenRequests::new(&launch).pending.is_empty());
    }
}

async fn open_batch(paths: Vec<PathBuf>, initial_window: bool, cx: &mut gpui::AsyncApp) -> bool {
    let mut folders = OpenFolders::default();
    let mut opened = false;
    let mut overdue = None;
    for path in paths {
        let executor = cx.background_executor();
        let item = path.clone();
        let work = executor.spawn(async move { OpenTarget::resolve(&item, false) });
        let target = match work.with_timeout(LOOKUP_LIMIT, executor).await {
            Ok(Some(target)) if folders.accept(&target) => target,
            Ok(_) => continue,
            Err(_) => {
                overdue.get_or_insert(path);
                continue;
            }
        };
        if !cx
            .update(|cx| {
                if window_book::quitting(cx) {
                    return false;
                }
                if opened || initial_window {
                    window_book::new_target(target, cx);
                } else {
                    window_book::receive_targets(vec![target], cx);
                }
                true
            })
            .unwrap_or(false)
        {
            return false;
        }
        opened = true;
        if folders.is_full() {
            break;
        }
    }
    if opened && overdue.is_none() {
        return true;
    }
    cx.update(|cx| {
        if window_book::quitting(cx) {
            return false;
        }
        if let Some(path) = overdue {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            window_book::opening_failed(
                format!("Finding “{name}” took too long. Try opening it again."),
                cx,
            );
        } else {
            window_book::receive_targets(Vec::new(), cx);
        }
        true
    })
    .unwrap_or(false)
}
