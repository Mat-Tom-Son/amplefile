// Modified by AmpleFile. See PATCHES.md.

use super::XcbAtoms;
use crate::{
    FileDragImage, modifiers_from_xinput_info,
    platform::linux::file_drag::{FileDragData, GNOME_FILES, URI_LIST},
};
use anyhow::{Context as _, Result, ensure};
use std::{path::PathBuf, rc::Rc, time::Instant};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        shape::{self, ConnectionExt as _},
        xproto::{self, ConnectionExt as _},
    },
    wrapper::ConnectionExt as _,
    xcb_ffi::XCBConnection,
};

pub(super) enum DragEvent {
    Pass,
    Consume,
    End,
    EndAndPass,
    WaitForFinish,
    Local {
        window: u32,
        x: i16,
        y: i16,
        submit: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    window: u32,
    recipient: u32,
    version: u8,
}

#[derive(Default)]
enum Progress {
    #[default]
    Dragging,
    Released(u32),
    Dropped,
}

pub(super) struct OutgoingDrag {
    pub source: u32,
    pub generation: Instant,
    connection: Rc<XCBConnection>,
    root: u32,
    atoms: XcbAtoms,
    data: FileDragData,
    icon: Option<DragIcon>,
    target: Option<Target>,
    accepted: Option<bool>,
    progress: Progress,
    selection_owned: bool,
}

impl OutgoingDrag {
    pub(super) fn start(
        connection: Rc<XCBConnection>,
        atoms: XcbAtoms,
        source: u32,
        root: u32,
        paths: &[PathBuf],
        image: Option<&FileDragImage>,
    ) -> Result<Self> {
        let data = FileDragData::new(paths).context("invalid file drag paths")?;
        let max_bytes = connection.maximum_request_bytes().saturating_sub(64);
        ensure!(
            [URI_LIST, GNOME_FILES].iter().all(|mime| data
                .bytes(mime)
                .is_some_and(|bytes| bytes.len() <= max_bytes)),
            "file drag exceeds the X server property size"
        );
        connection
            .set_selection_owner(source, atoms.XdndSelection, CURRENT_TIME)?
            .check()?;
        ensure!(
            connection
                .get_selection_owner(atoms.XdndSelection)?
                .reply()?
                .owner
                == source,
            "could not own XdndSelection"
        );
        let icon = image.and_then(|image| DragIcon::new(connection.clone(), root, image).ok());
        let drag = Self {
            source,
            generation: Instant::now(),
            connection,
            root,
            atoms,
            data,
            icon,
            target: None,
            accepted: None,
            progress: Progress::Dragging,
            selection_owned: true,
        };
        drag.connection
            .change_property32(
                xproto::PropMode::REPLACE,
                source,
                atoms.XdndActionList,
                xproto::AtomEnum::ATOM,
                &[
                    atoms.XdndActionCopy,
                    atoms.XdndActionMove,
                    atoms.XdndActionLink,
                ],
            )?
            .check()?;
        Ok(drag)
    }

    pub(super) fn handle_event(&mut self, event: &Event, local: impl Fn(u32) -> bool) -> DragEvent {
        match event {
            Event::XinputMotion(event) if matches!(self.progress, Progress::Dragging) => {
                let (x, y) = ((event.root_x >> 16) as i16, (event.root_y >> 16) as i16);
                if let Some(icon) = &self.icon {
                    icon.move_to(x, y);
                }
                if let Some((window, x, y)) = self.position(x, y, event.time, event.mods, local) {
                    DragEvent::Local {
                        window,
                        x,
                        y,
                        submit: false,
                    }
                } else {
                    DragEvent::Consume
                }
            }
            Event::XinputButtonRelease(event)
                if event.detail == 1 && matches!(self.progress, Progress::Dragging) =>
            {
                self.icon.take();
                let (x, y) = ((event.root_x >> 16) as i16, (event.root_y >> 16) as i16);
                if let Some((window, x, y)) = self.position(x, y, event.time, event.mods, local) {
                    return DragEvent::Local {
                        window,
                        x,
                        y,
                        submit: true,
                    };
                }
                match (self.target, self.accepted) {
                    (Some(target), Some(true)) => self.drop_on(target, event.time),
                    (Some(_), None) => self.progress = Progress::Released(event.time),
                    _ => return DragEvent::EndAndPass,
                }
                DragEvent::WaitForFinish
            }
            Event::ClientMessage(event)
                if event.window == self.source
                    && (event.type_ == self.atoms.XdndStatus
                        || event.type_ == self.atoms.XdndFinished) =>
            {
                let [target_window, flags, _, _, action] = event.data.as_data32();
                let Some(target) = self.target.filter(|target| target.window == target_window)
                else {
                    return DragEvent::Consume;
                };
                if event.type_ == self.atoms.XdndFinished {
                    return if matches!(self.progress, Progress::Dropped) {
                        DragEvent::End
                    } else {
                        DragEvent::Consume
                    };
                }
                let accepted = flags & 1 != 0
                    && [
                        self.atoms.XdndActionCopy,
                        self.atoms.XdndActionMove,
                        self.atoms.XdndActionLink,
                    ]
                    .contains(&action);
                self.accepted = Some(accepted);
                if let Progress::Released(time) = self.progress {
                    if !accepted {
                        return DragEvent::End;
                    }
                    self.drop_on(target, time);
                }
                DragEvent::Consume
            }
            Event::SelectionRequest(event)
                if event.owner == self.source && event.selection == self.atoms.XdndSelection =>
            {
                self.serve(event);
                DragEvent::Consume
            }
            Event::SelectionClear(event)
                if event.owner == self.source && event.selection == self.atoms.XdndSelection =>
            {
                self.selection_owned = false;
                DragEvent::End
            }
            Event::UnmapNotify(event) if event.window == self.source => DragEvent::EndAndPass,
            _ => DragEvent::Pass,
        }
    }

