//! Provider passwords never enter the profile, transcripts, command arguments,
//! logs or receipts. The system keyring item is specific to this profile.
use sha2::{Digest, Sha256};
use std::{io, path::Path};

fn account(state: &Path, provider: &str) -> String {
    format!(
        "{}-{provider}",
        format_args!("{:x}", Sha256::digest(state.as_os_str().as_encoded_bytes()))
    )
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use libloading::Library;
    use std::{
        ffi::{CStr, CString, c_char, c_int, c_void},
        ptr,
    };
    type P = *mut c_void;
    type S = *const c_char;
    type New = unsafe extern "C" fn(S, c_int, ...) -> P;
    type Store = unsafe extern "C" fn(P, S, S, S, P, *mut P, ...) -> c_int;
    type Lookup = unsafe extern "C" fn(P, P, *mut P, ...) -> *mut c_char;
    type Clear = unsafe extern "C" fn(P, P, *mut P, ...) -> c_int;
    type DropPointer = unsafe extern "C" fn(P);
    // GObject registers libsecret's types for the process lifetime.
    static LIB: std::sync::OnceLock<Result<Library, String>> = std::sync::OnceLock::new();
    struct Service {
        lib: &'static Library,
        schema: P,
        release: DropPointer,
        free_error: DropPointer,
    }
    impl Service {
        fn open(name: &CStr, attribute: &CStr) -> io::Result<Self> {
            // libsecret's stable v1 ABI. Look up each exported function with its
            // C signature. All calls below are synchronous, on this stack only.
            unsafe {
                let lib = LIB
                    .get_or_init(|| {
                        Library::new("libsecret-1.so.0").map_err(|_| {
                            "Install the desktop Secret Service library to save provider keys."
                                .into()
                        })
                    })
                    .as_ref()
                    .map_err(|s| io::Error::other(s.clone()))?;
                let new = *lib
                    .get::<New>(b"secret_schema_new\0")
                    .map_err(io::Error::other)?;
                let release = *lib
                    .get::<DropPointer>(b"secret_schema_unref\0")
                    .map_err(io::Error::other)?;
                let free_error = *lib
                    .get::<DropPointer>(b"g_error_free\0")
                    .map_err(io::Error::other)?;
                let schema = new(
                    name.as_ptr(),
                    0,
                    attribute.as_ptr(),
                    0 as c_int,
                    ptr::null::<c_char>(),
                );
                if schema.is_null() {
                    return Err(io::Error::other("Could not prepare secure storage."));
                }
                Ok(Self {
                    lib,
                    schema,
                    release,
                    free_error,
                })
            }
        }
        fn check(&self, error: P) -> io::Result<()> {
            if error.is_null() {
                Ok(())
            } else {
                unsafe { (self.free_error)(error) };
                Err(io::Error::other(
                    "Unlock the desktop keyring and try again.",
                ))
            }
        }
    }
    impl Drop for Service {
        fn drop(&mut self) {
            unsafe { (self.release)(self.schema) }
        }
    }
    pub(super) fn read(state: &Path, provider: &str) -> io::Result<Option<String>> {
        let service = Service::open(c"com.amplefile.ImageProvider", c"account")?;
        let name = CString::new(account(state, provider))?;
        lookup(&service, c"account", &name)
    }
    pub(super) fn released() -> io::Result<Option<String>> {
        let service = Service::open(c"chrome_libsecret_os_crypt_password_v2", c"application")?;
        lookup(&service, c"application", c"AmpleFile")
    }
    fn lookup(service: &Service, attribute: &CStr, name: &CStr) -> io::Result<Option<String>> {
        let mut error = ptr::null_mut();
        unsafe {
            let lookup = service
                .lib
                .get::<Lookup>(b"secret_password_lookup_sync\0")
                .map_err(io::Error::other)?;
            let free = service
                .lib
                .get::<DropPointer>(b"secret_password_free\0")
                .map_err(io::Error::other)?;
            let result = lookup(
                service.schema,
                ptr::null_mut(),
                &mut error,
                attribute.as_ptr(),
                name.as_ptr(),
                ptr::null::<c_char>(),
            );
            service.check(error)?;
            if result.is_null() {
                return Ok(None);
            }
            let text = CStr::from_ptr(result)
                .to_str()
                .map(str::to_string)
                .map_err(|_| io::Error::other("The stored provider key is unreadable."));
            free(result.cast());
            text.map(Some)
        }
    }
    pub(super) fn write(state: &Path, provider: &str, value: Option<&str>) -> io::Result<()> {
        let service = Service::open(c"com.amplefile.ImageProvider", c"account")?;
        let name = CString::new(account(state, provider))?;
        let mut error = ptr::null_mut();
        unsafe {
            if let Some(key) = value {
                let key = CString::new(key)?;
                let store = service
                    .lib
                    .get::<Store>(b"secret_password_store_sync\0")
                    .map_err(io::Error::other)?;
                let ok = store(
                    service.schema,
                    ptr::null(),
                    c"AmpleFile image provider".as_ptr(),
                    key.as_ptr(),
                    ptr::null_mut(),
                    &mut error,
                    c"account".as_ptr(),
                    name.as_ptr(),
                    ptr::null::<c_char>(),
                );
                service.check(error)?;
                if ok == 0 {
                    return Err(io::Error::other(
                        "The desktop keyring did not save the provider key.",
                    ));
                }
            } else {
                let clear = service
                    .lib
                    .get::<Clear>(b"secret_password_clear_sync\0")
                    .map_err(io::Error::other)?;
                clear(
                    service.schema,
                    ptr::null_mut(),
                    &mut error,
                    c"account".as_ptr(),
                    name.as_ptr(),
                    ptr::null::<c_char>(),
                );
                service.check(error)?;
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use security_framework::passwords::*;
    const SERVICE: &str = "com.amplefile.ImageProvider";
    pub(super) fn read(state: &Path, provider: &str) -> io::Result<Option<String>> {
        match get_generic_password(SERVICE, &account(state, provider)) {
            Ok(data) => String::from_utf8(data)
                .map(Some)
                .map_err(|_| io::Error::other("The stored provider key is unreadable.")),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(_) => Err(io::Error::other(
                "Unlock your login keychain and try again.",
            )),
        }
    }
    pub(super) fn released() -> io::Result<Option<String>> {
        match get_generic_password("AmpleFile Safe Storage", "AmpleFile") {
            Ok(data) => String::from_utf8(data)
                .map(Some)
                .map_err(|_| io::Error::other("AmpleFile secure storage is unreadable.")),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(_) => Err(io::Error::other(
                "Unlock your login keychain to restore the AmpleFile connection.",
            )),
        }
    }
    pub(super) fn write(state: &Path, provider: &str, value: Option<&str>) -> io::Result<()> {
        let id = account(state, provider);
        match value {
            Some(key) => set_generic_password(SERVICE, &id, key.as_bytes()),
            None => delete_generic_password(SERVICE, &id),
        }
        .or_else(|e| {
            if value.is_none() && e.code() == -25300 {
                Ok(())
            } else {
                Err(io::Error::other(
                    "Unlock your login keychain and try again.",
                ))
            }
        })
    }
}

pub(crate) fn get(state: &Path, provider: &str) -> io::Result<Option<String>> {
    native::read(state, provider)
}
pub(crate) fn set(state: &Path, provider: &str, value: Option<&str>) -> io::Result<()> {
    native::write(state, provider, value)
}

pub(super) fn released() -> io::Result<Option<String>> {
    native::released()
}
