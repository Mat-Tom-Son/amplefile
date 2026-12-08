use std::{
    thread,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
use x11rb::{
    connection::Connection,
    protocol::{Event, xproto::*},
    rust_connection::RustConnection,
};

pub(crate) struct Clipboard {
    conn: RustConnection,
    window: u32,
    clipboard: Atom,
    utf8: Atom,
    prop: Atom,
}
impl Clipboard {
    pub(crate) fn open() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id()?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &Default::default(),
        )?
        .check()?;
        let atom = |s: &[u8]| {
            Ok::<_, Box<dyn std::error::Error>>(conn.intern_atom(false, s)?.reply()?.atom)
        };
        let clipboard = atom(b"CLIPBOARD")?;
        let utf8 = atom(b"UTF8_STRING")?;
        let prop = atom(b"AMPLEFILE_TEST_CLIPBOARD")?;
        Ok(Self {
            conn,
            window,
            clipboard,
            utf8,
            prop,
        })
    }
    pub(crate) fn text(&self) -> Result<String> {
        self.read(self.utf8)
    }
    pub(crate) fn uri_list(&self) -> Result<String> {
        let target = self
            .conn
            .intern_atom(false, b"text/uri-list")?
            .reply()?
            .atom;
        self.read(target)
    }
    fn read(&self, target: Atom) -> Result<String> {
        self.conn
            .convert_selection(
                self.window,
                self.clipboard,
                target,
                self.prop,
                x11rb::CURRENT_TIME,
            )?
            .check()?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(200) {
            if let Some(Event::SelectionNotify(e)) = self.conn.poll_for_event()?
                && e.requestor == self.window
            {
                if e.property == x11rb::NONE {
                    return Ok(String::new());
                }
                let value = self
                    .conn
                    .get_property(true, self.window, self.prop, AtomEnum::ANY, 0, 1000)?
                    .reply()?;
                return Ok(String::from_utf8_lossy(&value.value).into_owned());
            }
            thread::sleep(Duration::from_millis(4));
        }
        Ok(String::new())
    }
}
