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
    pub fn for_app(released: bool, oracle: &Value) -> Self {
        let k = if released { "released" } else { "rust" };
        Self {
            row: if released { 140 } else { 94 },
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
        Ok(Self { c, root, name })
    }
    pub fn window(&self) -> Result<Option<Window>> {
        for id in self.c.query_tree(self.root)?.reply()?.children {
            let viewable = self
                .c
                .get_window_attributes(id)?
                .reply()
                .ok()
                .is_some_and(|v| v.map_state == MapState::VIEWABLE);
            if !viewable {
                continue;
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
    pub fn prepare(&self, id: Window) -> Result<()> {
        self.c.configure_window(
            id,
            &ConfigureWindowAux::new().x(0).y(0).width(1280).height(800),
        )?;
        self.c
            .set_input_focus(InputFocus::PARENT, id, CURRENT_TIME)?;
        self.c.warp_pointer(x11rb::NONE, id, 0, 0, 0, 0, 600, 650)?;
        self.c.flush()?;
        Ok(())
    }
    pub fn click(&self, id: Window, x: i16, y: i16) -> Result<()> {
        self.c.warp_pointer(x11rb::NONE, id, 0, 0, 0, 0, x, y)?;
        for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            self.c.xtest_fake_input(event, 1, 0, self.root, 0, 0, 0)?;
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
