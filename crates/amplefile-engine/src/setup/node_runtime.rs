//! The Node and npm used by managed JavaScript harnesses. Keep this runtime
//! in the preview profile so setup and launches need no system Node or npm.
use super::{Operation, install, private_dir};
use crate::invalid;
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

// The official Node archive pinned by linux-0.4.1's scripts/build-engine.mjs.
const VERSION: &str = "26.13.1";
const ARCHIVES: &[(&str, &str, &str)] = &[
    (
        "linux",
        "x86_64",
        "518674de2b621728a5e4486f5fb3b7d2900bb3cc4aa97969edaa463db99f9778",
    ),
    (
        "macos",
        "aarch64",
        "aec2514ea1ceb2ba52455e9ec65986f6749a06dd759e5db2a72e6889668c9735",
    ),
];
const MAX_ARCHIVE: u64 = 128 * 1024 * 1024;
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;
const NPM_CLI: &str = "lib/node_modules/npm/bin/npm-cli.js";

fn root(state: &Path) -> PathBuf {
    state.join("engine/tools").join(format!("node-v{VERSION}"))
}

pub(crate) fn bin(state: &Path) -> Option<PathBuf> {
    let root = root(state);
    let bin = root.join("bin");
    (root.canonicalize().ok()? == root
        && bin.join("node").symlink_metadata().ok()?.is_file()
        && bin.join("npm").canonicalize().ok()? == root.join(NPM_CLI))
    .then_some(bin)
}

pub(crate) fn prepend(bin: &Path, path: &OsStr) -> io::Result<OsString> {
    std::env::join_paths(std::iter::once(bin.to_owned()).chain(std::env::split_paths(path)))
        .map_err(io::Error::other)
}

pub(super) fn ensure(state: &Path, op: &Operation) -> io::Result<Option<PathBuf>> {
    if let Some(bin) = bin(state) {
        return Ok(Some(bin));
    }
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let Some(&(_, _, sha256)) = ARCHIVES.iter().find(|&&(o, a, _)| o == os && a == arch) else {
        return Ok(None);
    };
    let platform = if os == "macos" { "darwin" } else { os };
    let cpu = if arch == "x86_64" { "x64" } else { "arm64" };
    let archive = format!("node-v{VERSION}-{platform}-{cpu}");
    let url = format!("https://nodejs.org/dist/v{VERSION}/{archive}.tar.gz");
    let mut response = install::fetch(&url)?.into_reader();
    publish(state, &archive, sha256, &mut response, op).map(Some)
}

fn publish(
    state: &Path,
    archive_name: &str,
    sha256: &str,
    mut reader: impl Read,
    op: &Operation,
) -> io::Result<PathBuf> {
    let destination = root(state);
    let parent = state.join("engine/tools");
    private_dir(&parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".node-")
        .tempdir_in(&parent)?;
    let download = stage.path().join("archive.tar.gz");
    let mut output = fs::File::create_new(&download)?;
    let mut digest = Sha256::new();
    let mut total = 0;
    let mut buf = [0; 65536];
    loop {
        op.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_ARCHIVE {
            return Err(invalid("The Node runtime download is too large."));
        }
        digest.update(&buf[..n]);
        output.write_all(&buf[..n])?;
    }
    drop(output);
    if format!("{:x}", digest.finalize()) != sha256 {
        return Err(invalid(
            "The Node runtime download did not match its checksum.",
        ));
    }
    let unpacked = stage.path().join("runtime");
    fs::create_dir(&unpacked)?;
    unpack(&download, archive_name, &unpacked, op)?;
    op.check()?;
    if let Err(error) = fs::rename(&unpacked, &destination) {
        // Pi and Copilot can install concurrently using the same runtime pin.
        if let Some(bin) = bin(state) {
            return Ok(bin);
        }
        return Err(error);
    }
    fs::File::open(parent)?.sync_all()?;
    bin(state).ok_or_else(|| invalid("The installed Node runtime is incomplete."))
}

