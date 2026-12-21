fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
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
    }
}
