//! Create local DEB and type 2 AppImage candidates from the same verified payload as the RPM.
#[path = "package/linux.rs"]
mod linux;
use amplefile_core::identity::{
    CLI_PATH, INSTALL_PREFIX, INSTALLED_CLI, INSTALLED_DESKTOP, PACKAGE as NAME, PROFILE,
};
use linux::{Bundle, ID, Result, checked, put};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn deb(stage: &Path, work: &Path, artifact: &Path, id: &str) -> Result<()> {
    // Resolve linked library versions against the target distribution's own
    // package database. Tesseract and libsecret are loaded dynamically.
    put(&work.join("debian/control"), format!("Source: {NAME}\nSection: utils\nPriority: optional\nMaintainer: Mat-Tom-Son <development@localhost>\nStandards-Version: 4.7.0\n\nPackage: {NAME}\nArchitecture: amd64\nDescription: Local AmpleFile development build\n").as_bytes())?;
    let mut scan = Command::new("dpkg-shlibdeps");
    scan.current_dir(work).arg("-O");
    for name in [
        "amplefile-desktop",
        "amplefile-engine",
        "amplefile",
        "amplefile-document-reader",
        "amplefile-index-worker",
        "amplefile-wayland",
        "node-runtime/bin/node",
    ] {
        scan.arg("-e").arg(
            stage
                .join(INSTALL_PREFIX.trim_start_matches('/'))
                .join(name),
        );
    }
    let scanned = scan.output()?;
    if !scanned.status.success() {
        return Err(String::from_utf8_lossy(&scanned.stderr).into_owned().into());
    }
    let output = std::str::from_utf8(&scanned.stdout)?;
    let mut depends: Vec<_> = output
        .lines()
        .find_map(|line| line.strip_prefix("shlibs:Depends="))
        .ok_or("dpkg-shlibdeps returned no dependency list")?
        .split(", ")
        .map(str::to_owned)
        .collect();
    for name in [
        "libvulkan1",
        "mesa-vulkan-drivers",
        "libfontconfig1",
        "libsecret-1-0",
        "xdg-utils",
        "xdg-desktop-portal",
    ] {
        if !depends
            .iter()
            .any(|d| d.split_whitespace().next() == Some(name))
        {
            depends.push(name.into());
        }
    }
    let control = format!(
        "Package: {NAME}\nVersion: {VERSION}-1+{id}\nArchitecture: amd64\nMaintainer: Mat-Tom-Son <development@localhost>\nSection: utils\nPriority: optional\nDepends: {}\nRecommends: poppler-utils, udisks2, gnome-keyring, libtesseract5, tesseract-ocr-eng\nHomepage: https://amplefile.com\nDescription: {PROFILE} file manager\n A GPUI file manager and Rust Engine for Connected Folder Workers.\n",
        depends.join(", ")
    );

    put(&stage.join("DEBIAN/control"), control.as_bytes())?;
    // The package manager owns the preview command and removes it with the DEB.
    // It never needs a maintainer script that changes the system's CLI or MIME defaults.
    let command = stage.join(CLI_PATH.trim_start_matches('/'));
    fs::remove_file(&command)?;
    fs::write(
        &command,
        format!("#!/bin/sh\nexec {INSTALLED_CLI} \"$@\"\n"),
    )?;
    fs::set_permissions(command, fs::Permissions::from_mode(0o755))?;
    checked(
        Command::new("dpkg-deb")
            .args(["--root-owner-group", "-Zzstd", "-z7", "--build"])
            .arg(stage)
            .arg(artifact),
    )
}

fn appimage(stage: &Path, work: &Path, artifact: &Path, runtime: &Path) -> Result<()> {
    // This is the upstream 20251108 x86-64 type 2 runtime shipped by the
    // release's pinned AppImage tooling.
    let bytes = fs::read(runtime)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    if digest != "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d" {
        return Err("Unexpected AppImage runtime digest.".into());
    }
    let desktop = format!("{ID}.desktop");
    let original = stage.join("usr/share/applications").join(&desktop);
    let entry =
        fs::read_to_string(&original)?.replace(&format!("Exec={INSTALLED_DESKTOP}"), "Exec=AppRun");
    fs::write(&original, entry)?;
    symlink(
        Path::new("usr/share/applications").join(&desktop),
        stage.join(desktop),
    )?;
    let icon = format!("{ID}.png");
    symlink(
        Path::new("usr/share/icons/hicolor/256x256/apps").join(&icon),
        stage.join(&icon),
    )?;
    symlink(&icon, stage.join(".DirIcon"))?;
    symlink(
        INSTALLED_DESKTOP.trim_start_matches('/'),
        stage.join("AppRun"),
    )?;
    // In an AppDir, the global /usr and /opt of the running machine are outside the mount.
    let alias = stage.join(CLI_PATH.trim_start_matches('/'));
    fs::remove_file(&alias)?;
    symlink(format!("../..{INSTALLED_CLI}"), alias)?;
    let image = work.join("app.squashfs");
    checked(Command::new("mksquashfs").arg(stage).arg(&image).args([
        "-noappend",
        "-all-root",
        "-no-xattrs",
        "-no-progress",
        "-comp",
        "zstd",
        "-processors",
        "2",
    ]))?;
    let mut out = fs::File::create(artifact)?;
    io::Write::write_all(&mut out, &bytes)?;
    io::copy(&mut fs::File::open(image)?, &mut out)?;
    out.sync_all()?;
    fs::set_permissions(artifact, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [format, bundle, out, rest @ ..] = args.as_slice() else {
        return Err(
            "Usage: local_linux_package deb BUNDLE OUTPUT | appimage BUNDLE OUTPUT PINNED_RUNTIME"
                .into(),
        );
    };
    let bundle = bundle.canonicalize()?;
    let files = Bundle::read(&bundle, "linux-x86_64")?;
    fs::create_dir_all(out)?;
    let out = out.canonicalize()?;
    let work = tempfile::Builder::new()
        .prefix(".linux-package-")
        .tempdir_in(&out)?;
    let stage = work.path().join("payload");
    files.stage(&bundle, &stage)?;
    let artifact = work.path().join("artifact");
    let filename = match (format.to_str(), rest) {
        (Some("deb"), []) => {
            deb(&stage, work.path(), &artifact, &files.id)?;
            format!("{NAME}_{VERSION}-1+{}_amd64.deb", files.id)
        }
        (Some("appimage"), [runtime]) => {
            appimage(&stage, work.path(), &artifact, runtime)?;
            format!("AmpleFile-Rust-{VERSION}-{}-x86_64.AppImage", files.id)
        }
        _ => return Err("Choose deb or appimage and supply the inputs for that format.".into()),
    };
    let dest = out.join(filename);
    fs::hard_link(&artifact, &dest)?;
    println!("{}", dest.display());
    Ok(())
}
