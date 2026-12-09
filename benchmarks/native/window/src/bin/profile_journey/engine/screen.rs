//! A private X11 display supplies the pixels. OCR locates a unique calibration
//! word once; the timed loop only captures the right panel and samples its ink.
use super::*;
use std::ffi::{CStr, c_char, c_void};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, xtest::ConnectionExt as _},
    rust_connection::RustConnection,
};
pub struct Screen {
    c: RustConnection,
    root: u32,
    width: u16,
    height: u16,
}
pub struct Shot {
    width: usize,
    height: usize,
    gray: Vec<u8>,
}
#[derive(Clone, Debug)]
struct Word {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    text: String,
}
impl Screen {
    pub fn open() -> Result<Self> {
        let (c, i) = x11rb::connect(None)?;
        let root = c.setup().roots[i].root;
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let windows = c.query_tree(root)?.reply()?.children;
            for window in windows.into_iter().rev() {
                let Ok(a) = c.get_window_attributes(window)?.reply() else {
                    continue;
                };
                if a.map_state != MapState::VIEWABLE {
                    continue;
                }
                let Ok(g) = c.get_geometry(window)?.reply() else {
                    continue;
                };
                if g.width > 640 && g.height > 400 {
                    return Ok(Self {
                        c,
                        root: window,
                        width: g.width,
                        height: g.height,
                    });
                }
            }
            ensure(
                Instant::now() < until,
                "No visible AmpleFile window on the private X11 display.",
            )?;
            sleep(Duration::from_millis(50));
        }
    }
    pub fn switch_home(&self) -> Result<()> {
        // The Electron first-run tour may open after the window first maps.
        for kind in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
            self.c
                .xtest_fake_input(kind, 9, 0, x11rb::NONE, 0, 0, 0)?
                .check()?;
        }
        self.c.flush()?;
        sleep(Duration::from_millis(350));
        let mut last = vec![];
        for _ in 0..12 {
            last = self.shot(0, self.width)?.words()?;
            if last.iter().any(|w| {
                w.text
                    .trim_matches(|c: char| !c.is_ascii_alphabetic())
                    .eq_ignore_ascii_case("Tulip")
            }) {
                return Ok(());
            }
            if let Some(w) = last.iter().find(|w| {
                w.text.eq_ignore_ascii_case("home")
                    && w.x < self.width as usize / 5
                    && w.y < self.height as usize / 2
            }) {
                self.click(w.x + w.w / 2, w.y + w.h / 2)?;
            }
            sleep(Duration::from_millis(220));
        }
        Err(format!(
            "Home did not show the disposable Tulip file: {:?}",
            last.iter().map(|w| &w.text).collect::<Vec<_>>()
        )
        .into())
    }
    pub fn close(&self) -> Result<()> {
        let atom =
            |name: &[u8]| -> Result<u32> { Ok(self.c.intern_atom(false, name)?.reply()?.atom) };
        let msg = ClientMessageEvent::new(
            32,
            self.root,
            atom(b"WM_PROTOCOLS")?,
            [atom(b"WM_DELETE_WINDOW")?, x11rb::CURRENT_TIME, 0, 0, 0],
        );
        self.c
            .send_event(false, self.root, EventMask::NO_EVENT, msg)?
            .check()?;
        self.c.flush()?;
        for _ in 0..250 {
            match self.c.get_window_attributes(self.root)?.reply() {
                Ok(a) if a.map_state == MapState::VIEWABLE => sleep(Duration::from_millis(20)),
                _ => return Ok(()),
            }
        }
        Err("Last window did not close.".into())
    }
    pub fn prepare(&mut self) -> Result<()> {
        self.c
            .configure_window(
                self.root,
                &ConfigureWindowAux::new().x(0).y(0).width(1280).height(800),
            )?
            .check()?;
        self.c
            .set_input_focus(InputFocus::PARENT, self.root, x11rb::CURRENT_TIME)?
            .check()?;
        self.c.flush()?;
        sleep(Duration::from_millis(350));
        let g = self.c.get_geometry(self.root)?.reply()?;
        self.width = g.width;
        self.height = g.height;
        Ok(())
    }
    fn shot(&self, x: u16, w: u16) -> Result<Shot> {
        let r = self
            .c
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                x as i16,
                0,
                w,
                self.height,
                !0,
            )?
            .reply()?;
        ensure(
            r.data.len() == w as usize * self.height as usize * 4,
            "Expected 32-bit Xvfb pixels.",
        )?;
        let gray = r
            .data
            .as_chunks::<4>().0.iter()
            .map(|b| {
                ((u32::from(b[0]) * 29 + u32::from(b[1]) * 150 + u32::from(b[2]) * 77) >> 8) as u8
            })
            .collect();
        Ok(Shot {
            width: w as usize,
            height: self.height as usize,
            gray,
        })
    }
    fn click(&self, x: usize, y: usize) -> Result<()> {
        self.c
            .warp_pointer(x11rb::NONE, self.root, 0, 0, 0, 0, x as i16, y as i16)?
            .check()?;
        self.c.flush()?;
        sleep(Duration::from_millis(30));
        for e in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            self.c
                .xtest_fake_input(e, 1, 0, x11rb::NONE, 0, 0, 0)?
                .check()?;
            sleep(Duration::from_millis(25));
        }
        self.c.flush()?;
        Ok(())
    }
    pub fn open_chat(&self) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(18);
        let mut next_expand = Instant::now() + Duration::from_secs(1);
        loop {
            // Escape dismisses the release's first-run Tour; it can open after the
            // workspace is already visible. On a normal file window it is inert.
            for kind in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
                self.c
                    .xtest_fake_input(kind, 9, 0, x11rb::NONE, 0, 0, 0)?
                    .check()?;
            }
            self.c.flush()?;
            sleep(Duration::from_millis(120));
            let shot = self.shot(0, self.width)?;
            let words = shot.words()?;
            if words.iter().any(|w| {
                w.text.eq_ignore_ascii_case("Tour") || w.text.eq_ignore_ascii_case("accounts")
            }) {
                self.click(self.width as usize / 2 + 45, self.height as usize / 2 + 61)?;
                sleep(Duration::from_millis(500));
                continue;
            }
            if let Some(skip) = words.iter().find(|w| w.text.eq_ignore_ascii_case("Skip")) {
                self.click(skip.x + skip.w / 2, skip.y + skip.h / 2)?;
                sleep(Duration::from_millis(400));
                continue;
            }
            let sidebar = self.shot(0, self.width / 4)?.words()?;
            if let Some(word) = sidebar.iter().find(|w| {
                w.x < self.width as usize / 4
                    && (w.text.to_lowercase().contains("persistence")
                        || w.text.eq_ignore_ascii_case("fixture")
                        || w.text.eq_ignore_ascii_case("Jasmine"))
            }) {
                self.click(word.x + word.w / 2, word.y + word.h / 2)?;
                sleep(Duration::from_millis(450));
                let panel = self.right()?.words()?;
                if panel.iter().any(|w| {
                    ["completed", "fixture", "Pi", "Vermilion", "complete."]
                        .iter()
                        .any(|s| w.text.eq_ignore_ascii_case(s))
                }) {
                    return Ok(());
                }
                if Instant::now() > until {
                    let mut bytes =
                        format!("P5\n{} {}\n255\n", shot.width, shot.height).into_bytes();
                    bytes.extend_from_slice(&shot.gray);
                    fs::write(
                        env::temp_dir()
                            .join(format!("amplefile-scorecard-{}.pgm", std::process::id())),
                        bytes,
                    )?;
                    eprintln!("Clicked {:?}", word);
                    return Err(format!(
                        "Sidebar Chat click did not open panel. {:?}",
                        panel.iter().map(|w| &w.text).collect::<Vec<_>>()
                    )
                    .into());
                }
                continue;
            }
            if Instant::now() >= next_expand
                && let Some(word) = sidebar
                    .iter()
                    .find(|w| w.text.eq_ignore_ascii_case("Chats"))
            {
                self.click(word.x + word.w / 2, word.y + word.h / 2)?;
                next_expand = Instant::now() + Duration::from_secs(2);
            }
            if Instant::now() > until {
                return Err(format!(
                    "Seed Chat was not visible in sidebar: {:?}",
                    sidebar.iter().map(|w| &w.text).collect::<Vec<_>>()
                )
                .into());
            }
            sleep(Duration::from_millis(180));
        }
    }
    pub fn type_draft(&self, prompt: &str) -> Result<()> {
        ensure(
            Command::new("xdotool")
                .args(["key", "ctrl+l"])
                .status()?
                .success(),
            "Could not focus the Worker composer.",
        )?;
        sleep(Duration::from_millis(110));
        ensure(
            Command::new("xdotool")
                .args(["type", "--clearmodifiers", "--delay", "5", prompt])
                .status()?
                .success(),
            "Could not type the Worker prompt.",
        )?;
        sleep(Duration::from_millis(180));
        Ok(())
    }
    pub fn send_return(&self) -> Result<()> {
        // Xvfb's US keymap maps keycode 36 to Return. Wait for the server to
        // acknowledge this pair before beginning the first post-input capture.
        for kind in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
            self.c
                .xtest_fake_input(kind, 36, 0, x11rb::NONE, 0, 0, 0)?
                .check()?;
        }
        self.c.flush()?;
        Ok(())
    }
    pub fn right(&self) -> Result<Shot> {
        let x = (self.width as u32 * 65 / 100) as u16;
        self.shot(x, self.width - x)
    }
}
impl Shot {
    fn words(&self) -> Result<Vec<Word>> {
        type Create = unsafe extern "C" fn() -> *mut c_void;
        type Init = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> i32;
        type Image = unsafe extern "C" fn(*mut c_void, *const u8, i32, i32, i32, i32);
        type Set = unsafe extern "C" fn(*mut c_void, i32);
        type Text = unsafe extern "C" fn(*mut c_void, i32) -> *mut c_char;
        type DeleteText = unsafe extern "C" fn(*mut c_char);
        type Delete = unsafe extern "C" fn(*mut c_void);
        // Only the local benchmark uses optional Tesseract for calibration.
        unsafe {
            let lib = libc::dlopen(c"libtesseract.so.5.5".as_ptr(), libc::RTLD_NOW);
            ensure(
                !lib.is_null(),
                "Install libtesseract and its English language data on the benchmark host.",
            )?;
            macro_rules! bind {
                ($name:literal,$ty:ty) => {{
                    let sym = libc::dlsym(lib, concat!($name, "\0").as_ptr().cast());
                    ensure(!sym.is_null(), "Missing Tesseract symbol.")?;
                    std::mem::transmute::<*mut c_void, $ty>(sym)
                }};
            }
            let create = bind!("TessBaseAPICreate", Create);
            let init = bind!("TessBaseAPIInit3", Init);
            let set = bind!("TessBaseAPISetPageSegMode", Set);
            let img = bind!("TessBaseAPISetImage", Image);
            let tsv = bind!("TessBaseAPIGetTsvText", Text);
            let free = bind!("TessDeleteText", DeleteText);
            let end = bind!("TessBaseAPIDelete", Delete);
            let handle = create();
            ensure(!handle.is_null(), "Could not create OCR engine.")?;
            if init(handle, std::ptr::null(), c"eng".as_ptr()) != 0 {
                end(handle);
                libc::dlclose(lib);
                return Err("Could not load English OCR data.".into());
            }
            set(handle, 11);
            img(
                handle,
                self.gray.as_ptr(),
                self.width as i32,
                self.height as i32,
                1,
                self.width as i32,
            );
            let data = tsv(handle, 0);
            if data.is_null() {
                end(handle);
                libc::dlclose(lib);
                return Err("Could not read screen labels.".into());
            }
            let result = CStr::from_ptr(data)
                .to_string_lossy()
                .lines()
                .filter_map(|l| {
                    let f = l.splitn(12, '\t').collect::<Vec<_>>();
                    if f.len() != 12 || f[0] != "5" {
                        return None;
                    }
                    Some(Word {
                        x: f[6].parse().ok()?,
                        y: f[7].parse().ok()?,
                        w: f[8].parse().ok()?,
                        h: f[9].parse().ok()?,
                        text: f[11].trim().into(),
                    })
                })
                .collect();
            free(data);
            end(handle);
            libc::dlclose(lib);
            Ok(result)
        }
    }
    pub fn ink(&self) -> Vec<u8> {
        let mut out = vec![0; self.gray.len().div_ceil(8)];
        for (i, v) in self.gray.iter().enumerate() {
            if *v > 142 {
                out[i / 8] |= 1 << (i % 8)
            }
        }
        out
    }
    pub fn first_paint(
        &self,
        word: &str,
        frames: &[(f64, Vec<u8>)],
        proof: Option<PathBuf>,
    ) -> Result<f64> {
        self.find_paint(word, frames, proof, false)
    }
    pub fn find_paint(
        &self,
        word: &str,
        frames: &[(f64, Vec<u8>)],
        proof: Option<PathBuf>,
        all_columns: bool,
    ) -> Result<f64> {
        let words = self.words()?;
        let w = words
            .iter()
            .rev()
            .find(|w| {
                w.text
                    .trim_matches(|c: char| !c.is_alphabetic())
                    .eq_ignore_ascii_case(word)
            })
            .ok_or_else(|| {
                format!(
                    "The final answer was not visible: {word}. Visible: {:?}",
                    words.iter().map(|w| &w.text).collect::<Vec<_>>()
                )
            })?;
        let bit = |v: &[u8], x: usize, y: usize| {
            let p = y * self.width + x;
            v[p / 8] & (1 << (p % 8)) != 0
        };
        let final_ink = self.ink();
        let pixels = (0..w.h)
            .flat_map(|y| (0..w.w).map(move |x| (x, y)))
            .filter(|&(x, y)| bit(&final_ink, w.x + x, w.y + y))
            .collect::<Vec<_>>();
        ensure(
            pixels.len() >= 15,
            "The word had too few foreground pixels.",
        )?;
        for (index, (time, frame)) in frames.iter().enumerate() {
            // The composer can scroll as the final controls appear, so match
            // at its measured text column throughout the right-hand pane.
            // Scan the entire transcript for keyboard trials, since the live
            // reply can move horizontally when the final message settles.
            let columns = if all_columns {
                0..=self.width - w.w
            } else {
                w.x..=w.x
            };
            for start_x in columns {
                for y in 0..self.height.saturating_sub(w.h) {
                    if !pixels
                        .iter()
                        .step_by(13)
                        .all(|&(x, dy)| bit(frame, start_x + x, y + dy))
                    {
                        continue;
                    }
                    let common = pixels
                        .iter()
                        .filter(|&&(x, dy)| bit(frame, start_x + x, y + dy))
                        .count();
                    if common * 100 < pixels.len() * 97 {
                        continue;
                    }
                    let actual = (0..w.h)
                        .map(|dy| {
                            (0..w.w)
                                .filter(|&x| bit(frame, start_x + x, y + dy))
                                .count()
                        })
                        .sum::<usize>();
                    if common * 100 >= (pixels.len() + actual - common) * 94 {
                        if let Some(path) = proof.as_ref() {
                            // Side by side, the previous sample and the first
                            // matching sample at the same measured text location.
                            let from_x = start_x.saturating_sub(12);
                            let from_y = y.saturating_sub(16);
                            let width = (w.w + 80).min(self.width - from_x);
                            let height = (w.h + 32).min(self.height - from_y);
                            let mut bytes =
                                format!("P5\n{} {}\n255\n", width * 2 + 8, height).into_bytes();
                            let previous = &frames[index.saturating_sub(1)].1;
                            for row in from_y..from_y + height {
                                bytes.extend(
                                    (from_x..from_x + width)
                                        .map(|x| if bit(previous, x, row) { 235 } else { 27 }),
                                );
                                bytes.extend_from_slice(&[88; 8]);
                                bytes.extend(
                                    (from_x..from_x + width)
                                        .map(|x| if bit(frame, x, row) { 235 } else { 27 }),
                                );
                            }
                            fs::write(path, bytes)?;
                        }
                        return Ok(*time);
                    }
                }
            }
        }
        Err(format!("No captured frame displayed {word}.").into())
    }
}
