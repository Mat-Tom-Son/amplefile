//! Create local DEB and type 2 AppImage candidates from the same verified payload as the RPM.
#[path = "package/linux.rs"]
mod linux;
use linux::{Bundle, ID, Result, checked, put};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};
const NAME: &str = "amplefile-native-local";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn deb(stage: &Path, work: &Path, artifact: &Path, id: &str) -> Result<()> {
    // Resolve linked library versions against the target distribution's own
    // package database. Tesseract and libsecret are loaded dynamically.
    put(&work.join("debian/control"), b"Source: amplefile-native-local\nSection: utils\nPriority: optional\nMaintainer: AmpleFile <development@localhost>\nStandards-Version: 4.7.0\n\nPackage: amplefile-native-local\nArchitecture: amd64\nDescription: Local AmpleFile development build\n")?;
    let mut scan = Command::new("dpkg-shlibdeps");
    scan.current_dir(work).arg("-O");
    for name in [
        "amplefile-desktop",
        "amplefile-engine",
        "amplefile",
        "amplefile-document-reader",
        "amplefile-index-worker",
        "amplefile-wayland",
    ] {
        scan.arg("-e").arg(stage.join("opt").join(NAME).join(name));
    }
    let scanned = scan.output()?;
    if !scanned.status.success() {
        return Err(String::from_utf8_lossy(&scanned.stderr).into_owned().into());
    }
    let control = deb_control(std::str::from_utf8(&scanned.stdout)?, id)?;
    put(&stage.join("DEBIAN/control"), control.as_bytes())?;
    checked(
        Command::new("dpkg-deb")
            .args(["--root-owner-group", "-Zzstd", "-z7", "--build"])
            .arg(stage)
            .arg(artifact),
    )
}

fn deb_control(output: &str, id: &str) -> Result<String> {
    let mut depends: Vec<_> = output
        .lines()
        .find_map(|line| line.strip_prefix("shlibs:Depends="))
        .ok_or("dpkg-shlibdeps returned no dependency list")?
        .split(", ")
        .map(str::to_owned)
        .collect();
    for name in [
        "libvulkan1",
        "libfontconfig1",
        "libtesseract5",
        "libsecret-1-0",
        "tesseract-ocr-eng",
        "xdg-utils",
    ] {
        if !depends
            .iter()
            .any(|d| d.split_whitespace().next() == Some(name))
        {
            depends.push(name.into());
        }
    }
    Ok(format!(
        "Package: {NAME}\nVersion: {VERSION}-1+{id}\nArchitecture: amd64\nMaintainer: AmpleFile <development@localhost>\nSection: utils\nPriority: optional\nDepends: {}\nRecommends: poppler-utils, udisks2, xdg-desktop-portal\nDescription: AmpleFile native local development build\n A GPUI file manager and Rust Engine for Connected Folder Workers.\n",
        depends.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deb_declares_the_dynamically_loaded_secret_service_library() -> Result<()> {
        for dependencies in [
            "libc6 (>= 2.39)",
            "libc6 (>= 2.39), libsecret-1-0 (>= 0.18)",
        ] {
            let control = deb_control(&format!("shlibs:Depends={dependencies}"), "fixture")?;
            let depends = control
                .lines()
                .find_map(|line| line.strip_prefix("Depends: "))
                .unwrap();
            assert_eq!(
                depends
                    .split(", ")
                    .filter(|entry| entry.split_whitespace().next() == Some("libsecret-1-0"))
                    .count(),
                1,
            );
        }
        Ok(())
    }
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
    let entry = fs::read_to_string(&original)?.replace(
        "Exec=/opt/amplefile-native-local/amplefile-desktop",
        "Exec=AmpleFile",
    );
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
        "opt/amplefile-native-local/amplefile-desktop",
        stage.join("AppRun"),
    )?;
    // In an AppDir, the global /usr and /opt of the running machine are outside the mount.
    fs::remove_file(stage.join("usr/bin/amplefile-native"))?;
    symlink(
        "../../opt/amplefile-native-local/amplefile",
        stage.join("usr/bin/amplefile-native"),
    )?;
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
