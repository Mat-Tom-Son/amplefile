//! Verify the actual signed code owning the connected PID. The socket path,
//! its Unix owner and the command-line process ID are insufficient authority.
use core_foundation::{
    base::{CFType, CFTypeRef, TCFType},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use serde_json::Value;
use std::{fs, io, path::PathBuf, ptr};
#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecGuestAttributePid: CFStringRef;
    fn SecCodeCopyGuestWithAttributes(
        host: CFTypeRef,
        attrs: CFDictionaryRef,
        flags: u32,
        guest: *mut CFTypeRef,
    ) -> i32;
    fn SecRequirementCreateWithString(
        text: CFStringRef,
        flags: u32,
        requirement: *mut CFTypeRef,
    ) -> i32;
    fn SecCodeCheckValidity(code: CFTypeRef, flags: u32, requirement: CFTypeRef) -> i32;
}
pub fn requirement() -> io::Result<CFType> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let contents = exe
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| io::Error::other("Invalid Computer Control bundle."))?;
    let app = contents
        .parent()
        .ok_or_else(|| io::Error::other("Missing Computer Control bundle."))?;
    let verify = || {
        std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(app)
            .output()
            .is_ok_and(|v| v.status.success())
    };
    let path: PathBuf = contents.join("Resources/source.json");
    let bytes = fs::read(path)?;
    if bytes.len() > 1024 * 1024 || !verify() {
        return Err(io::Error::other("The helper bundle seal has changed."));
    }
    let v: Value = serde_json::from_slice(&bytes)?;
    let hash = v["engineCdhash"]
        .as_str()
        .filter(|v| v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("The signed helper is missing its Engine identity."))?;
    let pinned = option_env!("AMPLEFILE_MAC_ENGINE_CDHASH")
        .filter(|v| v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("Build AmpleFile Computer for its signed Engine."))?;
    if !hash.eq_ignore_ascii_case(pinned) {
        return Err(io::Error::other(
            "The sealed Engine identity does not match this helper.",
        ));
    }
    let expected = CFString::new(&format!("cdhash H\"{hash}\""));
    let mut result = ptr::null();
    // SAFETY: The CFString stays alive and result is writable pointer storage.
    if unsafe { SecRequirementCreateWithString(expected.as_concrete_TypeRef(), 0, &mut result) }
        != 0
        || result.is_null()
    {
        return Err(io::Error::other("Invalid Engine code requirement."));
    }
    // SAFETY: A successful Create call returned a non-null owned requirement.
    Ok(unsafe { CFType::wrap_under_create_rule(result) })
}
pub fn matches(pid: i32, requirement: &CFType) -> bool {
    // SAFETY: Security.framework provides this live constant for the system guest PID key.
    let key = unsafe { CFString::wrap_under_get_rule(kSecGuestAttributePid) };
    let attrs = CFDictionary::from_CFType_pairs(&[(key, CFNumber::from(pid))]);
    let mut code = ptr::null();
    // SAFETY: The guest dictionary is live and code is writable pointer storage.
    if unsafe {
        SecCodeCopyGuestWithAttributes(ptr::null(), attrs.as_concrete_TypeRef(), 0, &mut code)
    } != 0
        || code.is_null()
    {
        return false;
    }
    // SAFETY: A successful Copy call returned a non-null owned code reference.
    let code = unsafe { CFType::wrap_under_create_rule(code) };
    // SAFETY: Both owned Security references remain live during validation.
    unsafe { SecCodeCheckValidity(code.as_CFTypeRef(), 0, requirement.as_CFTypeRef()) == 0 }
}