    fn position(
        &mut self,
        x: i16,
        y: i16,
        time: u32,
        mods: x11rb::protocol::xinput::ModifierInfo,
        local: impl Fn(u32) -> bool,
    ) -> Option<(u32, i16, i16)> {
        let mut window = self.root;
        let mut destination = None;
        // The root's child may be a window-manager frame. Walk toward the
        // pointer and keep the deepest window that speaks XDND.
        for _ in 0..32 {
            let Some(reply) = self
                .connection
                .translate_coordinates(self.root, window, x, y)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
            else {
                break;
            };
            if local(window) {
                self.leave();
                return Some((window, reply.dst_x, reply.dst_y));
            }
            if window != self.root
                && let Some(target) = self.target_for(window)
            {
                destination = Some(target);
            }
            if reply.child == NONE || reply.child == window {
                break;
            }
            window = reply.child;
        }
        if destination != self.target {
            self.leave();
            if let Some(target) = destination {
                self.send(
                    target,
                    self.atoms.XdndEnter,
                    [
                        self.source,
                        u32::from(target.version) << 24,
                        self.atoms.TextUriList,
                        self.atoms.GnomeCopiedFiles,
                        NONE,
                    ],
                );
                self.target = Some(target);
            }
        }
        if let Some(target) = self.target {
            let modifiers = modifiers_from_xinput_info(mods);
            let action = if modifiers.alt || (modifiers.shift && modifiers.control) {
                self.atoms.XdndActionLink
            } else if modifiers.shift {
                self.atoms.XdndActionMove
            } else {
                self.atoms.XdndActionCopy
            };
            let position = (u32::from(x as u16) << 16) | u32::from(y as u16);
            self.send(
                target,
                self.atoms.XdndPosition,
                [self.source, 0, position, time, action],
            );
        }
        None
    }

