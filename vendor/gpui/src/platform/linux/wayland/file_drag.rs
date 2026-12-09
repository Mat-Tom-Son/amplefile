// Modified by AmpleFile. See PATCHES.md.

use super::client::Globals;
use crate::{
    FileDragImage,
    platform::linux::file_drag::{FileDragData, GNOME_FILES, URI_LIST},
};
use std::{path::PathBuf, sync::Arc};
use wayland_client::{
    Proxy,
    backend::ObjectId,
    protocol::{
        wl_buffer, wl_data_device, wl_data_device_manager, wl_data_source, wl_shm, wl_surface,
    },
};

pub(super) struct OutgoingDrag {
    pub origin: ObjectId,
    pub source: wl_data_source::WlDataSource,
    _icon: Option<DragIcon>,
}

impl OutgoingDrag {
    pub(super) fn start(
        globals: &Globals,
        manager: &wl_data_device_manager::WlDataDeviceManager,
        device: &wl_data_device::WlDataDevice,
        origin: &wl_surface::WlSurface,
        serial: u32,
        paths: &[PathBuf],
        image: Option<&FileDragImage>,
    ) -> Option<Self> {
        let data = Arc::new(FileDragData::new(paths)?);
        let source = manager.create_data_source(&globals.qh, data);
        for mime in [URI_LIST, GNOME_FILES] {
            source.offer(mime.to_owned());
        }
        // Core Wayland provides copy, move and ask. Link has no wire value.
        use wl_data_device_manager::DndAction;
        source.set_actions(DndAction::Copy | DndAction::Move);

        let icon = image.and_then(|image| DragIcon::new(globals, image));
        device.start_drag(
            Some(&source),
            origin,
            icon.as_ref().map(|icon| &icon.surface),
            serial,
        );
        if let Some(icon) = &icon {
            icon.surface.attach(Some(&icon.buffer), 0, 0);
            icon.surface.damage(0, 0, i32::MAX, i32::MAX);
            icon.surface.commit();
        }
        Some(Self {
            origin: origin.id(),
            source,
            _icon: icon,
        })
    }
}

impl Drop for OutgoingDrag {
    fn drop(&mut self) {
        self.source.destroy();
    }
}

struct DragIcon {
    surface: wl_surface::WlSurface,
    buffer: wl_buffer::WlBuffer,
}

impl DragIcon {
    #[cfg(target_os = "linux")]
    fn new(globals: &Globals, image: &FileDragImage) -> Option<Self> {
        use std::{
            fs::File,
            io::Write,
            os::fd::{AsFd, FromRawFd},
        };

        let fd = unsafe { libc::memfd_create(c"gpui-drag-icon".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        // memfd_create returned a fresh descriptor owned by this process.
        let mut file = unsafe { File::from_raw_fd(fd) };
        let (width, height, pixels) = image.argb();
        file.write_all(&pixels).ok()?;
        let pool = globals
            .shm
            .create_pool(file.as_fd(), pixels.len() as i32, &globals.qh, ());
        let buffer = pool.create_buffer(
            0,
            width.into(),
            height.into(),
            i32::from(width) * 4,
            wl_shm::Format::Argb8888,
            &globals.qh,
            (),
        );
        pool.destroy();
        let surface = globals.compositor.create_surface(&globals.qh, ());
        Some(Self { surface, buffer })
    }

    #[cfg(not(target_os = "linux"))]
    fn new(_globals: &Globals, _image: &FileDragImage) -> Option<Self> {
        None
    }
}

impl Drop for DragIcon {
    fn drop(&mut self) {
        self.surface.destroy();
        self.buffer.destroy();
    }
}
