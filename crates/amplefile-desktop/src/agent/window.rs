use super::*;
use gpui::{Pixels, Point, WindowKind, point};

pub(super) fn options(anchor: Option<(i32, i32)>, cx: &mut App) -> WindowOptions {
    let cursor = anchor
        .filter(|&(x, y)| x != 0 || y != 0)
        .map(|(x, y)| point(px(x as f32), px(y as f32)));
    let invoking = if cursor.is_none() {
        cx.active_window().and_then(|handle| {
            handle
                .update(cx, |_, window, cx| {
                    Some((window.window_bounds().get_bounds(), window.display(cx)?))
                })
                .ok()
                .flatten()
        })
    } else {
        None
    };
    let display = invoking
        .as_ref()
        .map(|(_, display)| display.clone())
        .or_else(|| {
            let cursor = cursor?;
            cx.displays()
                .into_iter()
                .find(|display| display.bounds().contains(&cursor))
        })
        .or_else(|| cx.primary_display());
    let desired = size(px(400.), px(560.));
    let mut bounds = Bounds::centered(None, desired, cx);
    if let Some(display) = &display {
        bounds = place(display.bounds(), invoking.map(|(b, _)| b), cursor);
    }
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display.map(|display| display.id()),
        titlebar: Some(TitlebarOptions {
            title: Some("AmpleFile Agent".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        kind: WindowKind::Floating,
        window_decorations: Some(gpui::WindowDecorations::Client),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_min_size: Some(bounds.size),
        app_id: Some("com.amplefile.desktop.rust-development".into()),
        ..Default::default()
    }
}

fn place(
    area: Bounds<Pixels>,
    invoking: Option<Bounds<Pixels>>,
    cursor: Option<Point<Pixels>>,
) -> Bounds<Pixels> {
    let gap = px(6.);
    let size = size(
        px(400.).min((area.size.width - gap * 2.).max(px(1.))),
        px(560.).min((area.size.height - gap * 2.).max(px(1.))),
    );
    let origin = if let Some(window) = invoking {
        point(
            window.right() - size.width - px(12.),
            window.origin.y + px(46.),
        )
    } else if let Some(cursor) = cursor {
        let y = if cursor.y > area.origin.y + area.size.height / 2. {
            cursor.y - size.height - gap
        } else {
            cursor.y + gap
        };
        point(cursor.x - size.width / 2., y)
    } else {
        point(area.right() - size.width - gap, area.origin.y + gap)
    };
    let x = area.origin.x + gap.min((area.size.width - size.width).max(px(0.)) / 2.);
    let y = area.origin.y + gap.min((area.size.height - size.height).max(px(0.)) / 2.);
    Bounds {
        origin: point(
            origin.x.clamp(x, (area.right() - size.width - gap).max(x)),
            origin
                .y
                .clamp(y, (area.bottom() - size.height - gap).max(y)),
        ),
        size,
    }
}

#[cfg(target_os = "linux")]
pub(super) fn skip_taskbar(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::{connection::Connection, protocol::xproto::*, wrapper::ConnectionExt as _};

    fn apply(window: u32) -> Result<(), Box<dyn std::error::Error>> {
        let (connection, screen) = x11rb::connect(None)?;
        let atom = |name: &[u8]| -> Result<Atom, Box<dyn std::error::Error>> {
            Ok(connection.intern_atom(false, name)?.reply()?.atom)
        };
        let state = atom(b"_NET_WM_STATE")?;
        let skip_taskbar = atom(b"_NET_WM_STATE_SKIP_TASKBAR")?;
        let skip_pager = atom(b"_NET_WM_STATE_SKIP_PAGER")?;
        // Seed the state for a window being managed and send the EWMH request
        // for window managers that have already mapped it.
        connection.change_property32(
            PropMode::APPEND,
            window,
            state,
            AtomEnum::ATOM,
            &[skip_taskbar, skip_pager],
        )?;
        let event = ClientMessageEvent::new(32, window, state, [1, skip_taskbar, skip_pager, 1, 0]);
        connection.send_event(
            false,
            connection.setup().roots[screen].root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?;
        connection.flush()?;
        Ok(())
    }

    if let Ok(handle) = HasWindowHandle::window_handle(window) {
        let id = match handle.as_raw() {
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            RawWindowHandle::Xlib(handle) => handle.window as u32,
            _ => return,
        };
        if let Err(error) = apply(id) {
            eprintln!("Could not set AmpleFile Agent taskbar hints: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_geometry_for_window_top_tray_bottom_tray_and_small_display() {
        let area = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(1280.), px(900.)),
        };
        let frame = Bounds {
            origin: point(px(100.), px(80.)),
            size: size(px(1000.), px(700.)),
        };
        for (frame, cursor, expected) in [
            (Some(frame), None, (688., 126.)),
            (None, Some(point(px(810.), px(31.))), (610., 37.)),
            (None, Some(point(px(1230.), px(875.))), (874., 309.)),
            (None, None, (874., 6.)),
        ] {
            let bounds = place(area, frame, cursor);
            assert_eq!(bounds.origin, point(px(expected.0), px(expected.1)));
            assert_eq!(bounds.size, size(px(400.), px(560.)));
        }
        let small = Bounds {
            origin: point(px(-300.), px(40.)),
            size: size(px(300.), px(420.)),
        };
        let bounds = place(small, None, Some(point(px(-10.), px(45.))));
        assert_eq!(bounds.origin, point(px(-294.), px(46.)));
        assert_eq!(bounds.size, size(px(288.), px(408.)));
    }
}