    fn property(&self, window: u32, property: u32, ty: xproto::AtomEnum) -> Option<u32> {
        let reply = self
            .connection
            .get_property(false, window, property, ty, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        reply.value32()?.next()
    }

    fn target_for(&self, window: u32) -> Option<Target> {
        let recipient = self
            .property(window, self.atoms.XdndProxy, xproto::AtomEnum::WINDOW)
            .filter(|proxy| {
                self.property(*proxy, self.atoms.XdndProxy, xproto::AtomEnum::WINDOW)
                    == Some(*proxy)
            })
            .unwrap_or(window);
        let version = self.property(recipient, self.atoms.XdndAware, xproto::AtomEnum::ATOM)?;
        (version >= 3).then_some(Target {
            window,
            recipient,
            version: version.min(5) as u8,
        })
    }

    fn send(&self, target: Target, message: u32, data: [u32; 5]) {
        let event = xproto::ClientMessageEvent::new(32, target.window, message, data);
        let _ =
            self.connection
                .send_event(false, target.recipient, xproto::EventMask::NO_EVENT, event);
        let _ = self.connection.flush();
    }

    fn leave(&mut self) {
        if let Some(target) = self.target.take() {
            self.send(target, self.atoms.XdndLeave, [self.source, 0, 0, 0, 0]);
        }
        self.accepted = None;
    }

    fn drop_on(&mut self, target: Target, time: u32) {
        self.send(target, self.atoms.XdndDrop, [self.source, 0, time, 0, 0]);
        self.progress = Progress::Dropped;
    }

    fn serve(&self, request: &xproto::SelectionRequestEvent) {
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let target = request.target;
        let written = if target == self.atoms.TARGETS {
            self.connection
                .change_property32(
                    xproto::PropMode::REPLACE,
                    request.requestor,
                    property,
                    xproto::AtomEnum::ATOM,
                    &[
                        self.atoms.TARGETS,
                        self.atoms.TextUriList,
                        self.atoms.GnomeCopiedFiles,
                    ],
                )
                .ok()
                .is_some_and(|cookie| cookie.check().is_ok())
        } else {
            let mime = if target == self.atoms.TextUriList {
                URI_LIST
            } else if target == self.atoms.GnomeCopiedFiles {
                GNOME_FILES
            } else {
                ""
            };
            self.data.bytes(mime).is_some_and(|bytes| {
                self.connection
                    .change_property8(
                        xproto::PropMode::REPLACE,
                        request.requestor,
                        property,
                        target,
                        bytes,
                    )
                    .ok()
                    .is_some_and(|cookie| cookie.check().is_ok())
            })
        };
        let notification = xproto::SelectionNotifyEvent {
            response_type: xproto::SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target,
            property: if written { property } else { NONE },
        };
        let _ = self.connection.send_event(
            false,
            request.requestor,
            xproto::EventMask::NO_EVENT,
            notification,
        );
        let _ = self.connection.flush();
    }
}

impl Drop for OutgoingDrag {
    fn drop(&mut self) {
        if !matches!(self.progress, Progress::Dropped) {
            self.leave();
        }
        if self.selection_owned {
            let _ =
                self.connection
                    .set_selection_owner(NONE, self.atoms.XdndSelection, CURRENT_TIME);
        }
        let _ = self
            .connection
            .delete_property(self.source, self.atoms.XdndActionList);
        let _ = self.connection.flush();
    }
}

struct DragIcon {
    connection: Rc<XCBConnection>,
    window: u32,
    colormap: u32,
}

impl DragIcon {
    fn new(connection: Rc<XCBConnection>, root: u32, image: &FileDragImage) -> Result<Self> {
        let (width, height, mut pixels) = image.argb();
        let setup = connection.setup();
        let screen = setup
            .roots
            .iter()
            .find(|screen| screen.root == root)
            .context("X11 screen")?;
        let visual = screen
            .allowed_depths
            .iter()
            .find(|depth| depth.depth == 32)
            .and_then(|depth| {
                depth
                    .visuals
                    .iter()
                    .find(|visual| visual.class == xproto::VisualClass::TRUE_COLOR)
            })
            .context("X11 ARGB visual")?;
        let native_order = if cfg!(target_endian = "little") {
            xproto::ImageOrder::LSB_FIRST
        } else {
            xproto::ImageOrder::MSB_FIRST
        };
        if native_order != setup.image_byte_order {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.reverse();
            }
        }
        let visual = visual.visual_id;
        let colormap = connection.generate_id()?;
        let window = connection.generate_id()?;
        connection
            .create_colormap(xproto::ColormapAlloc::NONE, colormap, root, visual)?
            .check()?;
        let icon = Self {
            connection,
            window,
            colormap,
        };
        let c = &icon.connection;
        c.create_window(
            32,
            window,
            root,
            -256,
            -256,
            width,
            height,
            0,
            xproto::WindowClass::INPUT_OUTPUT,
            visual,
            &xproto::CreateWindowAux::new()
                .background_pixel(0)
                .border_pixel(0)
                .colormap(colormap)
                .override_redirect(1),
        )?
        .check()?;
        c.shape_rectangles(
            shape::SO::SET,
            shape::SK::INPUT,
            xproto::ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &[],
        )?
        .check()?;
        let gc = c.generate_id()?;
        c.create_gc(gc, window, &xproto::CreateGCAux::new())?
            .check()?;
        // Save the image as a background pixmap so exposure does not erase it.
        let pixmap = c.generate_id()?;
        c.create_pixmap(32, pixmap, window, width, height)?;
        c.put_image(
            xproto::ImageFormat::Z_PIXMAP,
            pixmap,
            gc,
            width,
            height,
            0,
            0,
            0,
            32,
            &pixels,
        )?;
        c.change_window_attributes(
            window,
            &xproto::ChangeWindowAttributesAux::new().background_pixmap(pixmap),
        )?;
        c.free_pixmap(pixmap)?;
        c.free_gc(gc)?;
        c.map_window(window)?;
        Ok(icon)
    }

    fn move_to(&self, x: i16, y: i16) {
        let _ = self.connection.configure_window(
            self.window,
            &xproto::ConfigureWindowAux::new()
                .x(i32::from(x) + 12)
                .y(i32::from(y) + 12)
                .stack_mode(xproto::StackMode::ABOVE),
        );
    }
}

impl Drop for DragIcon {
    fn drop(&mut self) {
        let _ = self.connection.destroy_window(self.window);
        let _ = self.connection.free_colormap(self.colormap);
        let _ = self.connection.flush();
    }
}
