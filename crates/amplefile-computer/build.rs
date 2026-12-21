#[cfg(target_os = "macos")]
mod identity {
    include!("../../packaging/native/identity.rs");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Share identity generation without linking the folder database or
        // document reader into the standalone Accessibility process.
        identity::generate()?;
        let mut build = cc::Build::new();
        for file in ["capture.m", "layout.m", "pointer.m"] {
            let path = format!("src/bin/amplefile-computer-mac/{file}");
            println!("cargo:rerun-if-changed={path}");
            build.file(path);
        }
        build
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("amplefile_mac");
        // Only the helper links the frameworks used by capture.m. The Engine
        // also depends on this crate, but never loads the capture stack.
        for framework in ["ScreenCaptureKit", "Vision", "ImageIO"] {
            println!("cargo:rustc-link-arg-bin=amplefile-computer-mac=-Wl,-framework,{framework}");
        }
    }
    Ok(())
}
