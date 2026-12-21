//! Assemble the local GPUI app, or stage its signed nested code for the Mac packager.
#[path = "package/mac_identity.rs"]
mod mac_identity;
#[path = "package/payload.rs"]
mod payload;
use mac_identity::{engine_cdhash, sign};
use payload::{Bundle, Result, checked, put};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use amplefile_core::identity::{self, MAC_BUNDLE as MAIN, MAC_PACKAGED, VERSION};
const ICON: &[u8] = include_bytes!("../../../desktop/assets/icon.icns");
const EXECUTABLES: [&str; 5] = [
    "amplefile-desktop",
    "amplefile-engine",
    "amplefile",
    "amplefile-document-reader",
    "amplefile-index-worker",
];

fn plist(contents: &Path, text: &str) -> Result<()> {
    let path = contents.join("Info.plist");
    put(&path, render_plist(text).as_bytes())?;
    checked(
        Command::new("/usr/bin/plutil")
            .args(["-lint", "-s"])
            .arg(path),
    )
}

fn render_plist(text: &str) -> String {
    text.replace("@VERSION@", VERSION)
        .replace("@APP_ID@", payload::ID)
        .replace("@PROFILE@", identity::PROFILE)
        .replace("@EXECUTABLE@", identity::MAC_EXECUTABLE)
        .replace("@CHANNEL@", identity::MAC_BUILD)
}
fn arm64(exe: &Path) -> Result<()> {
    let out = Command::new("/usr/bin/lipo")
        .arg("-archs")
        .arg(exe)
        .output()?;
    if !out.status.success() || std::str::from_utf8(&out.stdout)?.trim() != "arm64" {
        return Err(format!("Expected an arm64 executable at {}", exe.display()).into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn bundle_plist_uses_the_same_identity_as_the_binaries() {
    let xml = render_plist(include_str!("../../../packaging/native/macos-info.plist"));
    assert!(xml.contains(&format!(
        "<key>CFBundleIdentifier</key><string>{}</string>",
        payload::ID
    )));
    assert!(xml.contains(&format!(
        "<key>CFBundleDisplayName</key><string>{}</string>",
        amplefile_core::identity::PROFILE
    )));
    assert!(!xml.contains('@'));
    let helper = render_plist(include_str!(
        "../../../packaging/native/macos-computer-info.plist"
    ));
    assert!(helper.contains(&format!(
        "<key>CFBundleIdentifier</key><string>{}.computer</string>",
        payload::ID
    )));
    assert!(!helper.contains('@'));
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    // The installer adds the updater, notices and icon catalog before
    // sealing a staged app. Only a development build can finish here.
    let (bundle, out, development_helper) = match args.as_slice() {
        [bundle, out] if !MAC_PACKAGED => (bundle, out, false),
        [bundle, out, flag] if !MAC_PACKAGED && flag == Path::new("--sign-development-helper") => {
            (bundle, out, true)
        }
        [bundle, out, flag] if MAC_PACKAGED && flag == Path::new("--stage-for-installer") => {
            (bundle, out, false)
        }
        _ if MAC_PACKAGED => return Err("Use the Mac installer lane to package this build.".into()),
        _ => {
            return Err(
                "Usage: local_macos NATIVE_BUNDLE OUTPUT_DIRECTORY [--sign-development-helper]"
                    .into(),
            );
        }
    };
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Err("Assemble this candidate on an Apple-silicon Mac.".into());
    }
    let bundle = bundle.canonicalize()?;
    let payload = Bundle::read(&bundle, "macos-aarch64")?;
    if payload.contents["productVersion"] != VERSION
        || payload.contents["channel"] != identity::MAC_BUILD
        || payload.contents["appId"] != identity::APP_ID
        || payload.contents["cliCommand"] != identity::CLI_COMMAND
    {
        return Err("The Mac payload was built for a different version or identity.".into());
    }
    fs::create_dir_all(out)?;
    let destination = out.join(format!("macos-{}", payload.id));
    if destination.try_exists()? {
        return Err("This macOS candidate already exists.".into());
    }
    let build = tempfile::tempdir_in(out)?;
    let app = build.path().join(MAIN);
    let contents = app.join("Contents");
    let bin = contents.join("MacOS");
    let resources = contents.join("Resources");
    let package = build.path().join("verified");
    payload.copy_to(&bundle, &package)?;
    fs::create_dir_all(&bin)?;
    for exe in EXECUTABLES {
        let source = package.join(exe);
        arm64(&source)?;
        let installed_name = match exe {
            "amplefile-desktop" => identity::MAC_EXECUTABLE,
            "amplefile" => identity::CLI_EXECUTABLE,
            _ => exe,
        };
        let installed = bin.join(installed_name);
        fs::rename(source, &installed)?;
        if exe == "amplefile-engine" {
            // The helper was compiled for this already-signed Engine.
            checked(
                Command::new("/usr/bin/codesign")
                    .args(["--verify", "--strict"])
                    .arg(bin.join(exe)),
            )?;
        } else if exe != "amplefile-desktop" {
            sign(
                &installed,
                &format!("{}.{installed_name}", payload::ID),
                false,
            )?;
        }
    }
    let helper = if MAC_PACKAGED {
        let cli = contents.join("bin");
        fs::create_dir(&cli)?;
        std::os::unix::fs::symlink(
            format!("../MacOS/{}", identity::CLI_EXECUTABLE),
            cli.join(identity::CLI_COMMAND),
        )?;
        contents.join("Helpers/AmpleFile Computer.app")
    } else {
        resources.join("computer-helper/AmpleFile Computer.app")
    };
    let inside = helper.join("Contents");
    let bridge = inside.join("MacOS/bridge");
    fs::create_dir_all(
        bridge
            .parent()
            .ok_or_else(|| io::Error::other("Missing macOS bridge folder."))?,
    )?;
    let source = package.join("amplefile-computer-mac");
    arm64(&source)?;
    fs::rename(source, &bridge)?;
    put(&inside.join("Resources/icon.icns"), ICON)?;
    put(
        &inside.join("Resources/LICENSE"),
        include_bytes!("../../../native/computer-control/LICENSE"),
    )?;
    put(
        &inside.join("Resources/source.json"),
        &serde_json::to_vec_pretty(&json!({
            "schema": "amplefile.computer-helper-source.v2",
            "protocolVersion": 7,
            "target": "arm64-apple-macosx14.0",
            "implementation": "rust",
            "engineCdhash": engine_cdhash(&bin.join("amplefile-engine"))?
        }))?,
    )?;
    plist(
        &inside,
        include_str!("../../../packaging/native/macos-computer-info.plist"),
    )?;
    sign(
        &helper,
        &format!("{}.computer", payload::ID),
        development_helper,
    )?;
    let mut sha = Sha256::new();
    io::copy(&mut fs::File::open(bridge)?, &mut sha)?;
    put(
        &resources.join("computer-helper/manifest.json"),
        &serde_json::to_vec_pretty(&json!({"binarySha256":format!("{:x}",sha.finalize())}))?,
    )?;
    for file in ["index-model", "DOCUMENT-READER-NOTICES.txt"] {
        fs::rename(package.join(file), resources.join(file))?;
    }
    fs::rename(
        package.join("manifest.json"),
        resources.join("input-manifest.json"),
    )?;
    fs::remove_dir(package)?;
    put(&resources.join("icon.icns"), ICON)?;
    put(
        &resources.join("LICENSE"),
        include_bytes!("../../../LICENSE"),
    )?;
    plist(
        &contents,
        include_str!("../../../packaging/native/macos-info.plist"),
    )?;
    if !MAC_PACKAGED {
        sign(&app, payload::ID, false)?;
        checked(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(&app),
        )?;
    }
    fs::rename(build.path(), &destination)?;
    println!("{}", destination.join(MAIN).canonicalize()?.display());
    Ok(())
}
