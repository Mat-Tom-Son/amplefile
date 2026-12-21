//! File-window commands shared by the Mac menu bar and Linux menus.
use super::*;
use gpui::Div;

actions!(
    application_menu,
    [CloseWindow, ToggleFullscreen, ActualSize, ZoomIn, ZoomOut]
);

// Electron's menu roles take half a Chromium zoom level per invocation.
const MIN_ZOOM_STEP: i8 = -16;
const MAX_ZOOM_STEP: i8 = 18;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 5.0;

#[derive(Clone, Copy, Default)]
struct ZoomLevel(i8);

impl gpui::Global for ZoomLevel {}

impl ZoomLevel {
    fn stepped(self, step: i8) -> Self {
        Self((self.0 + step).clamp(MIN_ZOOM_STEP, MAX_ZOOM_STEP))
    }

    fn scale(self) -> f32 {
        1.2_f64
            .powf(f64::from(self.0) / 2.)
            .clamp(f64::from(MIN_ZOOM), f64::from(MAX_ZOOM)) as f32
    }
}

pub(super) fn apply_zoom(window: &mut Window, cx: &App) {
    window.set_content_scale(
        cx.try_global::<ZoomLevel>()
            .copied()
            .unwrap_or_default()
            .scale(),
    );
}

fn zoom(window: &mut Window, cx: &mut App, delta: Option<i8>) {
    let level = delta.map_or_else(ZoomLevel::default, |step| {
        cx.try_global::<ZoomLevel>()
            .copied()
            .unwrap_or_default()
            .stepped(step)
    });
    cx.set_global(level);
    let current = window.window_handle();
    window.set_content_scale(level.scale());
    // The Mac menu-bar popover has its own fixed presentation.
    #[cfg(target_os = "macos")]
    let handles = window_book::file_windows(cx);
    #[cfg(not(target_os = "macos"))]
    let handles = cx.windows();
    for handle in handles.into_iter().filter(|handle| *handle != current) {
        let _ = handle.update(cx, |_, other, _| other.set_content_scale(level.scale()));
    }
}

pub(super) fn window_actions(body: Div) -> Div {
    body.on_action(|_: &ToggleFullscreen, w, _| w.toggle_fullscreen())
        .on_action(|_: &ActualSize, w, cx| zoom(w, cx, None))
        .on_action(|_: &ZoomIn, w, cx| zoom(w, cx, Some(1)))
        .on_action(|_: &ZoomOut, w, cx| zoom(w, cx, Some(-1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_levels_saturate_and_return_exactly_to_actual_size() {
        let mut zoom = ZoomLevel::default();
        assert_eq!(zoom.stepped(1).scale(), (1.2_f64.sqrt()) as f32);
        for _ in 0..100 {
            zoom = zoom.stepped(1);
        }
        assert_eq!(zoom.scale(), 5.);
        for _ in 0..18 {
            zoom = zoom.stepped(-1);
        }
        assert_eq!(zoom.scale(), 1.);
        for _ in 0..100 {
            zoom = zoom.stepped(-1);
        }
        assert_eq!(zoom.scale(), 0.25);
        for _ in 0..16 {
            zoom = zoom.stepped(1);
        }
        assert_eq!(zoom.scale(), 1.);
    }
}
