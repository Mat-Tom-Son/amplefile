use super::*;
use amplefile_desktop::ui::tokens::*;
use gpui::{Pixels, Point, Task, WindowKind, point};
use std::time::Duration;

// The source gets keyboard focus on the press that starts a drag. Wayland
// sends the data offer only when the pointer reaches our surface.
const DRAG_ARRIVAL_GRACE: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Dismissal {
    focused_once: bool,
    receiving_drag: bool,
    pending: Option<Task<()>>,
}

pub(super) fn observe_dismissal(wayland: bool, w: &mut Window, cx: &mut Context<FileManager>) {
    if w.is_anchored_popup() {
        return;
    }
    cx.observe_window_activation(w, move |agent, w, cx| {
        let dismissal = &mut agent.chat.agent_state.dismissal;
        if w.is_window_active() {
            dismissal.focused_once = true;
            dismissal.pending = None;
        } else if wayland {
            agent.dismiss_after_drag_grace(w, cx);
        } else if dismissal.focused_once {
            agent.dismiss_agent(w, cx);
        }
    })
    .detach();
    if wayland {
        let agent = cx.weak_entity();
        w.on_external_drag_target_changed(cx, move |targeted, w, cx| {
            let _ = agent.update(cx, |agent, cx| {
                let dismissal = &mut agent.chat.agent_state.dismissal;
                dismissal.receiving_drag = targeted;
                dismissal.pending = None;
                if !targeted && dismissal.focused_once && !w.is_window_active() {
                    agent.dismiss_agent(w, cx);
                }
            });
        });
    }
}

impl FileManager {
    fn dismiss_after_drag_grace(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let dismissal = &mut self.chat.agent_state.dismissal;
        dismissal.pending = None;
        if w.is_window_active() || !dismissal.focused_once || dismissal.receiving_drag {
            return;
        }
        let delay = cx.background_executor().timer(DRAG_ARRIVAL_GRACE);
        dismissal.pending = Some(cx.spawn_in(w, async move |agent, w| {
            delay.await;
            let _ = agent.update_in(w, |agent, w, cx| {
                if !w.is_window_active() && !agent.chat.agent_state.dismissal.receiving_drag {
                    agent.dismiss_agent(w, cx);
                }
            });
        }));
    }
}

pub(super) struct Invocation {
    bounds: Bounds<Pixels>,
    popup: gpui::AnchoredPopup,
}

impl Invocation {
    pub(super) fn new(window: &Window) -> Self {
        let inner = window.inner_window_bounds().get_bounds().size;
        Self {
            bounds: window.window_bounds().get_bounds(),
            popup: gpui::AnchoredPopup {
                parent: window.window_handle(),
                anchor: Bounds::new(
                    point(
                        (inner.width - AGENT_ANCHOR_INSET).max(gpui::Pixels::ZERO),
                        gpui::Pixels::ZERO,
                    ),
                    size(BORDER, inner.height.min(AGENT_WINDOW_OFFSET)),
                ),
            },
        }
    }
}

