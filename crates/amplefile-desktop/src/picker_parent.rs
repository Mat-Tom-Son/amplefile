//! Attach a portal dialog to its requesting application's exported window.
use gpui::{BackgroundExecutor, Window};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_surface::WlSurface},
};
use wayland_protocols::xdg::foreign::{
    zv1::client::{zxdg_imported_v1::ZxdgImportedV1, zxdg_importer_v1::ZxdgImporterV1},
    zv2::client::{zxdg_imported_v2::ZxdgImportedV2, zxdg_importer_v2::ZxdgImporterV2},
};
struct Listener;
delegate_noop!(Listener: ZxdgImporterV1);
delegate_noop!(Listener: ZxdgImporterV2);
delegate_noop!(Listener: ignore ZxdgImportedV1);
delegate_noop!(Listener: ignore ZxdgImportedV2);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Listener {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
enum Imported {
    V1(ZxdgImportedV1),
    V2(ZxdgImportedV2),
}
pub(super) struct WaylandParent {
    imported: Imported,
    connection: Connection,
}
impl WaylandParent {
    pub fn attach(window: &Window, identifier: &str) -> Option<Self> {
        let token = identifier
            .strip_prefix("wayland:")
            .filter(|s| !s.is_empty() && s.len() <= 2048 && !s.contains(char::is_control))?;
        let RawDisplayHandle::Wayland(d) = HasDisplayHandle::display_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let RawWindowHandle::Wayland(w) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        // Both handles belong to this live GPUI window. The foreign backend uses
        // its own Wayland queue and never disconnects the GPUI display. Only the
        // imported handle (not the borrowed wl_surface) survives construction.
        let backend = unsafe {
            wayland_backend::client::Backend::from_foreign_display(d.display.as_ptr().cast())
        };
        let connection = Connection::from_backend(backend);
        let id = unsafe {
            wayland_backend::client::ObjectId::from_ptr(
                WlSurface::interface(),
                w.surface.as_ptr().cast(),
            )
            .ok()?
        };
        let surface = WlSurface::from_id(&connection, id).ok()?;
        let (globals, queue) = registry_queue_init::<Listener>(&connection).ok()?;
        let handle = queue.handle();
        let imported = if let Ok(factory) = globals.bind::<ZxdgImporterV2, _, _>(&handle, 1..=1, ())
        {
            let imported = factory.import_toplevel(token.to_owned(), &handle, ());
            imported.set_parent_of(&surface);
            factory.destroy();
            Imported::V2(imported)
        } else {
            let factory = globals
                .bind::<ZxdgImporterV1, _, _>(&handle, 1..=1, ())
                .ok()?;
            let imported = factory.import(token.to_owned(), &handle, ());
            imported.set_parent_of(&surface);
            factory.destroy();
            Imported::V1(imported)
        };
        connection.flush().ok()?;
        Some(Self {
            imported,
            connection,
        })
    }
}
impl Drop for WaylandParent {
    fn drop(&mut self) {
        match &self.imported {
            Imported::V1(v) => v.destroy(),
            Imported::V2(v) => v.destroy(),
        }
        let _ = self.connection.flush();
    }
}
pub(super) const APP_ID: &str = "com.amplefile.desktop.rust-development";

pub(super) fn x11(
    window: &mut Window,
    identifier: &str,
    modal: bool,
    executor: &BackgroundExecutor,
) {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode},
        wrapper::ConnectionExt as _,
    };
    let Some(id) = identifier.strip_prefix("x11:") else {
        return;
    };
    let id = id.strip_prefix("0x").unwrap_or(id);
    if id.is_empty() || id.len() > 8 {
        return;
    }
    let Ok(parent) = u32::from_str_radix(id, 16) else {
        return;
    };
    if parent == 0 {
        return;
    }
    let Ok((connection, screen)) = x11rb::connect(None) else {
        return;
    };
    // GPUI 0.2.2 does not expose its X11Window's raw handle. Give just
    // this newly created window a unique WM_CLASS until its XID is found.
    let tag = format!("amplefile-picker-{}", uuid::Uuid::new_v4());
    window.set_app_id(&tag);
    let root = connection.setup().roots[screen].root;
    let mut queue = std::collections::VecDeque::from([root]);
    let mut seen = 0;
    let child = loop {
        let Some(id) = queue.pop_front() else {
            break None;
        };
        seen += 1;
        if seen > 4096 {
            break None;
        }
        if let Ok(c) =
            connection.get_property(false, id, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 40)
            && let Ok(v) = c.reply()
            && v.value
                .split(|&b| b == 0)
                .any(|name| name == tag.as_bytes())
        {
            break Some(id);
        }
        if let Ok(c) = connection.query_tree(id)
            && let Ok(tree) = c.reply()
        {
            queue.extend(tree.children);
        }
    };
    window.set_app_id(APP_ID);
    let Some(child) = child.filter(|c| *c != parent) else {
        return;
    };
    if !connection
        .get_window_attributes(parent)
        .is_ok_and(|c| c.reply().is_ok())
    {
        return;
    }
    if let Ok(cookie) = connection.change_property32(
        PropMode::REPLACE,
        child,
        AtomEnum::WM_TRANSIENT_FOR,
        AtomEnum::WINDOW,
        &[parent],
    ) {
        let _ = cookie.check();
    }
    let _ = connection.flush();
    if modal {
        let timer = executor.clone();
        executor
            .spawn(async move {
                // A window manager may map the transient after GPUI's first paint.
                for _ in 0..20 {
                    let present = connection
                        .get_window_attributes(child)
                        .ok()
                        .and_then(|cookie| cookie.reply().ok());
                    match present.map(|attributes| attributes.map_state) {
                        Some(x11rb::protocol::xproto::MapState::VIEWABLE) => {
                            request_modal(&connection, root, child);
                            break;
                        }
                        Some(_) => timer.timer(std::time::Duration::from_millis(25)).await,
                        None => break,
                    }
                }
            })
            .detach();
    }
}

fn request_modal(connection: &x11rb::rust_connection::RustConnection, root: u32, child: u32) {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask},
    };
    let atom = |name: &[u8]| Some(connection.intern_atom(false, name).ok()?.reply().ok()?.atom);
    if let (Some(state), Some(modal)) = (atom(b"_NET_WM_STATE"), atom(b"_NET_WM_STATE_MODAL")) {
        // EWMH: add one state, from an application, via the root window.
        let event = ClientMessageEvent::new(32, child, state, [1, modal, 0, 1, 0]);
        if let Ok(cookie) = connection.send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        ) {
            let _ = cookie.check();
        }
        let _ = connection.flush();
    }
}
