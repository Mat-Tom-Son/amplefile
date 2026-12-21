//! The Node and npm used by managed JavaScript harnesses. Keep this runtime
//! beside the packaged Engine or in the standalone preview profile.
use super::{Operation, install, private_dir};
use crate::invalid;
use rustix::fs::{FlockOperation, flock};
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
    std::env::current_exe()
        .ok()
        .and_then(|exe| packaged_bin(&exe))
        .or_else(|| runtime_bin(&root(state)))
}

fn packaged_bin(exe: &Path) -> Option<PathBuf> {
    let root = exe.parent()?.join("node-runtime");
    let bin = root.join("bin");
    let npm = bin.join("npm").symlink_metadata().ok()?;
    (npm.is_file()
        && npm.permissions().mode() & 0o111 != 0
        && root.join(NPM_CLI).is_file()
        && root.join("LICENSE-npm").is_file()
        && complete(&root, &bin))
    .then_some(bin)
}

fn runtime_bin(root: &Path) -> Option<PathBuf> {
    let bin = root.join("bin");
    (complete(root, &bin) && bin.join("npm").canonicalize().ok()? == root.join(NPM_CLI))
        .then_some(bin)
}

fn complete(root: &Path, bin: &Path) -> bool {
    root.canonicalize().is_ok_and(|canonical| canonical == root)
        && bin
            .join("node")
            .symlink_metadata()
            .is_ok_and(|node| node.is_file() && node.permissions().mode() & 0o111 != 0)
        && root.join("LICENSE").is_file()
        && root.join("lib/node_modules/npm/package.json").is_file()
}

pub(crate) fn prepend(bin: &Path, path: &OsStr) -> crate::EngineResult<OsString> {
    std::env::join_paths(std::iter::once(bin.to_owned()).chain(std::env::split_paths(path)))
        .map_err(io::Error::other)
        .map_err(Into::into)
}

pub(super) fn ensure(state: &Path, op: &Operation) -> crate::EngineResult<Option<PathBuf>> {
    if let Some(bin) = bin(state) {
        return Ok(Some(bin));
    }
    let Some((archive, sha256)) = pinned_archive() else {
        return Ok(None);
    };
    let url = format!("https://nodejs.org/dist/v{VERSION}/{archive}.tar.gz");
    let response = install::fetch(&url)?.into_reader();
    publish(state, &archive, sha256, response, op).map(Some)
}

fn pinned_archive() -> Option<(String, &'static str)> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let &(_, _, sha256) = ARCHIVES.iter().find(|&&(o, a, _)| o == os && a == arch)?;
    let platform = if os == "macos" { "darwin" } else { os };
    let cpu = if arch == "x86_64" { "x64" } else { "arm64" };
    Some((format!("node-v{VERSION}-{platform}-{cpu}"), sha256))
}

fn publish(
    state: &Path,
    archive_name: &str,
    sha256: &str,
    mut reader: impl Read,
    op: &Operation,
) -> crate::EngineResult<PathBuf> {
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
            return Err(invalid("The Node runtime download is too large.").into());
        }
        digest.update(&buf[..n]);
        output.write_all(&buf[..n])?;
    }
    drop(output);
    if format!("{:x}", digest.finalize()) != sha256 {
        return Err(invalid("The Node runtime download did not match its checksum.").into());
    }
    let unpacked = stage.path().join("runtime");
    fs::create_dir(&unpacked)?;
    unpack(&download, archive_name, &unpacked, op)?;
    runtime_bin(&unpacked).ok_or_else(|| invalid("The unpacked Node runtime is incomplete."))?;

    // Only publication needs the lock. Both managed installs can download and
    // verify concurrently, and either can use a complete runtime published first.
    let directory = fs::File::open(parent)?;
    flock(&directory, FlockOperation::LockExclusive)?;
    op.check()?;
    if let Some(bin) = bin(state) {
        return Ok(bin);
    }
    match fs::rename(&destination, stage.path().join("incomplete")) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    fs::rename(&unpacked, &destination)?;
    directory.sync_all()?;
    bin(state)
        .ok_or_else(|| invalid("The installed Node runtime is incomplete."))
        .map_err(Into::into)
}

