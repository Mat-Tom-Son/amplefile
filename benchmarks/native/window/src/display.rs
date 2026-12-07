use super::*;
use x11rb::CURRENT_TIME;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

pub struct Display {
    c: RustConnection,
    root: Window,
    name: Atom,
    pid: Atom,
}
pub struct Layout {
    pub row: i16,
    masks: Vec<Mask>,
}
struct Mask {
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    bits: Vec<bool>,
}
impl Mask {
    fn new(v: &Value) -> Self {
        Self {
            x: v["x"].as_i64().unwrap() as i16,
            y: v["y"].as_i64().unwrap() as i16,
            w: v["w"].as_u64().unwrap() as u16,
            h: v["h"].as_u64().unwrap() as u16,
            bits: v["bits"]
                .as_str()
                .unwrap()
                .bytes()
                .map(|b| b == b'1')
                .collect(),
        }
    }
}
impl Layout {
    pub fn for_app(released: bool, legacy: bool, oracle: &Value) -> Self {
        let k = if released {
            "released"
        } else if legacy {
            "rust"
        } else {
            "rustNative"
        };
        Self {
            row: if released {
                140
            } else if legacy {
                94
            } else {
                128
            },
            masks: ["third", "selected", "name", "size"]
                .map(|m| Mask::new(&oracle[k][m]))
                .into(),
        }
    }
}
impl Display {
    pub fn open() -> Result<Self> {
        let (c, screen) = x11rb::connect(None)?;
        let root = c.setup().roots[screen].root;
        let name = c.intern_atom(false, b"_NET_WM_NAME")?.reply()?.atom;
        let pid = c.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
        Ok(Self { c, root, name, pid })
    }
    pub fn manager(&self) -> Result<Option<String>> {
        let property = self
            .c
            .intern_atom(true, b"_NET_SUPPORTING_WM_CHECK")?
            .reply()?
            .atom;
        if property == x11rb::NONE {
            return Ok(None);
        }
        let reply = self
            .c
            .get_property(false, self.root, property, AtomEnum::WINDOW, 0, 1)?
            .reply()?;
        let Some(id) = reply.value32().and_then(|mut ids| ids.next()) else {
            return Ok(None);
        };
        let reply = self
            .c
            .get_property(false, id, self.name, AtomEnum::ANY, 0, 128)?
            .reply()?;
        Ok(Some(String::from_utf8_lossy(&reply.value).into_owned()))
    }
    pub fn window(&self, expected: Option<u32>) -> Result<Option<Window>> {
        let mut clients = self.c.query_tree(self.root)?.reply()?.children;
        let list = self.c.intern_atom(true, b"_NET_CLIENT_LIST")?.reply()?.atom;
        if list != x11rb::NONE {
            let property = self
                .c
                .get_property(false, self.root, list, AtomEnum::WINDOW, 0, 4096)?
                .reply()?;
            if let Some(ids) = property.value32() {
                clients.extend(ids);
            }
        }
        for id in clients {
            let viewable = self
                .c
                .get_window_attributes(id)?
                .reply()
                .ok()
                .is_some_and(|v| v.map_state == MapState::VIEWABLE);
            if !viewable {
                continue;
            }
            if let Some(expected) = expected {
                let Ok(pid) = self
                    .c
                    .get_property(false, id, self.pid, AtomEnum::CARDINAL, 0, 1)?
                    .reply()
                else {
                    continue;
                };
                if pid.value32().and_then(|mut v| v.next()) != Some(expected) {
                    continue;
                }
            }
            for k in [self.name, AtomEnum::WM_NAME.into()] {
                if let Ok(title) = self
                    .c
                    .get_property(false, id, k, AtomEnum::ANY, 0, 100)?
                    .reply()
                {
                    let text = String::from_utf8_lossy(&title.value);
                    if text.contains("Window Trial") || text == "AmpleFile" {
                        return Ok(Some(id));
                    }
                }
            }
        }
        Ok(None)
    }
    pub fn painted(&self, id: Window) -> Result<bool> {
        // A mapped window can still have only X's black backing store. Avoid
        // reconfiguring its swapchain before the application has presented.
        let Ok(img) = self
            .c
            .get_image(ImageFormat::Z_PIXMAP, id, 24, 24, 16, 16, u32::MAX)?
            .reply()
        else {
            return Ok(false);
        };
        Ok(img
            .data
            .chunks_exact(4)
            .any(|p| p[..3].iter().any(|&channel| channel > 12)))
    }
    pub fn prepare(&self, id: Window) -> Result<()> {
        let geometry = self.c.get_geometry(id)?.reply()?;
        if geometry.width != 1280 || geometry.height != 800 {
            self.c
                .configure_window(id, &ConfigureWindowAux::new().width(1280).height(800))?
                .check()?;
            wait(
                || {
                    let g = self.c.get_geometry(id)?.reply()?;
                    Ok(g.width == 1280 && g.height == 800)
                },
                "1280 by 800 client area",
            )?;
        }
        if self.manager()?.is_none() {
            self.c
                .set_input_focus(InputFocus::PARENT, id, CURRENT_TIME)?
                .check()?;
        } else {
            wait(
                || Ok(self.c.get_input_focus()?.reply()?.focus == id),
                "window manager input focus",
            )?;
        }
        self.c
            .warp_pointer(x11rb::NONE, id, 0, 0, 0, 0, 600, 650)?
            .check()?;
        Ok(())
    }
    pub fn click(&self, id: Window, x: i16, y: i16) -> Result<()> {
        self.c
            .warp_pointer(x11rb::NONE, id, 0, 0, 0, 0, x, y)?
            .check()?;
        let pointer = self.c.query_pointer(id)?.reply()?;
        if (pointer.win_x, pointer.win_y) != (x, y) {
            return Err("Pointer did not reach the file row".into());
        }
        for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            self.c.xtest_fake_input(event, 1, 0, self.root, 0, 0, 0)?;
        }
        self.c.flush()?;
        Ok(())
    }
    pub fn row_pixels(&self, id: Window, layout: &Layout) -> Result<Vec<u8>> {
        // Restrict differences to ink inside the filename column, away from
        // the pointer, selection (first row), toolbar, clock and scrollbar.
        let image = self
            .c
            .get_image(
                ImageFormat::Z_PIXMAP,
                id,
                270,
                layout.row + 70,
                98,
                108,
                u32::MAX,
            )?
            .reply()?;
        Ok(image
            .data
            .chunks_exact(4)
            .map(|p| u8::from(u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]) > 495))
            .collect())
    }
    pub fn wheel(&self, id: Window) -> Result<()> {
        self.c
            .warp_pointer(x11rb::NONE, id, 0, 0, 0, 0, 475, 420)?
            .check()?;
        for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            self.c.xtest_fake_input(event, 5, 0, self.root, 0, 0, 0)?;
        }
        self.c.flush()?;
        Ok(())
    }
    fn matches(&self, id: Window, m: &Mask) -> Result<bool> {
        let Ok(image) = self
            .c
            .get_image(ImageFormat::Z_PIXMAP, id, m.x, m.y, m.w, m.h, u32::MAX)?
            .reply()
        else {
            return Ok(false);
        };
        // The pilot fixes Xvfb to 24-bit BGR with 32 bits per pixel. Compare
        // the bright strokes in each glyph, excluding the background.
        if !matches!(image.depth, 24 | 32) || image.data.len() != m.bits.len() * 4 {
            return Err("Expected Xvfb TrueColor or ARGB with four-byte pixels".into());
        }
        let (mut common, mut union) = (0, 0);
        for (pixel, &want) in image.data.chunks_exact(4).zip(&m.bits) {
            let lit = u16::from(pixel[0]) + u16::from(pixel[1]) + u16::from(pixel[2]) > 3 * 165;
            common += usize::from(lit && want);
            union += usize::from(lit || want);
        }
        Ok(common > 6 && common * 100 >= union * 97)
    }
    pub fn rows(&self, id: Window, layout: &Layout) -> Result<bool> {
        self.matches(id, &layout.masks[0])
    }
    pub fn selected(&self, id: Window, layout: &Layout) -> Result<bool> {
        for mask in &layout.masks[1..] {
            if !self.matches(id, mask)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
