use libloading::Library;
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    path::PathBuf,
};
type Create = unsafe extern "C" fn() -> *mut c_void;
type Init = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type Image = unsafe extern "C" fn(*mut c_void, *const u8, c_int, c_int, c_int, c_int);
type Text = unsafe extern "C" fn(*mut c_void) -> *mut c_char;
type FreeText = unsafe extern "C" fn(*mut c_char);
type Delete = unsafe extern "C" fn(*mut c_void);
pub struct Ocr {
    _lib: Library,
    instance: *mut c_void,
    image: Image,
    text: Text,
    free: FreeText,
    delete: Delete,
}
impl Ocr {
    // The system library and its English data load before untrusted bytes
    // enter the process. The reader then loses filesystem and network access.
    pub fn open() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        #[cfg(target_os = "linux")]
        let libraries = [
            dir.join("../lib/amplefile/libtesseract.so.5"),
            PathBuf::from("/usr/lib64/libtesseract.so.5.5"),
            PathBuf::from("/usr/lib64/libtesseract.so.5"),
            PathBuf::from("/usr/lib/x86_64-linux-gnu/libtesseract.so.5"),
            PathBuf::from("/usr/lib/aarch64-linux-gnu/libtesseract.so.5"),
        ];
        #[cfg(target_os = "macos")]
        let libraries = [dir.join("../Frameworks/libtesseract.5.dylib")];
        let path = libraries.into_iter().find(|p| p.is_file())?;
        let candidates = [
            dir.join("../Resources/tessdata"),
            dir.join("../share/amplefile/tessdata"),
            PathBuf::from("/usr/share/tesseract/tessdata"),
            PathBuf::from("/usr/share/tesseract-ocr/5/tessdata"),
        ];
        let data = candidates
            .into_iter()
            .find(|p| p.join("eng.traineddata").is_file())?;
        use std::os::unix::ffi::OsStrExt;
        let data = std::ffi::CString::new(data.as_os_str().as_bytes()).ok()?;
        // SAFETY: fixed C signatures are from the public Tesseract 5 C API.
        // Function pointers remain valid while this instance owns the library.
        unsafe {
            let lib = Library::new(path).ok()?;
            let create: Create = *lib.get(b"TessBaseAPICreate\0").ok()?;
            let init: Init = *lib.get(b"TessBaseAPIInit3\0").ok()?;
            let delete: Delete = *lib.get(b"TessBaseAPIDelete\0").ok()?;
            let image: Image = *lib.get(b"TessBaseAPISetImage\0").ok()?;
            let text: Text = *lib.get(b"TessBaseAPIGetUTF8Text\0").ok()?;
            let free: FreeText = *lib.get(b"TessDeleteText\0").ok()?;
            let instance = create();
            if instance.is_null() {
                return None;
            }
            if init(instance, data.as_ptr(), c"eng".as_ptr()) != 0 {
                delete(instance);
                return None;
            }
            Some(Self {
                _lib: lib,
                instance,
                image,
                text,
                free,
                delete,
            })
        }
    }
    pub fn recognize(&mut self, pixels: &[u8], w: usize, h: usize) -> Option<String> {
        if w == 0 || h == 0 || w.checked_mul(h)? != pixels.len() || pixels.len() > 4_000_000 {
            return None;
        }
        // SAFETY: pixels contains exactly one byte per pixel, remains live for
        // recognition, and the API's owned text is released before returning.
        unsafe {
            (self.image)(
                self.instance,
                pixels.as_ptr(),
                w as i32,
                h as i32,
                1,
                w as i32,
            );
            let text = (self.text)(self.instance);
            if text.is_null() {
                return None;
            }
            let out = CStr::from_ptr(text).to_string_lossy().into_owned();
            (self.free)(text);
            Some(out)
        }
    }
}
impl Drop for Ocr {
    fn drop(&mut self) {
        unsafe { (self.delete)(self.instance) }
    }
}
