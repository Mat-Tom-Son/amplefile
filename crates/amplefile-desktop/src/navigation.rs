//! Navigation to symbolic links and their original items.
use super::*;

impl FileManager {
    pub(super) fn open_link(
        &mut self,
        path: PathBuf,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revision = self.revision;
        let name = places::folder_name(&path);
        let resolve = cx.background_executor().spawn(async move {
            let target = std::fs::canonicalize(path)?;
            let folder = std::fs::metadata(&target)?.is_dir();
            Ok::<_, std::io::Error>((target, folder))
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = resolve.await;
            let _ = view.update_in(cx, |this, w, cx| {
                if this.revision != revision {
                    return;
                }
                match result {
                    Ok((path, _)) if reveal => {
                        if let Some(parent) = path.parent().map(Path::to_owned) {
                            this.reveal_on_load = Some(path);
                            if this.path == parent && this.special.is_none() {
                                this.load(w, cx);
                            } else {
                                this.go(parent, w, cx);
                            }
                        } else {
                            this.go(path, w, cx);
                        }
                    }
                    Ok((path, true)) => this.go(path, w, cx),
                    Ok((path, false)) => cx.open_with_system(&path),
                    Err(error) => {
                        this.error = Some(
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                            ) || error.raw_os_error()
                                == Some(rustix::io::Errno::LOOP.raw_os_error())
                            {
                                format!("“{name}” is a broken link. What it points to isn’t there.")
                            } else {
                                format!("Couldn’t open what “{name}” points to. {error}")
                            },
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
