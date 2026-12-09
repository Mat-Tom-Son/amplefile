//! Attach a portal dialog to its requesting application's exported window.
use gpui::{BackgroundExecutor, Context, Pixels, Point, Window};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::time::Duration;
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
pub(crate) fn active_x11_identifier() -> Option<String> {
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
    window: X11Window,
    parent: u32,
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
        let window = X11Window::watch()?;
        window
            .connection
            .get_window_attributes(parent)
            .ok()?
            .reply()
            .ok()?;
        Some(Self {
            window,
            parent,
            modal,
        })
    }

    pub fn attach<V: 'static>(self, window: &mut Window, cx: &mut Context<V>) {
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |_, _| {
            let timer = executor.clone();
            executor
                .spawn(async move {
                    let Some(child) = self.window.created(Some(self.parent)) else {
                        return;
                    };
                    if self
                        .window
                        .connection
                        .change_property32(
                            PropMode::REPLACE,
                            child,
                            AtomEnum::WM_TRANSIENT_FOR,
                            AtomEnum::WINDOW,
                            &[self.parent],
                        )
                        .is_ok_and(|cookie| cookie.check().is_ok())
                        && self.modal
                        && self.window.wait_for_map(child, &timer).await
                    {
                        self.window.request(child, b"_NET_WM_STATE", |connection| {
                            let modal = connection
                                .intern_atom(false, b"_NET_WM_STATE_MODAL")
                                .ok()?
                                .reply()
                                .ok()?
                                .atom;
                            Some([1, modal, 0, 1, 0])
                        });
                    }
                })
                .await;
        })
        .detach();
    }
}

pub(crate) struct X11Window {
    connection: RustConnection,
    root: u32,
    pid_atom: u32,
}

impl X11Window {
    pub fn watch() -> Option<Self> {
        let (connection, screen) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots[screen].root;
        let pid_atom = connection
            .intern_atom(false, b"_NET_WM_PID")
            .ok()?
            .reply()
            .ok()?
            .atom;

        // GPUI 0.2.2 does not expose its X11Window's raw handle. Watch the
        // root before GPUI opens the window so reparenting cannot obscure
        // the original XID.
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
            pid_atom,
        })
    }

    fn created(&self, excluded: Option<u32>) -> Option<u32> {
        // GPUI has completed its window setup by the time it calls the view
        // constructor. This round trip delivers the pending CreateNotify.
        self.connection.sync().ok()?;
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            let Event::CreateNotify(created) = event else {
                continue;
            };
            let child = created.window;
            if created.parent != self.root || Some(child) == excluded {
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

    async fn wait_for_map(&self, window: u32, executor: &BackgroundExecutor) -> bool {
        for _ in 0..20 {
            let attributes = self
                .connection
                .get_window_attributes(window)
                .ok()
                .and_then(|cookie| cookie.reply().ok());
            match attributes.map(|attributes| attributes.map_state) {
                Some(MapState::VIEWABLE) => return true,
                Some(_) => executor.timer(Duration::from_millis(25)).await,
                None => return false,
            }
        }
        false
    }

    fn request(
        &self,
        window: u32,
        name: &[u8],
        data: impl FnOnce(&RustConnection) -> Option<[u32; 5]>,
    ) -> Option<()> {
        let connection = &self.connection;
        let atom = connection.intern_atom(false, name).ok()?.reply().ok()?.atom;
        let event = ClientMessageEvent::new(32, window, atom, data(connection)?);
        connection
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .ok()?
            .check()
            .ok()
    }

    pub fn restore_position(
        self,
        origin: Point<Pixels>,
        scale: f32,
        executor: &BackgroundExecutor,
    ) {
        // Resolve the XID while this is still the window GPUI just created.
        let Some(window) = self.created(None) else {
            return;
        };
        let x = (f32::from(origin.x) * scale).round() as i32;
        let y = (f32::from(origin.y) * scale).round() as i32;
        let timer = executor.clone();
        executor
            .spawn(async move {
                if self.wait_for_map(window, &timer).await {
                    // The WM can choose the position on first map. Request the
                    // saved client origin after map, without changing its size.
                    let flags = 10 | (1 << 8) | (1 << 9) | (1 << 12); // StaticGravity, x, y, application
                    self.request(window, b"_NET_MOVERESIZE_WINDOW", |_| {
                        Some([flags, x as u32, y as u32, 0, 0])
                    });
                }
            })
            .detach();
    }
}