fn unpack(download: &Path, prefix: &str, to: &Path, op: &Operation) -> crate::EngineResult<()> {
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
            return Err(invalid("Invalid path in the Node runtime archive.").into());
        }
        let target = to.join(relative);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(target)?;
        } else if kind.is_file() {
            bytes = bytes.saturating_add(entry.size());
            if bytes > MAX_UNPACKED {
                return Err(invalid("The unpacked Node runtime is too large.").into());
            }
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir)?;
            }
            let mut output = fs::File::create_new(&target)?;
            io::copy(&mut entry, &mut output)?;
            output.sync_all()?;
        } else {
            return Err(invalid("Unexpected file type in the Node runtime archive.").into());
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
            ("lib/node_modules/npm/package.json", b"{}".as_slice()),
            (
                "include/node/node.h",
                b"Headers are not part of the runtime".as_slice(),
            ),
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
    fn a_verified_install_replaces_an_incomplete_runtime() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let state = scratch.path().canonicalize()?;
        let bytes = archive()?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let op = Operation::new(SetupAction::Install);
        let runtime = publish(&state, "test-node", &digest, &bytes[..], &op)?;
        for missing in [
            "bin/node",
            NPM_CLI,
            "LICENSE",
            "lib/node_modules/npm/package.json",
        ] {
            let installed = root(&state);
            fs::remove_file(installed.join(missing))?;
            fs::write(installed.join("leftover"), [])?;
            assert!(bin(&state).is_none(), "runtime missing {missing}");
            assert!(publish(&state, "test-node", "wrong digest", &bytes[..], &op).is_err());
            assert!(installed.join("leftover").exists());
            std::thread::scope(|scope| -> io::Result<()> {
                let publish_again = || publish(&state, "test-node", &digest, &bytes[..], &op);
                let competitor = scope.spawn(publish_again);
                assert_eq!(publish_again()?, runtime);
                assert_eq!(competitor.join().unwrap()?, runtime);
                Ok(())
            })?;
            assert!(installed.join(missing).is_file());
            assert!(!installed.join("leftover").exists());
        }
        Ok(())
    }

    #[test]
    #[ignore = "downloads the pinned Node archive unless AMPLEFILE_TEST_NODE_ARCHIVE is set"]
    fn pinned_node_archive_contains_only_the_runtime_and_npm() -> io::Result<()> {
        fn names(dir: &Path) -> io::Result<Vec<OsString>> {
            let mut names = fs::read_dir(dir)?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<io::Result<Vec<_>>>()?;
            names.sort();
            Ok(names)
        }

        let scratch = tempfile::tempdir()?;
        let state = scratch.path().canonicalize()?;
        let op = Operation::new(SetupAction::Install);
        let (archive, digest) = pinned_archive().expect("Use Linux x86-64 or macOS arm64.");
        let bin = if let Some(path) = std::env::var_os("AMPLEFILE_TEST_NODE_ARCHIVE") {
            publish(&state, &archive, digest, fs::File::open(path)?, &op)?
        } else {
            ensure(&state, &op)?.expect("This platform has a pinned archive.")
        };
        let installed = root(&state);
        assert_eq!(names(&installed)?, ["LICENSE", "bin", "lib"]);
        assert_eq!(names(&bin)?, ["node", "npm"]);
        assert_eq!(names(&installed.join("lib"))?, ["node_modules"]);
        assert_eq!(names(&installed.join("lib/node_modules"))?, ["npm"]);
        assert_eq!(
            fs::read_link(bin.join("npm"))?,
            Path::new("..").join(NPM_CLI)
        );
        let run = |tool| {
            Command::new(bin.join(tool))
                .arg("--version")
                .env_clear()
                .env("HOME", &state)
                .env("PATH", &bin)
                .output()
        };
        let node = run("node")?;
        assert!(node.status.success(), "{:?}", node.stderr);
        assert_eq!(node.stdout, format!("v{VERSION}\n").as_bytes());
        let npm = run("npm")?;
        assert!(npm.status.success(), "{:?}", npm.stderr);
        let manifest: serde_json::Value = serde_json::from_slice(&fs::read(
            installed.join("lib/node_modules/npm/package.json"),
        )?)?;
        assert_eq!(
            Some(String::from_utf8_lossy(&npm.stdout).trim()),
            manifest["version"].as_str()
        );
        Ok(())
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

    #[test]
    #[ignore = "requires the bundled Linux runtime or AMPLEFILE_TEST_NODE_ARCHIVE"]
    fn bundled_npm_installs_both_managed_packages_from_a_local_registry() -> io::Result<()> {
        use serde_json::json;
        use std::{
            io::{BufRead, BufReader},
            net::TcpListener,
            sync::atomic::{AtomicBool, Ordering},
            time::Duration,
        };

        let scratch = tempfile::tempdir()?;
        let state = scratch.path().canonicalize()?.join("profile");
        let engine = Engine::open_with_programs(&state, HashMap::new())?;
        let op = Operation::new(SetupAction::Install);
        // Exercise the runtime selected by the Engine. On Mac the official
        // archive is checked and installed into the disposable profile.
        let runtime = if let Some(bin) = packaged_bin(&std::env::current_exe()?) {
            bin
        } else {
            let path = std::env::var_os("AMPLEFILE_TEST_NODE_ARCHIVE")
                .expect("set AMPLEFILE_TEST_NODE_ARCHIVE to the pinned archive");
            let (archive, digest) = pinned_archive().expect("unsupported platform");
            publish(&state, &archive, digest, fs::File::open(path)?, &op)?
        };
        let registry = TcpListener::bind(("127.0.0.1", 0))?;
        registry.set_nonblocking(true)?;
        let origin = format!("http://{}", registry.local_addr()?);
        let mut routes = HashMap::new();
        let packages = [
            (Harness::Pi, "@earendil-works/pi-coding-agent", "pi", ""),
            (Harness::Copilot, "@github/copilot", "copilot", "login"),
        ];
        for (_, package, bin, _) in packages {
            let tarball = format!("/{bin}.tgz");
            let manifest = json!({"name":package,"version":"1.5.0","bin":{(bin):"cli.js"}});
            let code = b"#!/usr/bin/env node\nconsole.log(process.execPath); console.log('1.5.0'); console.log(process.argv.slice(2).join(' '));";
            let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
                Vec::new(),
                flate2::Compression::default(),
            ));
            for (path, bytes, mode) in [
                (
                    "package/package.json",
                    manifest.to_string().into_bytes(),
                    0o644,
                ),
                ("package/cli.js", code.to_vec(), 0o755),
            ] {
                let mut header = tar::Header::new_gnu();
                header.set_size(bytes.len() as u64);
                header.set_mode(mode);
                header.set_cksum();
                archive.append_data(&mut header, path, bytes.as_slice())?;
            }
            let bytes = archive.into_inner()?.finish()?;
            let mut metadata = manifest;
            metadata["dist"]["tarball"] = format!("{origin}{tarball}").into();
            routes.insert(tarball, ("application/octet-stream", bytes));
            routes.insert(format!("/{}", package.replace('/', "%2f")), (
                "application/json",
                serde_json::to_vec(&json!({"name":package,"dist-tags":{"latest":"1.5.0"},"versions":{"1.5.0":metadata}}))?
            ));
        }

        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| -> io::Result<()> {
            let server = scope.spawn(|| -> io::Result<()> {
                while !stop.load(Ordering::Acquire) {
                    let mut stream = match registry.accept() {
                        Ok((stream, _)) => stream,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                        Err(error) => return Err(error),
                    };
                    // macOS inherits the listener's nonblocking mode. Wait for
                    // npm's request even when accept beats its first write.
                    stream.set_nonblocking(false)?;
                    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                    let mut request = BufReader::new(&mut stream);
                    let mut line = String::new();
                    request.read_line(&mut line)?;
                    let path = line.split_whitespace().nth(1).unwrap_or("").to_ascii_lowercase();
                    loop {
                        line.clear();
                        if request.read_line(&mut line)? == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    if let Some((mime, body)) = routes.get(&path) {
                        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
                        stream.write_all(body)?;
                    } else {
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
                    }
                }
                Ok(())
            });
            struct StopServer<'a>(&'a AtomicBool);
            impl Drop for StopServer<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release);
                }
            }
            let stop_on_exit = StopServer(&stop);
            let result = (|| -> io::Result<()> {
                assert_eq!(bin(&state).as_deref(), Some(runtime.as_path()));
                for (harness, package, _, sign_in) in packages {
                    install::install_npm_package_from(
                        &engine,
                        harness,
                        &op,
                        package,
                        "1.5.0",
                        Some(&runtime),
                        &origin,
                    )?;
                    let program = engine.executable(harness).expect("managed executable");
                    let launched = engine
                        .external_command(harness, &program)?
                        .arg("--version")
                        .output()?;
                    let node = runtime.join("node");
                    assert!(launched.status.success());
                    assert_eq!(
                        String::from_utf8_lossy(&launched.stdout),
                        format!("{}\n1.5.0\n--version\n", node.display())
                    );
                    let terminal = engine.terminal_setup_command(harness, SetupAction::SignIn)?;
                    let signed = Command::new("/bin/sh")
                        .args(["-c", &terminal])
                        .env("PATH", "/no-system-node-or-npm")
                        .output()?;
                    assert!(signed.status.success());
                    assert_eq!(
                        String::from_utf8_lossy(&signed.stdout),
                        format!("{}\n1.5.0\n{sign_in}\n", node.display())
                    );
                }
                Ok(())
            })();
            drop(stop_on_exit);
            server.join().expect("local registry thread")?;
            result
        })?;
        engine.shutdown();
        Ok(())
    }
}
