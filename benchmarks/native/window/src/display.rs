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
#[derive(Clone)]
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
    pub fn hardware_surface(&self) -> Result<Value> {
        let geometry = self.c.get_geometry(self.root)?.reply()?;
        let dri3 = self.c.query_extension(b"DRI3")?.reply()?.present;
        let xtest = self.c.query_extension(b"XTEST")?.reply()?.present;
        if !dri3 || !xtest || (geometry.width, geometry.height) != (1440, 900) {
            return Err(format!(
                "Unqualified private Xwayland output: DRI3={dri3} XTEST={xtest} {}x{}",
                geometry.width, geometry.height
            )
            .into());
        }
        Ok(
            json!({"backend":"Xwayland","width":geometry.width,"height":geometry.height,"depth":geometry.depth,"DRI3":dri3,"XTEST":xtest}),
        )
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
        let reply = match self
            .c
            .get_property(false, id, self.name, AtomEnum::ANY, 0, 128)?
            .reply()
        {
            Ok(reply) => reply,
            // The supporting window can disappear between reading the root
            // property and consulting the manager's window.
            Err(x11rb::errors::ReplyError::X11Error(error))
                if error.error_kind == x11rb::protocol::ErrorKind::Window =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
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
    pub fn idle_frames(&self, id: Window, duration: Duration) -> Result<usize> {
        use x11rb::protocol::{Event, damage::{ConnectionExt as _, ReportLevel}};
        self.c.damage_query_version(1, 1)?.reply()?;
        let damage = self.c.generate_id()?;
        self.c.damage_create(damage, id, ReportLevel::NON_EMPTY)?.check()?;
        // Creating a damage object reports the whole window once. A synchronous
        // subtraction and drain keep that initial report outside the sample.
        self.c.damage_subtract(damage, x11rb::NONE, x11rb::NONE)?.check()?;
        while self.c.poll_for_event()?.is_some() {}
        let start = Instant::now();
        let mut frames = 0;
        while start.elapsed() < duration {
            while let Some(event) = self.c.poll_for_event()? {
                if matches!(event, Event::DamageNotify(e) if e.damage == damage) {
                    frames += 1;
                    self.c.damage_subtract(damage, x11rb::NONE, x11rb::NONE)?.check()?;
                }
            }
            sleep(Duration::from_millis(5));
        }
        self.c.damage_destroy(damage)?.check()?;
        Ok(frames)
    }
    pub fn color_x(
        &self, id: Window, x: i16, y: i16, width: u16, bgr: [u8; 3],
    ) -> Result<Option<usize>> {
        let image = self.c
            .get_image(ImageFormat::Z_PIXMAP, id, x, y, width, 1, u32::MAX)?
            .reply()?;
        Ok(image.data.as_chunks::<4>().0.iter().position(|p| p[..3] == bgr))
    }
    pub fn dialog_strip(&self, id: Window, x: i16, y: i16, height: u16) -> Result<Vec<u8>> {
        let pixels = self
            .c
            .get_image(ImageFormat::Z_PIXMAP, id, x, y, 2, height, u32::MAX)?
            .reply()?
            .data;
        // Xvfb's 24-bit visual stores an unused byte beside each RGB pixel.
        Ok(pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect())
    }
    pub fn window_pixels(&self, id: Window) -> Result<(usize, Vec<u8>)> {
        let geometry = self.c.get_geometry(id)?.reply()?;
        let pixels = self
            .c
            .get_image(
                ImageFormat::Z_PIXMAP,
                id,
                0,
                0,
                geometry.width,
                geometry.height,
                u32::MAX,
            )?
            .reply()?;
        Ok((usize::from(geometry.width), pixels.data))
    }
    pub fn control_bounds(
        &self,
        id: Window,
        role: &str,
        label: &str,
    ) -> Result<(i16, i16, i16, i16)> {
        let bounds = control("--bounds", role, label)?;
        let values = bounds
            .split_whitespace()
            .map(str::parse)
            .collect::<std::result::Result<Vec<i16>, _>>()?;
        let &[x, y, width, height] = values.as_slice() else {
            return Err(format!("Unexpected {label:?} screen bounds: {bounds}").into());
        };
        let point = self.c.translate_coordinates(self.root, id, x, y)?.reply()?;
        Ok((point.dst_x, point.dst_y, width, height))
    }
    pub fn control_center(&self, id: Window, role: &str, label: &str) -> Result<(i16, i16)> {
        let (x, y, width, height) = self.control_bounds(id, role, label)?;
        Ok((x + width / 2, y + height / 2))
    }
    pub fn pixel(&self, id: Window, x: i16, y: i16) -> Result<u32> {
        let img = self
            .c
            .get_image(ImageFormat::Z_PIXMAP, id, x, y, 1, 1, u32::MAX)?
            .reply()?;
        let p = img.data.get(..3).ok_or("X11 RGB pixel unavailable")?;
        Ok(u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]))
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
            .as_chunks::<4>().0.iter()
            .any(|p| p[..3].iter().any(|&channel| channel > 12)))
    }
    pub fn first_frame(&self, id: Window, description: &str) -> Result<()> {
        // A mapped GPUI client on Xvfb can keep its black backing store until
        // foreground input. Repeat after startup services have finished if
        // the initial activation arrived before the renderer was ready.
        let active = self
            .c
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
            .reply()?
            .atom;
        let request = ClientMessageEvent::new(32, id, active, [2, CURRENT_TIME, 0, 0, 0]);
        let mut next_wake = Instant::now();
        let mut x = 400;
        wait(
            || {
                if self.painted(id)? {
                    return Ok(true);
                }
                if Instant::now() >= next_wake {
                    if self.manager()?.is_some() {
                        self.c
                            .send_event(
                                false,
                                self.root,
                                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                                request,
                            )?
                            .check()?;
                    } else {
                        self.c
                            .set_input_focus(InputFocus::PARENT, id, CURRENT_TIME)?
                            .check()?;
                    }
                    self.c
                        .warp_pointer(x11rb::NONE, id, 0, 0, 0, 0, x, 280)?
                        .check()?;
                    x = if x == 400 { 410 } else { 400 };
                    next_wake = Instant::now() + Duration::from_millis(250);
                }
                Ok(false)
            },
            description,
        )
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
    pub fn point_at(&self, id: Window, x: i16, y: i16) -> Result<()> {
        let root = self.c.translate_coordinates(id,self.root,x,y)?.reply()?;
        self.c.xtest_fake_input(MOTION_NOTIFY_EVENT,0,0,self.root,root.dst_x,root.dst_y,0)?.check()?;
        wait(|| {
            let at = self.c.query_pointer(id)?.reply()?;
            Ok((at.win_x,at.win_y)==(x,y))
        }, &format!("pointer to ({x},{y})"))?;
        Ok(())
    }
    pub fn press(&self, down:bool) -> Result<()> {
        self.c.xtest_fake_input(if down {BUTTON_PRESS_EVENT}else{BUTTON_RELEASE_EVENT},1,0,self.root,0,0,0)?.check()?;
        Ok(())
    }
    pub fn cursor_image(&self)->Result<Vec<u32>> {
        use x11rb::protocol::xfixes::ConnectionExt;
        self.c.xfixes_query_version(4,0)?.reply()?;
        Ok(self.c.xfixes_get_cursor_image()?.reply()?.cursor_image)
    }
    pub fn click(&self, id: Window, x: i16, y: i16) -> Result<()> {
        self.point_at(id,x,y)?;
        for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            self.c.xtest_fake_input(event, 1, 0, self.root, 0, 0, 0)?;
        }
        self.c.flush()?;
        Ok(())
    }
    pub fn row_pixels(&self, id: Window, layout: &Layout) -> Result<Vec<u8>> {
        // Restrict differences to ink inside the filename column, away from
        // the pointer, selection (first row), toolbar, clock and scrollbar.
        self.ink(id, 270, layout.row + 70, 98, 108)
    }
    pub fn ink(&self, id: Window, x: i16, y: i16, w: u16, h: u16) -> Result<Vec<u8>> {
        let image = self
            .c
            .get_image(ImageFormat::Z_PIXMAP, id, x, y, w, h, u32::MAX)?
            .reply()?;
        Ok(image
            .data
            .as_chunks::<4>().0.iter()
            .map(|p| u8::from(u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]) > 495))
            .collect())
    }
    pub fn wheel(&self, id: Window) -> Result<()> {
        self.c
            .warp_pointer(x11rb::NONE, id, 0, 0, 0, 0, 475, 420)?
            .check()?;
        self.wheel_over_list()
    }
    pub fn wheel_over_list(&self) -> Result<()> {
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
        for (pixel, &want) in image.data.as_chunks::<4>().0.iter().zip(&m.bits) {
            let lit = u16::from(pixel[0]) + u16::from(pixel[1]) + u16::from(pixel[2]) > 3 * 165;
            common += usize::from(lit && want);
            union += usize::from(lit || want);
        }
        Ok(common > 6 && common * 100 >= union * 97)
    }
    pub fn release_tour(&self, id: Window) -> Result<bool> {
        // The first-run dialog's gray Skip and blue Start Tour buttons must both
        // be painted, including the white Start Tour label. Only warmups call this.
        let img = self
            .c
            .get_image(ImageFormat::Z_PIXMAP, id, 668, 448, 131, 29, u32::MAX)?
            .reply()?;
        if img.data.len() != 131 * 29 * 4 {
            return Ok(false);
        }
        let rgb = |x: usize, y: usize| {
            let i = (y * 131 + x) * 4;
            [img.data[i + 2], img.data[i + 1], img.data[i]]
        };
        let near = |actual: [u8; 3], expected: [u8; 3]| {
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) < 9)
        };
        let label = (8..21)
            .flat_map(|y| (58..123).map(move |x| (x, y)))
            .filter(|&(x, y)| rgb(x, y).into_iter().all(|c| c > 210))
            .count();
        let skip = (3..25)
            .flat_map(|y| (3..36).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, _, b] = rgb(x, y);
                b > 160 && b.saturating_sub(r) > 75
            })
            .count();
        Ok(skip > 30
            && near(rgb(52, 4), [10, 100, 214])
            && near(rgb(122, 21), [10, 100, 214])
            && label > 15)
    }
    pub fn rows(&self, id: Window, layout: &Layout) -> Result<bool> {
        self.matches(id, &layout.masks[0])
    }
    pub fn tab_offset(&self, id: Window, layout: &Layout) -> Result<Option<i16>> {
        let mut mask = layout.masks[0].clone();
        let y = mask.y;
        for shift in 0..=78 {
            mask.y = y + shift;
            if self.matches(id, &mask)? {
                return Ok(Some(shift));
            }
        }
        Ok(None)
    }
    pub fn keys(&self, symbols: &[u32]) -> Result<Vec<u8>> {
        let setup = self.c.setup();
        let map = self
            .c
            .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)?
            .reply()?;
        symbols
            .iter()
            .map(|s| {
                map.keysyms
                    .chunks(map.keysyms_per_keycode as usize)
                    .position(|keys| keys.contains(s))
                    .map(|i| setup.min_keycode + i as u8)
                    .ok_or_else(|| format!("Keysym {s} unavailable").into())
            })
            .collect()
    }
    pub fn chord(&self, keys: &[u8]) -> Result<()> {
        for &code in keys {
            self.c
                .xtest_fake_input(KEY_PRESS_EVENT, code, 0, self.root, 0, 0, 0)?;
        }
        for &code in keys.iter().rev() {
            self.c
                .xtest_fake_input(KEY_RELEASE_EVENT, code, 0, self.root, 0, 0, 0)?;
        }
        self.c.flush()?;
        Ok(())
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
