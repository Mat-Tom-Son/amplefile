fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Squirrel.Mac resolves the two private Cocoa frameworks relative to
        // this executable. Only distribution builds start the updater.
        println!(
            "cargo:rustc-link-arg-bin=amplefile-desktop=-Wl,-rpath,@executable_path/../Frameworks"
        );
    }
}
