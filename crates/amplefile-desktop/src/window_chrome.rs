//! State and presentation for file-window chrome.
use super::*;

/// Window-level overlays, split layout and startup presentation.
pub(super) struct WindowChrome {
    pub(crate) tour: tour::Guide,
    pub(crate) ready_marker: Option<PathBuf>,
    pub(crate) boot_loading: bool,
    pub(crate) boot_brand_started: Option<std::time::Instant>,
    pub(crate) error: Option<String>,
    pub(crate) operation_notice: Option<OperationNotice>,
    pub(crate) notices: window_notices::Notices,
    pub(crate) panes: panes::Panes,
}

impl WindowChrome {
    pub(super) fn new(state: &Path, window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        Self {
            tour: tour::Guide::new(window, cx),
            ready_marker: None,
            boot_loading: false,
            boot_brand_started: None,
            error: None,
            operation_notice: None,
            notices: Default::default(),
            panes: panes::Panes::new(state, cx),
        }
    }
}

impl FileManager {
    pub(crate) fn show_startup_placeholder(&mut self, window: &Window, cx: &Context<Self>) {
        self.chrome.boot_loading = true;
        if crate::appearance::reduce_motion() {
            return;
        }
        let view = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                if view.chrome.boot_loading {
                    view.chrome.boot_brand_started = Some(std::time::Instant::now());
                    cx.notify();
                }
            });
        });
    }
}
