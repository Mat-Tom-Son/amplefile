//! Build a local Fedora RPM from a verified native bundle.
#[path = "package/linux.rs"]
mod linux;
use amplefile_core::identity::{APP_ID, CLI_COMMAND, PACKAGE, PROFILE};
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
    if revision == 0 {
        return Err("Use a positive RPM revision.".into());
    }
    let version = env!("CARGO_PKG_VERSION");
    let bundle = bundle.canonicalize()?;
    let files = Bundle::read(&bundle, "linux-x86_64")?;
    let id = &files.id;
    fs::create_dir_all(out)?;
    let result = out.join(format!("{PACKAGE}-{version}-{revision}.{id}.x86_64.rpm"));
    if result.try_exists()? {
        return Err("This local RPM already exists.".into());
    }
    let work = tempfile::Builder::new()
        .prefix(".rpm-")
        .tempdir_in(out.canonicalize()?)?;
    let root = work.path();
    let payload = root.join("payload");
    files.stage(&bundle, &payload)?;
    let spec = root.join("SPECS/local.spec");
    put(
        &spec,
        include_bytes!("../../../packaging/native/amplefile-native-local.spec"),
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
    checked(
        Command::new("rpmbuild")
            .arg("-bb")
            .arg("--define")
            .arg(format!("_topdir {}", root.display()))
            .arg("--define")
            .arg(format!("candidate_id {id}"))
            .arg("--define")
            .arg(format!("candidate_version {version}"))
            .arg("--define")
            .arg(format!("candidate_revision {revision}"))
            .arg("--define")
            .arg(format!("preview_package {PACKAGE}"))
            .arg("--define")
            .arg(format!("preview_app_id {APP_ID}"))
            .arg("--define")
            .arg(format!("preview_command {CLI_COMMAND}"))
            .arg("--define")
            .arg(format!("preview_profile {PROFILE}"))
            .arg(&spec),
    )?;
    let artifact = root.join("RPMS/x86_64").join(
        result
            .file_name()
            .ok_or_else(|| io::Error::other("Missing RPM filename."))?,
    );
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
