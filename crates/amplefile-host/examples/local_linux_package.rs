//! Create the DEB and type 2 AppImage from the same verified payload as the RPM.
#[path = "package/debian.rs"]
mod debian;
#[path = "package/linux.rs"]
mod linux;
use amplefile_core::identity::{
    CLI_PATH, DESKTOP_ENTRY, DESKTOP_ICON, DESKTOP_PATH, INSTALLED_CLI, INSTALLED_DESKTOP, PROFILE,
    VERSION,
};
use linux::{Bundle, Result, checked};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

fn appimage(stage: &Path, work: &Path, artifact: &Path, runtime: &Path) -> Result<()> {
    // This is the upstream 20251108 x86-64 type 2 runtime shipped by the
    // release's pinned AppImage tooling.
    let bytes = fs::read(runtime)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    if digest != "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d" {
        return Err("Unexpected AppImage runtime digest.".into());
    }
    let desktop = DESKTOP_ENTRY;
    let original = stage.join("usr/share/applications").join(desktop);
    let entry =
        fs::read_to_string(&original)?.replace(&format!("Exec={INSTALLED_DESKTOP}"), "Exec=AppRun");
    fs::write(&original, entry)?;
    symlink(
        Path::new("usr/share/applications").join(desktop),
        stage.join(desktop),
    )?;
    let icon = format!("{DESKTOP_ICON}.png");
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
    let desktop_alias = stage.join(DESKTOP_PATH.trim_start_matches('/'));
    fs::remove_file(&desktop_alias)?;
    symlink(format!("../..{INSTALLED_DESKTOP}"), desktop_alias)?;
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
            debian::build(&stage, &artifact)?;
            format!("{PROFILE}-{VERSION}-linux-amd64.deb")
        }
        (Some("appimage"), [runtime]) => {
            appimage(&stage, work.path(), &artifact, runtime)?;
            format!("{PROFILE}-{VERSION}-linux-x86_64.AppImage")
        }
        _ => return Err("Choose deb or appimage and supply the inputs for that format.".into()),
    };
    let dest = out.join(filename);
    fs::hard_link(&artifact, &dest)?;
    println!("{}", dest.display());
    Ok(())
}
