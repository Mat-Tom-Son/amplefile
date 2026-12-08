//! Use the focused application's actual seat and normal wl_data_device selection.
//! The listener keeps only input serials. The compositor confines input to this
//! client. Reading the file selection is an explicit Paste operation.
use super::{Files, MAX_BYTES, TIMEOUT, read_files, too_large};
use rustix::{
    event::{PollFd, PollFlags, poll},
    pipe::{PipeFlags, pipe_with},
};
use std::{
    ffi::c_void,
    fs::File,
    io::{self, Read, Write},
    os::fd::{AsFd, OwnedFd},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_callback, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source,
        wl_keyboard, wl_pointer, wl_registry, wl_seat,
    },
};
type Formats = Vec<(&'static str, Arc<[u8]>)>;
type Offer = wl_data_offer::WlDataOffer;
type Source = wl_data_source::WlDataSource;
#[derive(Default)]
struct SeatState {
    serial: Option<u32>,
    focused: bool,
    offer: Option<Offer>,
    generation: u64,
    source: Option<(Source, Option<String>)>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
}
#[derive(Default)]
struct Shared {
    seat: Mutex<SeatState>,
    stopped: AtomicBool,
    sending: Arc<AtomicUsize>,
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
struct Listener(Arc<Shared>);
pub struct Wayland {
    conn: Connection,
    handle: QueueHandle<Listener>,
    shared: Arc<Shared>,
    device: wl_data_device::WlDataDevice,
    manager: wl_data_device_manager::WlDataDeviceManager,
    thread: Option<thread::JoinHandle<()>>,
}
impl Wayland {
    /// # Safety
    /// `display` is the live wl_display of this application. The owner must
    /// drop this service and join its event listener before closing that display.
    pub unsafe fn from_display(display: *mut c_void) -> io::Result<Self> {
        let conn = Connection::from_backend(unsafe {
            wayland_backend::client::Backend::from_foreign_display(display.cast())
        });
        Self::new(conn)
    }
    pub fn new(conn: Connection) -> io::Result<Self> {
        let (globals, mut queue) =
            registry_queue_init::<Listener>(&conn).map_err(io::Error::other)?;
        let handle = queue.handle();
        let manager = globals
            .bind::<wl_data_device_manager::WlDataDeviceManager, _, _>(&handle, 1..=3, ())
            .map_err(io::Error::other)?;
        let seat = globals
            .bind::<wl_seat::WlSeat, _, _>(&handle, 1..=7, ())
            .map_err(io::Error::other)?;
        let device = manager.get_data_device(&seat, &handle, ());
        let shared = Arc::new(Shared::default());
        let mut listener = Listener(shared.clone());
        queue.roundtrip(&mut listener).map_err(io::Error::other)?;
        let thread = thread::Builder::new()
            .name("Wayland file selection".into())
            .spawn(move || {
                while !listener.0.stopped.load(Ordering::Acquire) {
                    if queue.blocking_dispatch(&mut listener).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            conn,
            handle,
            shared,
            manager,
            device,
            thread: Some(thread),
        })
    }
    fn sync(&self) -> io::Result<()> {
        let (send, wait) = mpsc::sync_channel(1);
        self.conn.display().sync(&self.handle, Some(send));
        self.conn.flush().map_err(io::Error::other)?;
        wait.recv_timeout(TIMEOUT).map_err(io::Error::other)
    }
    pub fn write(&self, files: &Files, only_if_owned: Option<&str>) -> io::Result<()> {
        self.write_formats(files.formats()?, files.token.clone(), only_if_owned)
    }
    pub fn write_png(&self, bytes: Vec<u8>) -> io::Result<()> {
        self.write_formats(vec![("image/png", bytes.into())], None, None)
    }
    fn write_formats(
        &self,
        formats: Formats,
        token: Option<String>,
        only_if_owned: Option<&str>,
    ) -> io::Result<()> {
        self.sync()?;
        let mut seat = lock(&self.shared.seat);
        if only_if_owned.is_some_and(|k| {
            !seat
                .source
                .as_ref()
                .is_some_and(|(_, s)| s.as_deref() == Some(k))
        }) {
            return Ok(());
        }
        let serial = seat
            .serial
            .filter(|_| seat.focused)
            .ok_or_else(|| io::Error::other("Focus the file window before copying."))?;
        let source = self.manager.create_data_source(&self.handle, formats);
        for (name, _) in source
            .data::<Formats>()
            .expect("The source was created with Formats data")
        {
            if *name != "UTF8_STRING" {
                source.offer((*name).into());
            }
        }
        self.device.set_selection(Some(&source), serial);
        seat.source = Some((source, token));
        self.conn.flush().map_err(io::Error::other)
    }
    pub fn clear_if_owned(&self, token: &str) -> io::Result<()> {
        self.sync()?;
        let mut seat = lock(&self.shared.seat);
        if !seat
            .source
            .as_ref()
            .is_some_and(|(_, s)| s.as_deref() == Some(token))
        {
            return Ok(());
        }
        if let Some(serial) = seat.serial.filter(|_| seat.focused) {
            self.device.set_selection(None, serial);
            self.conn.flush().map_err(io::Error::other)?;
        }
        // A background window has no serial. Keep the source alive until the
        // compositor cancels it. The desktop remembers the consumed token.
        if seat.focused {
            seat.source = None;
        }
        Ok(())
    }
    pub fn clear_reviewed(&self, generation: u64) -> io::Result<()> {
        self.sync()?;
        let seat = lock(&self.shared.seat);
        if seat.generation == generation
            && let Some(serial) = seat.serial.filter(|_| seat.focused)
        {
            self.device.set_selection(None, serial);
            self.conn.flush().map_err(io::Error::other)?;
        }
        Ok(())
    }
    pub fn read(&self) -> io::Result<(Files, u64)> {
        self.sync()?;
        let (offer, generation) = {
            let seat = lock(&self.shared.seat);
            if !seat.focused {
                return Err(io::Error::other("Focus the file window before pasting."));
            }
            let Some(o) = seat.offer.clone() else {
                return Ok((Files::default(), seat.generation));
            };
            (o, seat.generation)
        };
        let deadline = Instant::now() + TIMEOUT;
        let out = read_files(|name| {
            if !lock(
                offer
                    .data::<MimeList>()
                    .expect("Wayland offers are registered with a MimeList"),
            )
            .iter()
            .any(|m| m == name)
            {
                return Ok(None);
            }
            let (r, w) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK)?;
            offer.receive(name.into(), w.as_fd());
            drop(w);
            self.conn.flush().map_err(io::Error::other)?;
            let mut input = File::from(r);
            let mut out = Vec::new();
            let mut buf = [0u8; 16384];
            loop {
                match input.read(&mut buf) {
                    Ok(0) => return Ok(Some(out)),
                    Ok(n) => {
                        if out.len() + n > MAX_BYTES {
                            return Err(too_large());
                        }
                        out.extend_from_slice(&buf[..n]);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        wait_fd(&input, PollFlags::IN, deadline)?
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
        })?;
        self.sync()?;
        if !lock(&self.shared.seat)
            .offer
            .as_ref()
            .is_some_and(|v| v == &offer)
        {
            return Err(io::Error::other(
                "The clipboard changed while reading files.",
            ));
        }
        Ok((out, generation))
    }
}
impl Drop for Wayland {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.conn
            .display()
            .sync(&self.handle, None::<mpsc::SyncSender<()>>);
        let _ = self.conn.flush();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Some((source, _)) = lock(&self.shared.seat).source.take() {
            source.destroy()
        }
        if self.device.version() >= 2 {
            self.device.release()
        }
    }
}
type MimeList = Mutex<Vec<String>>;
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
delegate_noop!(Listener:wl_data_device_manager::WlDataDeviceManager);
impl Dispatch<wl_callback::WlCallback, Option<mpsc::SyncSender<()>>> for Listener {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        data: &Option<mpsc::SyncSender<()>>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(tx) = data {
            let _ = tx.try_send(());
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for Listener {
    fn event(
        s: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            let mut state = lock(&s.0.seat);
            if caps.contains(wl_seat::Capability::Keyboard) {
                state
                    .keyboard
                    .get_or_insert_with(|| seat.get_keyboard(q, ()));
            } else if let Some(k) = state.keyboard.take() {
                state.focused = false;
                state.serial = None;
                if k.version() >= 3 {
                    k.release()
                }
            }
            if caps.contains(wl_seat::Capability::Pointer) {
                state.pointer.get_or_insert_with(|| seat.get_pointer(q, ()));
            } else if let Some(p) = state.pointer.take()
                && p.version() >= 3
            {
                p.release()
            }
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for Listener {
    fn event(
        s: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut state = lock(&s.0.seat);
        match event {
            wl_keyboard::Event::Enter { serial, .. } => {
                state.focused = true;
                state.serial = Some(serial);
            }
            wl_keyboard::Event::Leave { .. } => {
                state.focused = false;
                state.serial = None;
            }
            wl_keyboard::Event::Key { serial, .. } if state.focused => state.serial = Some(serial),
            _ => (),
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for Listener {
    fn event(
        s: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button { serial, .. } = event {
            let mut seat = lock(&s.0.seat);
            if seat.focused {
                seat.serial = Some(serial)
            }
        }
    }
}
impl Dispatch<wl_data_device::WlDataDevice, ()> for Listener {
    event_created_child!(Listener,wl_data_device::WlDataDevice,[wl_data_device::EVT_DATA_OFFER_OPCODE => (Offer,MimeList::default())]);
    fn event(
        s: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Selection { id } => {
                let mut seat = lock(&s.0.seat);
                seat.generation = seat.generation.wrapping_add(1);
                let old = std::mem::replace(&mut seat.offer, id);
                if let Some(o) = old {
                    o.destroy()
                }
            }
            // This seat binding serves the clipboard, never a drag destination.
            wl_data_device::Event::Enter { id: Some(o), .. } => o.destroy(),
            _ => (),
        }
    }
}
impl Dispatch<Offer, MimeList> for Listener {
    fn event(
        _: &mut Self,
        _: &Offer,
        event: wl_data_offer::Event,
        data: &MimeList,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && [
                super::URI,
                super::GNOME,
                super::KDE,
                super::TEXT,
                super::TOKEN,
                "text/plain",
                "UTF8_STRING",
            ]
            .contains(&mime_type.as_str())
        {
            let mut list = lock(data);
            if !list.contains(&mime_type) {
                list.push(mime_type);
            }
        }
    }
}
fn wait_fd(fd: &impl AsFd, flags: PollFlags, deadline: Instant) -> io::Result<()> {
    let left = deadline
        .checked_duration_since(Instant::now())
        .ok_or(io::ErrorKind::TimedOut)?;
    let timeout = left.try_into().map_err(io::Error::other)?;
    if poll(&mut [PollFd::new(fd, flags)], Some(&timeout))? == 0 {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(())
    }
}
fn transmit(fd: OwnedFd, bytes: &[u8]) -> io::Result<()> {
    let mut f = File::from(fd);
    rustix::fs::fcntl_setfl(
        &f,
        rustix::fs::fcntl_getfl(&f)? | rustix::fs::OFlags::NONBLOCK,
    )?;
    let deadline = Instant::now() + TIMEOUT;
    let mut remaining = bytes;
    while !remaining.is_empty() {
        match f.write(remaining) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => remaining = &remaining[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                wait_fd(&f, PollFlags::OUT, deadline)?
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
impl Dispatch<Source, Formats> for Listener {
    fn event(
        s: &mut Self,
        source: &Source,
        event: wl_data_source::Event,
        data: &Formats,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Cancelled => {
                let mut state = lock(&s.0.seat);
                if state.source.as_ref().is_some_and(|(v, _)| v == source) {
                    state.source = None;
                }
                source.destroy();
            }
            wl_data_source::Event::Send { mime_type, fd } => {
                if let Some((_, bytes)) = data.iter().find(|(k, _)| *k == mime_type) {
                    let count = s.0.sending.clone();
                    if count
                        .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |n| {
                            (n < 16).then_some(n + 1)
                        })
                        .is_err()
                    {
                        return;
                    }
                    let bytes = bytes.clone();
                    let counter = count.clone();
                    let started = thread::Builder::new()
                        .name("Wayland file clipboard transfer".into())
                        .spawn(move || {
                            let _ = transmit(fd, &bytes);
                            counter.fetch_sub(1, Ordering::Release);
                        });
                    if started.is_err() {
                        count.fetch_sub(1, Ordering::Release);
                    }
                }
            }
            _ => (),
        }
    }
}
