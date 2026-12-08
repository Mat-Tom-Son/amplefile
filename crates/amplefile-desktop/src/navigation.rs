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
        let resolve = cx
            .background_executor()
            .spawn(async move { std::fs::canonicalize(path) });
        cx.spawn_in(w, async move |view, cx| {
            let result = resolve.await;
            let _ = view.update_in(cx, |this, w, cx| {
                if this.revision != revision {
                    return;
                }
                match result {
                    Ok(path) if reveal => {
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
                    Ok(path) if path.is_dir() => this.go(path, w, cx),
                    Ok(path) => cx.open_with_system(&path),
                    Err(error) => {
                        this.error = Some(error.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
