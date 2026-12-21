//! The standalone macOS app is the TCC principal for accessibility work.
#[cfg(target_os = "macos")]
mod ax;
#[cfg(target_os = "macos")]
mod daemon;
#[cfg(target_os = "macos")]
mod gesture;
#[cfg(target_os = "macos")]
mod trust;
#[cfg(target_os = "macos")]
mod visual;
#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    daemon::serve()
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("AmpleFile Computer requires macOS 14 or later.");
    std::process::exit(1);
}
