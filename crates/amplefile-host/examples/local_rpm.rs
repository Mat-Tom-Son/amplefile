//! Build a local Fedora RPM from a verified native bundle.
#[path = "package/linux.rs"]
mod linux;
use amplefile_core::identity::{
    CLI_COMMAND, CLI_PATH, DESKTOP_ENTRY, DESKTOP_ICON, DESKTOP_PATH, INSTALL_PREFIX, PACKAGE,
    PICKER_BUS, PROFILE, RPM_KEY_PATH, RPM_REPO_PATH, VERSION,
};
use linux::{Bundle, Result, checked, put};
use std::{env, fs, io, path::PathBuf, process::Command};
fn main() -> Result<()> {
    let argv = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let (bundle, out, revision) = match argv.as_slice() {
        [bundle, out] => (bundle, out, 1),
        [bundle, out, revision] => (
            bundle,
            out,
            revision
                .to_str()
                .ok_or("Invalid RPM revision")?
                .parse::<u32>()?,
        ),
        _ => {
            return Err(
                "Usage: local_rpm NATIVE_BUNDLE OUTPUT_DIRECTORY [POSITIVE_RPM_REVISION]".into(),
            );
        }
    };
    if !(1..=999_999).contains(&revision) {
        return Err("Use an RPM release number from 1 to 999999.".into());
    }
    let bundle = bundle.canonicalize()?;
    let files = Bundle::read(&bundle, "linux-x86_64")?;
    fs::create_dir_all(out)?;
    let result = out.join(format!("{PROFILE}-{VERSION}-{revision}-linux-x86_64.rpm"));
    if result.try_exists()? {
        return Err("This local RPM already exists.".into());
    }
    let work = tempfile::Builder::new()
        .prefix(".rpm-")
        .tempdir_in(out.canonicalize()?)?;
    let root = work.path();
    let payload = root.join("payload");
    files.stage(&bundle, &payload)?;
    linux::stage_picker(&payload)?;
    linux::stage_repository(&payload)?;
    let spec = root.join("SPECS/local.spec");
    put(
        &spec,
        include_str!("../../../packaging/native/amplefile-desktop.spec")
            .replace("@CHECK_CLI_LINK@", &linux::check_cli_link())
            .as_bytes(),
    )?;
    let sources = root.join("SOURCES");
    fs::create_dir(&sources)?;
    checked(
        Command::new("tar")
            .arg("--sort=name")
            .arg("--owner=0")
            .arg("--group=0")
            .arg("-cf")
            .arg(sources.join("native-payload.tar"))
            .arg("-C")
            .arg(&payload)
            .arg("."),
    )?;
    let mut build = Command::new("rpmbuild");
    build
        .arg("-bb")
        .arg("--define")
        .arg(format!("_topdir {}", root.display()));
    let revision = revision.to_string();
    for (macro_name, value) in [
        ("_binary_payload", "w3.zstdio"),
        ("candidate_version", VERSION),
        ("candidate_revision", &revision),
        ("application_package", PACKAGE),
        ("application_profile", PROFILE),
        ("application_prefix", INSTALL_PREFIX),
        ("application_command", CLI_COMMAND),
        ("application_cli_path", CLI_PATH),
        ("application_desktop_path", DESKTOP_PATH),
        ("application_desktop_entry", DESKTOP_ENTRY),
        ("application_icon", DESKTOP_ICON),
        ("application_picker_bus", PICKER_BUS),
        ("application_repo_path", RPM_REPO_PATH),
        ("application_key_path", RPM_KEY_PATH),
    ] {
        build.arg("--define").arg(format!("{macro_name} {value}"));
    }
    checked(build.arg(&spec))?;
    let artifact = root.join(format!(
        "RPMS/x86_64/{PACKAGE}-{VERSION}-{revision}.x86_64.rpm"
    ));
    let mut dest = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&result)?;
    if let Err(err) =
        io::copy(&mut fs::File::open(artifact)?, &mut dest).and_then(|_| dest.sync_all())
    {
        drop(dest);
        fs::remove_file(&result)?;
        return Err(err.into());
    }
    println!("{}", result.canonicalize()?.display());
    Ok(())
}
