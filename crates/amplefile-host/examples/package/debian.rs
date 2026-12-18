//! DEB metadata for the same Linux x86_64 payload built on Fedora or Debian.
use amplefile_core::identity::{
    DESKTOP_PATH, DEVELOPMENT_PACKAGE, INSTALL_PREFIX, INSTALLED_DESKTOP, PACKAGE, PROFILE, VERSION,
};
use std::{collections::BTreeSet, fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use super::linux::{Result, check_cli_link, checked, put, restore_cli_link, stage_picker};

pub fn build(stage: &Path, artifact: &Path) -> Result<()> {
    let mut depends = BTreeSet::from([
        "gstreamer1.0-pipewire",
        "gstreamer1.0-plugins-base",
        "libfontconfig1",
        "libsecret-1-0",
        "libvulkan1",
        "mesa-vulkan-drivers",
        "xdg-desktop-portal",
        "xdg-utils",
    ]);
    let mut glibc = (2, 39);
    let bundle = stage.join(INSTALL_PREFIX.trim_start_matches('/'));
    for binary in [
        "amplefile-desktop",
        "amplefile-engine",
        "amplefile",
        "amplefile-document-reader",
        "amplefile-index-worker",
        "amplefile-wayland",
        "node-runtime/bin/node",
    ] {
        let symbols = Command::new("readelf")
            .args(["--wide", "--dynamic", "--version-info"])
            .arg(bundle.join(binary))
            .output()?;
        if !symbols.status.success() {
            return Err(format!("Could not inspect the dependencies of {binary}.").into());
        }
        let content = std::str::from_utf8(&symbols.stdout)?;
        for line in content.lines() {
            if let Some((_, suffix)) = line.split_once("(NEEDED)") {
                let (_, name) = suffix.trim().split_once('[').ok_or("Missing ELF SONAME.")?;
                let name = name.strip_suffix(']').ok_or("Invalid ELF SONAME.")?;
                if let Some(dependency) = debian_library(name)? {
                    depends.insert(dependency);
                }
            }
            if let Some((_, symbol_version)) = line.split_once("Name: GLIBC_")
                && let Some((major, minor)) = symbol_version
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.split_once('.'))
            {
                let minor = minor.split('.').next().unwrap_or(minor);
                glibc = glibc.max((major.parse()?, minor.parse()?));
            }
        }
    }
    let depends = depends.into_iter().collect::<Vec<_>>().join(", ");
    let control = format!(
        "Package: {PACKAGE}\nVersion: {VERSION}\nArchitecture: amd64\nMaintainer: Mat-Tom-Son <development@localhost>\nSection: utils\nPriority: optional\nConflicts: {DEVELOPMENT_PACKAGE}\nReplaces: {DEVELOPMENT_PACKAGE}\nDepends: libc6 (>= {}.{}), {depends}\nRecommends: udisks2, gnome-keyring\nHomepage: https://amplefile.com\nDescription: {PROFILE} file manager\n A GPUI file manager and Rust Engine for Connected Folder Workers.\n",
        glibc.0, glibc.1,
    );
    put(&stage.join("DEBIAN/control"), control.as_bytes())?;
    maintainer_script(stage, "preinst", &check_cli_link())?;
    // The 0.4.1 postrm removes the old alternative after dpkg unpacks
    // our launcher. Repair only an absent path, including on reconfigure.
    maintainer_script(
        stage,
        "postinst",
        &format!(
            r#"if [ "${{1:-}}" = configure ] && [ ! -e '{DESKTOP_PATH}' ] && [ ! -L '{DESKTOP_PATH}' ]; then
    ln -sT '{INSTALLED_DESKTOP}' '{DESKTOP_PATH}'
fi
"#
        ),
    )?;
    maintainer_script(
        stage,
        "postrm",
        &format!(
            "if [ \"${{1:-}}\" = upgrade ]; then\n{}fi\n",
            restore_cli_link()
        ),
    )?;
    stage_picker(stage)?;
    checked(
        Command::new("dpkg-deb")
            .args(["--root-owner-group", "-Zzstd", "-z5", "--build"])
            .arg(stage)
            .arg(artifact),
    )
}

fn maintainer_script(stage: &Path, name: &str, body: &str) -> Result<()> {
    let script = stage.join("DEBIAN").join(name);
    put(&script, format!("#!/bin/sh\nset -eu\n{body}").as_bytes())?;
    fs::set_permissions(script, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn debian_library(soname: &str) -> Result<Option<&'static str>> {
    let package = match soname {
        "ld-linux-x86-64.so.2"
        | "libc.so.6"
        | "libdl.so.2"
        | "libm.so.6"
        | "libpthread.so.0"
        | "librt.so.1" => return Ok(None),
        "libatomic.so.1" => "libatomic1",
        "libei.so.1" => "libei1 (>= 1.2)",
        "libgio-2.0.so.0" | "libglib-2.0.so.0" | "libgobject-2.0.so.0" => {
            "libglib2.0-0t64 | libglib2.0-0"
        }
        "libgstreamer-1.0.so.0" | "libgstbase-1.0.so.0" => "libgstreamer1.0-0",
        "libgstallocators-1.0.so.0" | "libgstapp-1.0.so.0" | "libgstvideo-1.0.so.0" => {
            "libgstreamer-plugins-base1.0-0"
        }
        "libgcc_s.so.1" => "libgcc-s1",
        "libstdc++.so.6" => "libstdc++6",
        "libxcb.so.1" => "libxcb1",
        "libxkbcommon.so.0" => "libxkbcommon0",
        "libxkbcommon-x11.so.0" => "libxkbcommon-x11-0",
        name => {
            return Err(format!("Map the new Linux library {name} to its Debian package.").into());
        }
    };
    Ok(Some(package))
}