fn unpack(download: &Path, prefix: &str, to: &Path, op: &Operation) -> io::Result<()> {
    let decoder = flate2::read::GzDecoder::new(fs::File::open(download)?);
    let mut archive = tar::Archive::new(decoder);
    let mut bytes = 0u64;
    for item in archive.entries()? {
        op.check()?;
        let mut entry = item?;
        let path = entry.path()?.into_owned();
        let relative = path
            .strip_prefix(prefix)
            .map_err(|_| invalid("Unexpected Node runtime archive layout."))?;
        if relative != Path::new("bin/node")
            && relative != Path::new("LICENSE")
            && !relative.starts_with("lib/node_modules/npm")
        {
            continue;
        }
        if !relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return Err(invalid("Invalid path in the Node runtime archive."));
        }
        let target = to.join(relative);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(target)?;
        } else if kind.is_file() {
            bytes = bytes.saturating_add(entry.size());
            if bytes > MAX_UNPACKED {
                return Err(invalid("The unpacked Node runtime is too large."));
            }
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir)?;
            }
            let mut output = fs::File::create_new(&target)?;
            io::copy(&mut entry, &mut output)?;
            output.sync_all()?;
        } else {
            return Err(invalid("Unexpected file type in the Node runtime archive."));
        }
    }
    let bin = to.join("bin");
    fs::set_permissions(bin.join("node"), fs::Permissions::from_mode(0o700))?;
    fs::set_permissions(to.join(NPM_CLI), fs::Permissions::from_mode(0o700))?;
    symlink(Path::new("..").join(NPM_CLI), bin.join("npm"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Harness, SetupAction};
    use flate2::{Compression, write::GzEncoder};
    use std::{collections::HashMap, process::Command};

    fn archive() -> io::Result<Vec<u8>> {
        let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let node = b"#!/bin/sh\nexport USED_MANAGED_NODE=1\nexec /bin/sh \"$@\"\n";
        let npm = br#"#!/usr/bin/env node
test "$USED_MANAGED_NODE" = 1 || exit 83
while test "$#" -gt 1; do
  if test "$1" = --prefix; then
    shift
    prefix="$1"
  fi
  shift
done
package="${1%@*}"
version="${1##*@}"
case "$package" in
  @earendil-works/pi-coding-agent) name=pi ;;
  @github/copilot) name=copilot ;;
  *) exit 84 ;;
esac
tree="$prefix/lib/node_modules/$package"
/bin/mkdir -p "$tree" "$prefix/bin" || exit 85
printf '{"name":"%s","version":"%s"}\n' "$package" "$version" > "$tree/package.json"
printf '#!/usr/bin/env node\ntest "$USED_MANAGED_NODE" = 1 || exit 86\nprintf "%%s\\n" "%s" "$1"\n' "$version" > "$tree/entry"
/bin/chmod +x "$tree/entry"
/bin/ln -s "../lib/node_modules/$package/entry" "$prefix/bin/$name"
"#;
        for (name, contents) in [
            ("bin/node", node.as_slice()),
            (NPM_CLI, npm.as_slice()),
            ("LICENSE", b"Fixture only".as_slice()),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(contents.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            archive.append_data(&mut header, format!("test-node/{name}"), contents)?;
        }
        archive.into_inner()?.finish()
    }

    #[test]
    fn managed_node_serves_both_npm_installs_validation_and_terminal_sign_in() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let state = scratch.path().canonicalize()?.join("profile");
        let engine = Engine::open_with_programs(&state, HashMap::new())?;
        let op = Operation::new(SetupAction::Install);
        let bytes = archive()?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        assert!(publish(&state, "test-node", "wrong digest", &bytes[..], &op).is_err());
        let cancelled = Operation::new(SetupAction::Install);
        cancelled.cancel();
        assert_eq!(
            publish(&state, "test-node", &digest, &bytes[..], &cancelled)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert!(bin(&state).is_none());
        let runtime = publish(&state, "test-node", &digest, &bytes[..], &op)?;
        assert_eq!(ensure(&state, &op)?.as_deref(), Some(runtime.as_path()));
        for (harness, package, argument) in [
            (Harness::Pi, "@earendil-works/pi-coding-agent", ""),
            (Harness::Copilot, "@github/copilot", "login"),
        ] {
            install::install_npm_package(&engine, harness, &op, package, "1.5.0", Some(&runtime))?;
            let program = engine.executable(harness).unwrap();
            assert!(program.starts_with(state.join("engine/tools")));
            let launch = engine
                .external_command(harness, &program)?
                .arg("--version")
                .output()?;
            assert!(launch.status.success());
            assert_eq!(launch.stdout, b"1.5.0\n--version\n");
            let terminal = engine.terminal_setup_command(harness, SetupAction::SignIn)?;
            let signed = Command::new("/bin/sh")
                .arg("-c")
                .arg(terminal)
                .env("HOME", scratch.path())
                .env("PATH", "/no-system-node-or-npm")
                .output()?;
            assert!(signed.status.success(), "{:?}", signed.stderr);
            assert_eq!(signed.stdout, format!("1.5.0\n{argument}\n").as_bytes());
        }
        engine.shutdown();
        Ok(())
    }
}
