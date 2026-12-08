//! Create the calling application's real mapped surface and export it through
//! xdg-foreign on the private compositor.
use std::{io, os::fd::AsFd};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface},
};
use wayland_protocols::xdg::{
    foreign::zv2::client::{zxdg_exported_v2, zxdg_exporter_v2},
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};
pub struct Parent {
    _connection: Connection,
    _queue: wayland_client::EventQueue<Events>,
    pub handle: String,
}
#[derive(Default)]
struct Events {
    configured: bool,
    handle: Option<String>,
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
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
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Events {
    fn event(
        _: &mut Self,
        proxy: &xdg_wm_base::XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            proxy.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for Events {
    fn event(
        state: &mut Self,
        p: &xdg_surface::XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            p.ack_configure(serial);
            state.configured = true;
        }
    }
}
impl Dispatch<zxdg_exported_v2::ZxdgExportedV2, ()> for Events {
    fn event(
        state: &mut Self,
        _: &zxdg_exported_v2::ZxdgExportedV2,
        e: zxdg_exported_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_exported_v2::Event::Handle { handle } = e {
            state.handle = Some(handle);
        }
    }
}
delegate_noop!(Events: ignore wl_buffer::WlBuffer);
delegate_noop!(Events: ignore wl_shm::WlShm);
delegate_noop!(Events: wl_shm_pool::WlShmPool);
delegate_noop!(Events: wl_compositor::WlCompositor);
delegate_noop!(Events: ignore wl_surface::WlSurface);
delegate_noop!(Events: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(Events: zxdg_exporter_v2::ZxdgExporterV2);
impl Parent {
    pub fn open() -> io::Result<Self> {
        let conn = Connection::connect_to_env().map_err(io::Error::other)?;
        let (globals, mut queue) =
            registry_queue_init::<Events>(&conn).map_err(io::Error::other)?;
        let q = queue.handle();
        let compositor: wl_compositor::WlCompositor =
            globals.bind(&q, 1..=4, ()).map_err(io::Error::other)?;
        let wm: xdg_wm_base::XdgWmBase = globals.bind(&q, 1..=1, ()).map_err(io::Error::other)?;
        let shm: wl_shm::WlShm = globals.bind(&q, 1..=1, ()).map_err(io::Error::other)?;
        let exporter: zxdg_exporter_v2::ZxdgExporterV2 =
            globals.bind(&q, 1..=1, ()).map_err(io::Error::other)?;
        let mut events = Events::default();
        let surface = compositor.create_surface(&q, ());
        let xdg = wm.get_xdg_surface(&surface, &q, ());
        let top = xdg.get_toplevel(&q, ());
        top.set_title("Test caller".into());
        surface.commit();
        while !events.configured {
            queue
                .blocking_dispatch(&mut events)
                .map_err(io::Error::other)?;
        }
        let file = tempfile::tempfile()?;
        file.set_len(64 * 64 * 4)?;
        let pool = shm.create_pool(file.as_fd(), 64 * 64 * 4, &q, ());
        let buffer = pool.create_buffer(0, 64, 64, 64 * 4, wl_shm::Format::Xrgb8888, &q, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        let _exported = exporter.export_toplevel(&surface, &q, ());
        while events.handle.is_none() {
            queue
                .blocking_dispatch(&mut events)
                .map_err(io::Error::other)?;
        }
        Ok(Self {
            _connection: conn,
            _queue: queue,
            handle: format!(
                "wayland:{}",
                events
                    .handle
                    .expect("The event loop waits for a Wayland export handle")
            ),
        })
    }
}
