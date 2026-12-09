//! Attach a portal dialog to its requesting application's exported window.
use gpui::{Context, Window};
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
use x11rb::{
    connection::Connection as _,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask,
            MapState, PropMode,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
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
pub(super) use amplefile_core::identity::WINDOW_APP_ID as APP_ID;

/// GPUI 0.2.2 does not expose an X11 raw window handle. The chooser is
/// invoked from the focused file window, so use that window only if X11
/// confirms that it belongs to this process.
pub(super) fn active_x11_identifier() -> Option<String> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots[screen].root;
    let atom = |name: &[u8]| Some(connection.intern_atom(false, name).ok()?.reply().ok()?.atom);
    let property = |window, property, kind| {
        connection
            .get_property(false, window, property, kind, 0, 1)
            .ok()?
            .reply()
            .ok()?
            .value32()?
            .next()
    };
    let active = property(root, atom(b"_NET_ACTIVE_WINDOW")?, AtomEnum::WINDOW)
        .filter(|id| *id != 0)
        .or_else(|| Some(connection.get_input_focus().ok()?.reply().ok()?.focus))?;
    let owner = property(active, atom(b"_NET_WM_PID")?, AtomEnum::CARDINAL)?;
    (owner == std::process::id()).then(|| format!("x11:{active:x}"))
}

pub(super) struct X11Parent {
    connection: RustConnection,
    root: u32,
    parent: u32,
    pid_atom: u32,
    modal: bool,
}

impl X11Parent {
    pub fn watch(identifier: &str, modal: bool) -> Option<Self> {
        let id = identifier.strip_prefix("x11:")?;
        let id = id.strip_prefix("0x").unwrap_or(id);
        if id.is_empty() || id.len() > 8 {
            return None;
        }
        let parent = u32::from_str_radix(id, 16).ok().filter(|&id| id != 0)?;
        let (connection, screen) = x11rb::connect(None).ok()?;
        connection
            .get_window_attributes(parent)
            .ok()?
            .reply()
            .ok()?;
        let root = connection.setup().roots[screen].root;
        let pid_atom = connection
            .intern_atom(false, b"_NET_WM_PID")
            .ok()?
            .reply()
            .ok()?
            .atom;

        // GPUI 0.2.2 does not expose its X11Window's raw handle. Watch the
        // root before GPUI opens the chooser, so reparenting cannot obscure
        // the XID and WM_CLASS can identify the app from its first map.
        connection
            .change_window_attributes(
                root,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY),
            )
            .ok()?
            .check()
            .ok()?;
        Some(Self {
            connection,
            root,
            parent,
            pid_atom,
            modal,
        })
    }

    fn chooser_window(&self) -> Option<u32> {
        // GPUI has completed its window setup by the time it calls the view
        // constructor. This round trip delivers the pending CreateNotify.
        self.connection.sync().ok()?;
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            let Event::CreateNotify(created) = event else {
                continue;
            };
            let child = created.window;
            if created.parent != self.root || child == self.parent {
                continue;
            }
            let pid = self
                .connection
                .get_property(false, child, self.pid_atom, AtomEnum::CARDINAL, 0, 1)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .and_then(|reply| reply.value32()?.next());
            if pid != Some(std::process::id()) {
                continue;
            }
            let class = self
                .connection
                .get_property(false, child, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 40)
                .ok()
                .and_then(|cookie| cookie.reply().ok());
            if class.is_some_and(|reply| {
                reply.value.split(|&byte| byte == 0).nth(1) == Some(APP_ID.as_bytes())
            }) {
                return Some(child);
            }
        }
        None
    }

    pub fn attach<V: 'static>(self, window: &mut Window, cx: &mut Context<V>) {
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |_, _| {
            let timer = executor.clone();
            executor
                .spawn(async move {
                    let Some(child) = self.chooser_window() else {
                        return;
                    };
                    if !self
                        .connection
                        .change_property32(
                            PropMode::REPLACE,
                            child,
                            AtomEnum::WM_TRANSIENT_FOR,
                            AtomEnum::WINDOW,
                            &[self.parent],
                        )
                        .is_ok_and(|cookie| cookie.check().is_ok())
                        || !self.modal
                    {
                        return;
                    }
                    for _ in 0..20 {
                        let present = self
                            .connection
                            .get_window_attributes(child)
                            .ok()
                            .and_then(|cookie| cookie.reply().ok());
                        match present.map(|attributes| attributes.map_state) {
                            Some(MapState::VIEWABLE) => {
                                request_modal(&self.connection, self.root, child);
                                return;
                            }
                            Some(_) => timer.timer(std::time::Duration::from_millis(25)).await,
                            None => return,
                        }
                    }
                })
                .await;
        })
        .detach();
    }
}

fn request_modal(connection: &RustConnection, root: u32, child: u32) {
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