pub(super) fn options(
    anchor: Option<(i32, i32)>,
    source: Option<Invocation>,
    cx: &mut App,
) -> WindowOptions {
    #[cfg(target_os = "linux")]
    let x11 = x11_desktop(anchor == Some((0, 0)));
    let cursor = anchor.and_then(|(x, y)| {
        if (x, y) != (0, 0) {
            return Some(point(
                gpui::Pixels::from(x as f32),
                gpui::Pixels::from(y as f32),
            ));
        }
        #[cfg(target_os = "linux")]
        return x11.and_then(|desktop| desktop.pointer);
        #[cfg(not(target_os = "linux"))]
        None
    });
    // Use the same visible menu-bar item for the shortcut and a click.
    // Fall back to the invoking file window if macOS has hidden the item.
    #[cfg(target_os = "macos")]
    let status = if anchor.is_none() {
        crate::status_item::anchor(cx)
    } else {
        None
    };
    #[cfg(target_os = "macos")]
    let cursor = status.as_ref().map(|s| s.point).or(cursor);
    let invoking = source.as_ref().map(|source| source.bounds).or_else(|| {
        if anchor.is_some() {
            return None;
        }
        cx.active_window()
            .or_else(|| crate::window_book::front_window(cx))
            .and_then(|handle| {
                handle
                    .update(cx, |_, window, _| window.window_bounds().get_bounds())
                    .ok()
            })
    });
    #[cfg(target_os = "macos")]
    let invoking = invoking.filter(|_| status.is_none());
    let nearest = cursor.or_else(|| invoking.map(|bounds| bounds.center()));
    let display = nearest
        .and_then(|near| {
            cx.displays()
                .into_iter()
                .find(|display| display.bounds().contains(&near))
        })
        .or_else(|| cx.primary_display());
    #[cfg(target_os = "macos")]
    let display = status
        .and_then(|s| cx.displays().into_iter().find(|d| d.id() == s.display))
        .or(display);
    let desired = size(AGENT_WIDTH, AGENT_HEIGHT);
    let mut bounds = Bounds::centered(None, desired, cx);
    if let Some(display) = &display {
        let screen = display.bounds();
        #[cfg(target_os = "linux")]
        let area = x11
            .and_then(|desktop| desktop.work_area)
            .and_then(|work| {
                let x = screen.origin.x.max(work.origin.x);
                let y = screen.origin.y.max(work.origin.y);
                let right = screen.right().min(work.right());
                let bottom = screen.bottom().min(work.bottom());
                (right > x && bottom > y).then(|| Bounds {
                    origin: point(x, y),
                    size: size(right - x, bottom - y),
                })
            })
            .unwrap_or(screen);
        #[cfg(not(target_os = "linux"))]
        let area = screen;
        bounds = place(screen, area, invoking, cursor);
    }
    WindowOptions {
        anchored_popup: source.map(|source| source.popup),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display.map(|display| display.id()),
        // A Mac popover supplies its own header, including Back.
        #[cfg(target_os = "macos")]
        titlebar: None,
        #[cfg(not(target_os = "macos"))]
        titlebar: Some(TitlebarOptions {
            title: Some("AmpleFile Agent".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        // NSPanel can take keyboard input from the menu bar while keeping
        // the person's other windows and full-screen Space in place.
        #[cfg(target_os = "macos")]
        kind: WindowKind::PopUp,
        #[cfg(not(target_os = "macos"))]
        kind: WindowKind::Floating,
        window_decorations: Some(gpui::WindowDecorations::Client),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_min_size: Some(bounds.size),
        app_id: Some(amplefile_core::identity::WINDOW_APP_ID.into()),
        ..Default::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelEdge {
    Top,
    Bottom,
    Left,
    Right,
}

fn panel_edge(screen: Bounds<Pixels>, area: Bounds<Pixels>) -> Option<PanelEdge> {
    [
        (PanelEdge::Top, area.origin.y - screen.origin.y),
        (PanelEdge::Bottom, screen.bottom() - area.bottom()),
        (PanelEdge::Left, area.origin.x - screen.origin.x),
        (PanelEdge::Right, screen.right() - area.right()),
    ]
    .into_iter()
    .fold(None, |best, (edge, reserved)| {
        if reserved > best.map_or(gpui::Pixels::ZERO, |(_, size)| size) {
            Some((edge, reserved))
        } else {
            best
        }
    })
    .map(|(edge, _)| edge)
}

fn place(
    screen: Bounds<Pixels>,
    area: Bounds<Pixels>,
    invoking: Option<Bounds<Pixels>>,
    cursor: Option<Point<Pixels>>,
) -> Bounds<Pixels> {
    let gap = SPACE_6;
    let size = size(
        AGENT_WIDTH.min((area.size.width - gap * 2.).max(BORDER)),
        AGENT_HEIGHT.min((area.size.height - gap * 2.).max(BORDER)),
    );
    let edge = panel_edge(screen, area);
    let origin = if let Some(window) = invoking {
        point(
            window.right() - size.width - SPACE_12,
            window.origin.y + AGENT_WINDOW_OFFSET,
        )
    } else if let Some(cursor) = cursor {
        match edge {
            Some(PanelEdge::Left) => point(cursor.x + gap, cursor.y - size.height / 2.),
            Some(PanelEdge::Right) => {
                point(cursor.x - size.width - gap, cursor.y - size.height / 2.)
            }
            _ => {
                let above = edge == Some(PanelEdge::Bottom)
                    || (edge.is_none() && cursor.y > area.center().y);
                let y = if above {
                    cursor.y - size.height - gap
                } else {
                    cursor.y + gap
                };
                point(cursor.x - size.width / 2., y)
            }
        }
    } else {
        let right = area.right() - size.width;
        match edge {
            Some(PanelEdge::Bottom) => point(right, area.bottom() - size.height),
            Some(PanelEdge::Left) => area.origin,
            _ => point(right, area.origin.y),
        }
    };
    let x = area.origin.x + gap.min((area.size.width - size.width).max(gpui::Pixels::ZERO) / 2.);
    let y = area.origin.y + gap.min((area.size.height - size.height).max(gpui::Pixels::ZERO) / 2.);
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
#[derive(Clone, Copy)]
struct X11Desktop {
    pointer: Option<Point<Pixels>>,
    work_area: Option<Bounds<Pixels>>,
}

#[cfg(target_os = "linux")]
fn x11_desktop(read_pointer: bool) -> Option<X11Desktop> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt},
    };
    if !x11_session() {
        return None;
    }
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let scale: f32 = std::env::var("GPUI_X11_SCALE_FACTOR")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|scale: &f32| scale.is_finite() && *scale > 0.)
        .unwrap_or(1.);
    let pointer = read_pointer
        .then(|| {
            let position = connection.query_pointer(root).ok()?.reply().ok()?;
            Some(point(
                gpui::Pixels::from(f32::from(position.root_x) / scale),
                gpui::Pixels::from(f32::from(position.root_y) / scale),
            ))
        })
        .flatten();
    let work_area = (|| {
        let atom = |name: &[u8]| {
            connection
                .intern_atom(true, name)
                .ok()?
                .reply()
                .ok()
                .map(|reply| reply.atom)
        };
        let current = connection
            .get_property(
                false,
                root,
                atom(b"_NET_CURRENT_DESKTOP")?,
                AtomEnum::CARDINAL,
                0,
                1,
            )
            .ok()?
            .reply()
            .ok()?
            .value32()?
            .next()?;
        let area = connection
            .get_property(
                false,
                root,
                atom(b"_NET_WORKAREA")?,
                AtomEnum::CARDINAL,
                current.checked_mul(4)?,
                4,
            )
            .ok()?
            .reply()
            .ok()?;
        let mut area = area.value32()?;
        let origin = point(
            gpui::Pixels::from(area.next()? as i32 as f32 / scale),
            gpui::Pixels::from(area.next()? as i32 as f32 / scale),
        );
        let size = size(
            gpui::Pixels::from(area.next()? as f32 / scale),
            gpui::Pixels::from(area.next()? as f32 / scale),
        );
        Some(Bounds { origin, size })
    })();
    Some(X11Desktop { pointer, work_area })
}

#[cfg(target_os = "linux")]
fn x11_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none()
        && std::env::var_os("WAYLAND_SOCKET").is_none()
        && !std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland")
}

#[cfg(target_os = "linux")]
pub(super) fn set_x11_hints() {
    use x11rb::{connection::Connection, protocol::xproto::*, wrapper::ConnectionExt as _};

    fn find(connection: &impl Connection, root: u32, pid: Atom) -> Vec<u32> {
        let mut candidates = Vec::new();
        let mut parents = vec![root];
        while let Some(parent) = parents.pop() {
            let Some(tree) = connection
                .query_tree(parent)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
            else {
                continue;
            };
            for window in tree.children {
                let name = connection
                    .get_property(false, window, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 12)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok());
                if name.is_some_and(|name| name.value == b"AmpleFile Agent") {
                    let owner = connection
                        .get_property(false, window, pid, AtomEnum::CARDINAL, 0, 1)
                        .ok()
                        .and_then(|cookie| cookie.reply().ok());
                    if owner.and_then(|reply| reply.value32()?.next()) == Some(std::process::id()) {
                        candidates.push(window);
                        continue;
                    }
                }
                // Managers can reparent clients under their decoration frames.
                parents.push(window);
            }
        }
        candidates
    }

    fn set(
        connection: &impl Connection,
        root: u32,
        window: u32,
        state: Atom,
        hints: [Atom; 2],
    ) -> Result<(), Box<dyn std::error::Error>> {
        let geometry = connection.get_geometry(window)?.reply()?;
        let fixed = (i32::from(geometry.width), i32::from(geometry.height));
        let mut size_hints = x11rb::properties::WmSizeHints::new();
        size_hints.min_size = Some(fixed);
        size_hints.max_size = Some(fixed);
        size_hints.set_normal_hints(connection, window)?;
        let current = connection
            .get_property(false, window, state, AtomEnum::ATOM, 0, 128)?
            .reply()?;
        let current: Vec<_> = current.value32().into_iter().flatten().collect();
        let missing: Vec<_> = hints
            .into_iter()
            .filter(|hint| !current.contains(hint))
            .collect();
        if !missing.is_empty() {
            connection
                .change_property32(PropMode::APPEND, window, state, AtomEnum::ATOM, &missing)?
                .check()?;
        }
        let event = ClientMessageEvent::new(32, window, state, [1, hints[0], hints[1], 1, 0]);
        connection.send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?;
        Ok(())
    }

    fn apply() -> Result<(), Box<dyn std::error::Error>> {
        let (connection, screen) = x11rb::connect(None)?;
        let atom = |name: &[u8]| -> Result<Atom, Box<dyn std::error::Error>> {
            Ok(connection.intern_atom(false, name)?.reply()?.atom)
        };
        let root = connection
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| std::io::Error::other("The X11 display has no screen."))?
            .root;
        let pid = atom(b"_NET_WM_PID")?;
        let state = atom(b"_NET_WM_STATE")?;
        let hints = [
            atom(b"_NET_WM_STATE_SKIP_TASKBAR")?,
            atom(b"_NET_WM_STATE_SKIP_PAGER")?,
        ];
        // GPUI's raw X11 handle panics. Resolve all of this process's Agent
        // windows so a closing popover cannot mask an immediately reopened one.
        for window in find(&connection, root, pid) {
            if let Err(error) = set(&connection, root, window, state, hints) {
                // The compositor can remove a candidate between discovery and apply.
                if connection
                    .get_geometry(window)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .is_some()
                {
                    eprintln!("Could not set AmpleFile Agent taskbar hints: {error}");
                }
            }
        }
        connection.flush()?;
        Ok(())
    }

    if std::env::var_os("DISPLAY").is_some()
        && x11_session()
        && let Err(error) = apply()
    {
        eprintln!("Could not set AmpleFile Agent taskbar hints: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_anchors_to_the_reserved_panel_edge_with_and_without_a_pointer() {
        let rect = |x, y, width, height| {
            Bounds::new(
                point(gpui::Pixels::from(x), gpui::Pixels::from(y)),
                size(gpui::Pixels::from(width), gpui::Pixels::from(height)),
            )
        };
        let screen = rect(0., 0., 1280., 900.);
        for (area, pointer, corner, beside) in [
            (
                rect(0., 32., 1280., 868.),
                (640., 20.),
                (874., 38.),
                (440., 38.),
            ),
            (
                rect(0., 0., 1280., 860.),
                (640., 881.),
                (874., 294.),
                (440., 294.),
            ),
            (
                rect(40., 0., 1240., 900.),
                (26., 440.),
                (46., 6.),
                (46., 160.),
            ),
            (
                rect(0., 0., 1240., 900.),
                (1252., 440.),
                (834., 6.),
                (834., 160.),
            ),
        ] {
            assert_eq!(
                place(screen, area, None, None).origin,
                point(gpui::Pixels::from(corner.0), gpui::Pixels::from(corner.1))
            );
            assert_eq!(
                place(
                    screen,
                    area,
                    None,
                    Some(point(
                        gpui::Pixels::from(pointer.0),
                        gpui::Pixels::from(pointer.1)
                    ))
                )
                .origin,
                point(gpui::Pixels::from(beside.0), gpui::Pixels::from(beside.1))
            );
        }
    }

    #[test]
    fn reference_geometry_for_window_top_tray_bottom_tray_and_small_display() {
        let area = Bounds {
            origin: point(gpui::Pixels::from(0.), gpui::Pixels::from(0.)),
            size: size(gpui::Pixels::from(1280.), gpui::Pixels::from(900.)),
        };
        let frame = Bounds {
            origin: point(gpui::Pixels::from(100.), gpui::Pixels::from(80.)),
            size: size(gpui::Pixels::from(1000.), gpui::Pixels::from(700.)),
        };
        for (frame, cursor, expected) in [
            (Some(frame), None, (688., 126.)),
            (
                None,
                Some(point(gpui::Pixels::from(810.), gpui::Pixels::from(31.))),
                (610., 37.),
            ),
            (
                None,
                Some(point(gpui::Pixels::from(1230.), gpui::Pixels::from(875.))),
                (874., 309.),
            ),
            (None, None, (874., 6.)),
        ] {
            let bounds = place(area, area, frame, cursor);
            assert_eq!(
                bounds.origin,
                point(
                    gpui::Pixels::from(expected.0),
                    gpui::Pixels::from(expected.1)
                )
            );
            assert_eq!(
                bounds.size,
                size(gpui::Pixels::from(400.), gpui::Pixels::from(560.))
            );
        }
        let small = Bounds {
            origin: point(gpui::Pixels::from(-300.), gpui::Pixels::from(40.)),
            size: size(gpui::Pixels::from(300.), gpui::Pixels::from(420.)),
        };
        let bounds = place(
            small,
            small,
            None,
            Some(point(gpui::Pixels::from(-10.), gpui::Pixels::from(45.))),
        );
        assert_eq!(
            bounds.origin,
            point(gpui::Pixels::from(-294.), gpui::Pixels::from(46.))
        );
        assert_eq!(
            bounds.size,
            size(gpui::Pixels::from(288.), gpui::Pixels::from(408.))
        );
    }
}
