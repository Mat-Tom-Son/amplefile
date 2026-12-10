//! Executables chosen in the picker can outlive the chooser. One waiter
//! reaps them without occupying a worker or a thread per application.
use std::{
    io,
    process::Child,
    sync::{OnceLock, mpsc},
    time::Duration,
};

pub(super) fn reaper() -> crate::PlatformResult<&'static mpsc::Sender<Child>> {
    static REAPER: OnceLock<io::Result<mpsc::Sender<Child>>> = OnceLock::new();
    REAPER
        .get_or_init(|| {
            let (send, receive) = mpsc::channel();
            std::thread::Builder::new()
                .name("Open With child reaper".into())
                .spawn(move || wait(receive))?;
            Ok(send)
        })
        .as_ref()
        .map_err(|error| io::Error::new(error.kind(), error.to_string()))
        .map_err(Into::into)
}

fn wait(requests: mpsc::Receiver<Child>) {
    let mut running: Vec<Child> = Vec::new();
    loop {
        if running.is_empty() {
            let Ok(child) = requests.recv() else { return };
            running.push(child);
        } else {
            match requests.recv_timeout(Duration::from_millis(200)) {
                Ok(child) => running.push(child),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        running.retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    }
}
