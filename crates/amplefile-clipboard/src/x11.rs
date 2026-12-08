//! ICCCM selection exchange from the released AmpleFile Rust X11 helper.
//! One worker serves an active selection until another client takes ownership.
use super::{Files, MAX_BYTES, TIMEOUT, read_files, too_large};
use rustix::event::{PollFd, PollFlags, poll};
use std::{
    io,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent,
    Timestamp, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        TIMESTAMP,
        MULTIPLE,
        INCR,
        ATOM_PAIR,
        UTF8_STRING,
        TEXT,
        AMPLEFILE_CLIPBOARD_TIME: b"_AMPLEFILE_CLIPBOARD_TIME",
        AMPLEFILE_CLIPBOARD_READ: b"_AMPLEFILE_CLIPBOARD_READ",
    }
}

const TRANSFER_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TRANSFERS: usize = 16;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
#[derive(Default)]
pub struct X11 {
    owner: Mutex<Option<(Window, String)>>,
    changes: Mutex<Option<SelectionChanges>>,
}
/// GTK can use the same owner window for a new Cut and return zero for
/// TIMESTAMP. XFixes reports each acquisition, including those from the same
/// window. Only selection ownership is observed, never clipboard contents.
struct SelectionChanges {
    conn: RustConnection,
    clipboard: Atom,
    owner: Window,
    generation: u64,
}
impl SelectionChanges {
    fn new() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
        conn.xfixes_query_version(5, 0)?.reply()?;
        conn.xfixes_select_selection_input(
            conn.setup().roots[screen].root,
            clipboard,
            SelectionEventMask::SET_SELECTION_OWNER
                | SelectionEventMask::SELECTION_WINDOW_DESTROY
                | SelectionEventMask::SELECTION_CLIENT_CLOSE,
        )?
        .check()?;
        let owner = conn.get_selection_owner(clipboard)?.reply()?.owner;
        Ok(Self {
            conn,
            clipboard,
            owner,
            generation: 1,
        })
    }
    fn current(&mut self) -> Result<(u64, Window)> {
        self.conn.get_input_focus()?.reply()?;
        while let Some(event) = self.conn.poll_for_event()? {
            if let Event::XfixesSelectionNotify(change) = event {
                self.generation = self.generation.wrapping_add(1);
                self.owner = change.owner;
            }
        }
        Ok((self.generation, self.owner))
    }
    fn clear_reviewed(&mut self, expected: u64) -> Result<()> {
        // Check and relinquish under the same grab. Generation distinguishes
        // even two acquisitions by one clipboard manager in one millisecond.
        self.conn.grab_server()?.check()?;
        let result = (|| -> Result<()> {
            let (generation, owner) = self.current()?;
            if owner != NONE && generation == expected {
                self.conn
                    .set_selection_owner(NONE, self.clipboard, CURRENT_TIME)?
                    .check()?;
            }
            Ok(())
        })();
        self.conn.ungrab_server()?.check()?;
        result
    }
}
impl X11 {
    pub fn write(&self, files: &Files, only_if_owned: Option<&str>) -> io::Result<()> {
        self.write_inner(files.formats()?, files.token.clone(), only_if_owned)
            .map_err(io::Error::other)
    }
    pub fn write_png(&self, bytes: Vec<u8>) -> io::Result<()> {
        self.write_inner(vec![("image/png", bytes.into())], None, None)
            .map_err(io::Error::other)
    }
    fn write_inner(
        &self,
        entries: Vec<(&str, Arc<[u8]>)>,
        token: Option<String>,
        only_if_owned: Option<&str>,
    ) -> Result<()> {
        let (conn, screen) = x11rb::connect(None)?;
        let atoms = Atoms::new(&conn)?.reply()?;
        let mut offers = Vec::new();
        for (name, data) in entries {
            let target = conn.intern_atom(false, name.as_bytes())?.reply()?.atom;
            offers.push(Offer {
                target,
                kind: target,
                data,
            });
        }
        let mut owner = self.owner.lock().unwrap_or_else(|e| e.into_inner());
        let window = create_window(&conn, screen)?;
        let acquired = server_time(
            &conn,
            window,
            atoms.AMPLEFILE_CLIPBOARD_TIME,
            Instant::now() + TIMEOUT,
        )?;
        // The connection is private to this call; dropping it also releases the short X server grab.
        if let Some(token) = only_if_owned {
            conn.grab_server()?;
            let current = conn.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner;
            if !owner
                .as_ref()
                .is_some_and(|(w, t)| *w == current && t == token)
            {
                return Ok(());
            }
        }
        conn.set_selection_owner(window, atoms.CLIPBOARD, acquired)?;
        if conn.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner != window {
            return Err("The clipboard changed before Copy finished.".into());
        }
        if only_if_owned.is_some() {
            conn.ungrab_server()?;
            conn.flush()?;
        }
        *owner = token.map(|k| (window, k));
        thread::Builder::new()
            .name("X11 file selection".into())
            .spawn(move || {
                let _ = serve(conn, atoms, offers, acquired);
            })?;
        Ok(())
    }
    /// Relinquish only the exact selection we published. A new owner may
    /// have copied unrelated data while a file operation was in progress.
    pub fn clear_if_owned(&self, token: &str) -> io::Result<()> {
        (|| -> Result<()> {
            let mut owner = self.owner.lock().unwrap_or_else(|e| e.into_inner());
            let Some((ours, saved)) = owner.as_ref() else {
                return Ok(());
            };
            if saved != token {
                return Ok(());
            }
            let (conn, _) = x11rb::connect(None)?;
            let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
            conn.grab_server()?;
            if conn.get_selection_owner(clipboard)?.reply()?.owner == *ours {
                conn.set_selection_owner(NONE, clipboard, CURRENT_TIME)?
                    .check()?;
            }
            *owner = None;
            conn.ungrab_server()?;
            conn.flush()?;
            Ok(())
        })()
        .map_err(io::Error::other)
    }
    pub fn clear_reviewed(&self, generation: u64) -> io::Result<()> {
        let mut changes = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(changes) = changes.as_mut() {
            changes
                .clear_reviewed(generation)
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
    pub fn read(&self) -> io::Result<(Files, u64)> {
        (|| -> Result<(Files, u64)> {
            let (conn, screen) = x11rb::connect(None)?;
            let atoms = Atoms::new(&conn)?.reply()?;
            let mut changes = self.changes.lock().unwrap_or_else(|e| e.into_inner());
            let changes = match changes.as_mut() {
                Some(changes) => changes,
                None => changes.insert(SelectionChanges::new()?),
            };
            let (stamp, owner) = changes.current()?;
            if owner == NONE {
                return Ok((Files::default(), stamp));
            }
            let window = create_window(&conn, screen)?;
            let expiry = Instant::now() + TIMEOUT;
            let files = read_files(|name| {
                let atom = conn
                    .intern_atom(false, name.as_bytes())
                    .map_err(io::Error::other)?
                    .reply()
                    .map_err(io::Error::other)?
                    .atom;
                fetch(
                    &conn,
                    &atoms,
                    window,
                    atom,
                    atoms.AMPLEFILE_CLIPBOARD_READ,
                    expiry,
                )
                .map_err(io::Error::other)
            })?;
            if changes.current()? != (stamp, owner) {
                return Err("The clipboard changed while reading files.".into());
            }
            Ok((files, stamp))
        })()
        .map_err(io::Error::other)
    }
}
fn next_event(conn: &RustConnection, deadline: Instant) -> Result<Event> {
    loop {
        if let Some(e) = conn.poll_for_event()? {
            return Ok(e);
        }
        let timeout = deadline
            .checked_duration_since(Instant::now())
            .ok_or("The clipboard owner did not answer in time.")?
            .try_into()?;
        if poll(
            &mut [PollFd::new(conn.stream(), PollFlags::IN)],
            Some(&timeout),
        )? == 0
        {
            return Err("The clipboard owner did not answer in time.".into());
        }
    }
}
struct Offer {
    target: Atom,
    /// The property type the bytes are sent as: the target itself, or `UTF8_STRING` for `TEXT`.
    kind: Atom,
    data: Arc<[u8]>,
}

struct Transfer {
    window: Window,
    property: Atom,
    kind: Atom,
    data: Arc<[u8]>,
    offset: usize,
    started: Instant,
}

fn serve(
    conn: RustConnection,
    atoms: Atoms,
    offers: Vec<Offer>,
    acquired: Timestamp,
) -> Result<()> {
    let expiry = Instant::now() + Duration::from_secs(24 * 3600);
    let chunk = (conn.maximum_request_bytes() / 4).clamp(4096, 256 * 1024);
    let mut transfers: Vec<Transfer> = Vec::new();
    loop {
        let event = next_event(&conn, expiry)?;
        transfers.retain(|transfer| transfer.started.elapsed() < TRANSFER_TIMEOUT);
        match event {
            Event::SelectionClear(clear) if clear.selection == atoms.CLIPBOARD => return Ok(()),
            Event::SelectionRequest(request) => {
                answer(
                    &conn,
                    &atoms,
                    &offers,
                    acquired,
                    chunk,
                    &mut transfers,
                    &request,
                )?;
            }
            Event::PropertyNotify(notify) if notify.state == Property::DELETE => {
                if let Some(index) = transfers.iter().position(|transfer| {
                    transfer.window == notify.window && transfer.property == notify.atom
                }) {
                    let transfer = &mut transfers[index];
                    let end = (transfer.offset + chunk).min(transfer.data.len());
                    let piece = &transfer.data[transfer.offset..end];
                    conn.change_property8(
                        PropMode::REPLACE,
                        transfer.window,
                        transfer.property,
                        transfer.kind,
                        piece,
                    )?;
                    if piece.is_empty() {
                        let window = transfer.window;
                        transfers.remove(index);
                        if !transfers.iter().any(|other| other.window == window) {
                            conn.change_window_attributes(
                                window,
                                &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
                            )?;
                        }
                    } else {
                        transfer.offset = end;
                        transfer.started = Instant::now();
                    }
                    conn.flush()?;
                }
            }
            Event::DestroyNotify(destroyed) => {
                transfers.retain(|transfer| transfer.window != destroyed.window)
            }
            // A requestor that vanished mid-reply makes its property writes fail; nothing else depends on them.
            _ => {}
        }
    }
}

fn create_window(conn: &RustConnection, screen_number: usize) -> Result<Window> {
    let window = conn.generate_id()?;
    let root = conn.setup().roots[screen_number].root;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        root,
        -10,
        -10,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    Ok(window)
}

/// A real server timestamp, as ICCCM asks owners to use: the time of a zero-length property append.
fn server_time(
    conn: &RustConnection,
    window: Window,
    property: Atom,
    limit: Instant,
) -> Result<Timestamp> {
    conn.change_property8(PropMode::APPEND, window, property, AtomEnum::STRING, &[])?;
    conn.flush()?;
    loop {
        if let Event::PropertyNotify(notify) = next_event(conn, limit)?
            && notify.window == window
            && notify.atom == property
        {
            return Ok(notify.time);
        }
    }
}

/// Answers one conversion request, then tells the requestor.
fn answer(
    conn: &RustConnection,
    atoms: &Atoms,
    offers: &[Offer],
    acquired: Timestamp,
    chunk: usize,
    transfers: &mut Vec<Transfer>,
    request: &SelectionRequestEvent,
) -> Result<()> {
    // Obsolete clients name no property and expect the target's name to be used.
    let property = if request.property == NONE {
        request.target
    } else {
        request.property
    };
    let current = request.time == CURRENT_TIME || request.time >= acquired;
    let converted = request.selection == atoms.CLIPBOARD
        && current
        && if request.target == atoms.MULTIPLE {
            request.property != NONE
                && convert_multiple(
                    conn,
                    atoms,
                    offers,
                    acquired,
                    chunk,
                    request.requestor,
                    property,
                )?
        } else {
            convert(
                conn,
                atoms,
                offers,
                acquired,
                chunk,
                Some(transfers),
                request.requestor,
                request.target,
                property,
            )?
        };
    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: request.time,
        requestor: request.requestor,
        selection: request.selection,
        target: request.target,
        property: if converted { property } else { NONE },
    };
    conn.send_event(false, request.requestor, EventMask::NO_EVENT, notify)?;
    conn.flush()?;
    Ok(())
}

/// Writes one target to the requestor's property; large data starts an incremental transfer when `transfers` allows it.
#[allow(clippy::too_many_arguments)]
fn convert(
    conn: &RustConnection,
    atoms: &Atoms,
    offers: &[Offer],
    acquired: Timestamp,
    chunk: usize,
    transfers: Option<&mut Vec<Transfer>>,
    requestor: Window,
    target: Atom,
    property: Atom,
) -> Result<bool> {
    if target == atoms.TARGETS {
        let mut list = vec![atoms.TARGETS, atoms.TIMESTAMP, atoms.MULTIPLE];
        list.extend(offers.iter().map(|offer| offer.target));
        conn.change_property32(
            PropMode::REPLACE,
            requestor,
            property,
            AtomEnum::ATOM,
            &list,
        )?;
        return Ok(true);
    }
    if target == atoms.TIMESTAMP {
        conn.change_property32(
            PropMode::REPLACE,
            requestor,
            property,
            AtomEnum::INTEGER,
            &[acquired],
        )?;
        return Ok(true);
    }
    let Some(offer) = offers.iter().find(|offer| offer.target == target) else {
        return Ok(false);
    };
    if offer.data.len() <= chunk {
        conn.change_property8(
            PropMode::REPLACE,
            requestor,
            property,
            offer.kind,
            &offer.data,
        )?;
        return Ok(true);
    }
    let Some(transfers) = transfers else {
        return Ok(false);
    };
    if transfers.len() >= MAX_TRANSFERS {
        return Ok(false);
    }
    transfers.retain(|transfer| !(transfer.window == requestor && transfer.property == property));
    conn.change_window_attributes(
        requestor,
        &ChangeWindowAttributesAux::new()
            .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
    )?;
    conn.change_property32(
        PropMode::REPLACE,
        requestor,
        property,
        atoms.INCR,
        &[offer.data.len() as u32],
    )?;
    transfers.push(Transfer {
        window: requestor,
        property,
        kind: offer.kind,
        data: offer.data.clone(),
        offset: 0,
        started: Instant::now(),
    });
    Ok(true)
}

/// ICCCM `MULTIPLE`: an `ATOM_PAIR` list of (target, property); failed pairs are rewritten with `None`.
fn convert_multiple(
    conn: &RustConnection,
    atoms: &Atoms,
    offers: &[Offer],
    acquired: Timestamp,
    chunk: usize,
    requestor: Window,
    property: Atom,
) -> Result<bool> {
    let reply = conn
        .get_property(false, requestor, property, AtomEnum::ANY, 0, 1024)?
        .reply()?;
    let Some(values) = reply.value32() else {
        return Ok(false);
    };
    let mut pairs: Vec<u32> = values.collect();
    let mut changed = false;
    for pair in pairs.chunks_mut(2) {
        if pair.len() < 2
            || pair[0] == atoms.MULTIPLE
            || pair[1] == NONE
            || !convert(
                conn, atoms, offers, acquired, chunk, None, requestor, pair[0], pair[1],
            )?
        {
            pair[0] = NONE;
            changed = true;
        }
    }
    if changed {
        conn.change_property32(PropMode::REPLACE, requestor, property, reply.type_, &pairs)?;
    }
    Ok(true)
}

/// Converts the clipboard to one target; `None` when the owner refuses or there is no owner.
fn fetch(
    conn: &RustConnection,
    atoms: &Atoms,
    window: Window,
    target: Atom,
    property: Atom,
    limit: Instant,
) -> Result<Option<Vec<u8>>> {
    conn.delete_property(window, property)?;
    conn.convert_selection(window, atoms.CLIPBOARD, target, property, CURRENT_TIME)?;
    conn.flush()?;
    loop {
        if let Event::SelectionNotify(notify) = next_event(conn, limit)? {
            if notify.requestor != window || notify.selection != atoms.CLIPBOARD {
                continue;
            }
            if notify.property == NONE {
                return Ok(None);
            }
            let (kind, first) = take_property(conn, window, property)?;
            if kind != atoms.INCR {
                return Ok(Some(first));
            }
            let mut data = Vec::new();
            loop {
                if let Event::PropertyNotify(change) = next_event(conn, limit)? {
                    if change.window != window
                        || change.atom != property
                        || change.state != Property::NEW_VALUE
                    {
                        continue;
                    }
                    let (_, piece) = take_property(conn, window, property)?;
                    if piece.is_empty() {
                        return Ok(Some(data));
                    }
                    if data.len() + piece.len() > MAX_BYTES {
                        return Err(too_large().into());
                    }
                    data.extend(piece);
                }
            }
        }
    }
}

/// Reads and deletes a property of any type and format, returning its type and bytes (32-bit items in native order).
fn take_property(conn: &RustConnection, window: Window, property: Atom) -> Result<(Atom, Vec<u8>)> {
    let mut data = Vec::new();
    let mut offset = 0u32;
    loop {
        let reply = conn
            .get_property(false, window, property, AtomEnum::ANY, offset, 1 << 20)?
            .reply()?;
        let kind = reply.type_;
        if data.len() + reply.value.len() + reply.bytes_after as usize > MAX_BYTES {
            return Err(too_large().into());
        }
        data.extend_from_slice(&reply.value);
        // Offsets count 32-bit units; only the last piece can end mid-unit.
        offset += reply.value.len() as u32 / 4;
        if reply.bytes_after == 0 {
            conn.delete_property(window, property)?;
            conn.flush()?;
            return Ok((kind, data));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, env, path::PathBuf, process::Command};

    #[test]
    fn x11_advertises_file_flavors_and_transfers_large_selections() -> Result<()> {
        let runner = Command::new("/bin/sh")
            .args([
                "-eu",
                "-c",
                r#"
                work=$(mktemp -d)
                trap 'rm -rf "$work"' EXIT
                export HOME="$work" TMPDIR="$work" AMPLEFILE_PRIVATE_CLIPBOARD_TEST="$work"
                xvfb-run -a -s '-noreset -screen 0 800x600x24' \
                    "$1" --ignored --exact x11::tests::private_xvfb_clipboard
            "#,
                "clipboard-test",
            ])
            .arg(env::current_exe()?)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", env::temp_dir())
            .output()?;
        assert!(
            runner.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&runner.stdout),
            String::from_utf8_lossy(&runner.stderr)
        );
        Ok(())
    }

    #[test]
    #[ignore = "launched on a disposable Xvfb display by the clipboard contract test"]
    fn private_xvfb_clipboard() -> Result<()> {
        let home = PathBuf::from(env::var_os("AMPLEFILE_PRIVATE_CLIPBOARD_TEST").unwrap());
        assert_eq!(Some(home.as_os_str().to_owned()), env::var_os("HOME"));
        assert!(PathBuf::from(env::var_os("XAUTHORITY").unwrap()).starts_with(&home));
        let publisher = X11::default();
        let (receiver, screen) = x11rb::connect(None)?;
        let atoms = Atoms::new(&receiver)?.reply()?;
        let window = create_window(&receiver, screen)?;
        let read = |name: &str| -> Result<Vec<u8>> {
            let target = receiver.intern_atom(false, name.as_bytes())?.reply()?.atom;
            fetch(
                &receiver,
                &atoms,
                window,
                target,
                atoms.AMPLEFILE_CLIPBOARD_READ,
                Instant::now() + TIMEOUT,
            )?
            .ok_or_else(|| format!("Missing clipboard target {name}").into())
        };
        let files = Files {
            paths: ["/fixture/a b#%.txt", "/fixture/猫\nnotes.txt"]
                .map(PathBuf::from)
                .to_vec(),
            cut: true,
            token: Some("fixture".into()),
        };
        publisher.write(&files, None)?;
        let owner = receiver
            .get_selection_owner(atoms.CLIPBOARD)?
            .reply()?
            .owner;
        let targets = read("TARGETS")?;
        let (atoms_raw, remaining) = targets.as_chunks::<4>();
        assert!(remaining.is_empty());
        let names = atoms_raw
            .iter()
            .map(|chunk| {
                let atom = u32::from_ne_bytes(*chunk);
                String::from_utf8(receiver.get_atom_name(atom)?.reply()?.name).map_err(Into::into)
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let expected = [
            (
                "x-special/gnome-copied-files",
                "cut\nfile:///fixture/a%20b%23%25.txt\nfile:///fixture/%E7%8C%AB%0Anotes.txt",
            ),
            (
                "text/uri-list",
                "file:///fixture/a%20b%23%25.txt\r\nfile:///fixture/%E7%8C%AB%0Anotes.txt\r\n",
            ),
            ("application/x-kde-cutselection", "1"),
            (
                "text/plain;charset=utf-8",
                "/fixture/a b#%.txt\n/fixture/猫\nnotes.txt",
            ),
            ("text/plain", "/fixture/a b#%.txt\n/fixture/猫\nnotes.txt"),
            ("UTF8_STRING", "/fixture/a b#%.txt\n/fixture/猫\nnotes.txt"),
            ("application/x-amplefile-file-selection", "fixture"),
        ];
        assert_eq!(
            names,
            ["TARGETS", "MULTIPLE", "TIMESTAMP"]
                .into_iter()
                .chain(expected.iter().map(|(name, _)| *name))
                .map(str::to_owned)
                .collect()
        );
        assert_ne!(read("TIMESTAMP")?, &[0; 4]);
        for (name, payload) in expected {
            assert_eq!(read(name)?, payload.as_bytes(), "{name}");
        }

        let long = "a".repeat(220);
        let large = Files {
            paths: (0..5000)
                .map(|i| PathBuf::from(format!("/fixture/{long}{i}")))
                .collect(),
            cut: false,
            token: Some("replacement".into()),
        };
        publisher.write(&large, None)?;
        let clipboard = read("text/uri-list")?;
        assert!(
            clipboard.len() > 256 * 1024,
            "fixture must require incremental transfer"
        );
        let expected = (0..5000)
            .map(|i| format!("file:///fixture/{long}{i}\r\n"))
            .collect::<String>();
        assert_eq!(clipboard, expected.as_bytes());
        assert_eq!(read("application/x-kde-cutselection")?, b"0");
        // SelectionClear makes the first publisher disconnect and destroy its window.
        let wait = Instant::now() + TIMEOUT;
        while receiver.get_geometry(owner)?.reply().is_ok() {
            assert!(Instant::now() < wait, "the replaced publisher did not exit");
            thread::sleep(Duration::from_millis(10));
        }
        publisher.clear_if_owned("fixture")?;
        assert_eq!(
            read("application/x-amplefile-file-selection")?,
            b"replacement"
        );
        publisher.clear_if_owned("replacement")?;
        assert_eq!(
            receiver
                .get_selection_owner(atoms.CLIPBOARD)?
                .reply()?
                .owner,
            NONE
        );
        Ok(())
    }
}
