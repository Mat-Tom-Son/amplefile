//! Import the redistributable Node and npm distribution from Linux 0.4.1.
use serde_json::{Value, json};
use std::{ffi::OsStr, fs, io, os::unix::fs::PermissionsExt, path::Path, process::Command};

// The bundled linux-x64 executable from the release's pinned Node 26.13.1.
const NODE_SHA256: &str = "d931c649850ffa7155b8ceffb400dc916ef325866e509cc52ae36e33e8fbb9a9";
const NPM: &str = "lib/node_modules/npm";

pub fn stage(source: &Path, stage: &Path, files: &mut Value) -> io::Result<()> {
    fs::create_dir_all(stage.join("node-runtime/bin"))?;
    for (from, to, executable) in [
        ("node", "bin/node", true),
        ("LICENSE-node", "LICENSE", false),
        ("LICENSE-npm", "LICENSE-npm", false),
    ] {
        let name = format!("node-runtime/{to}");
        files[&name] = super::copy(&source.join(from), &stage.join(&name), executable)?;
    }
    if files["node-runtime/bin/node"]["sha256"] != NODE_SHA256 {
        return Err(io::Error::other(
            "Expected the Linux 0.4.1 Node executable.",
        ));
    }
    copy_npm(&source.join(NPM), stage, Path::new(NPM), files)?;
    let name = "node-runtime/bin/npm";
    let wrapper = stage.join(name);
    fs::write(
        &wrapper,
        "#!/bin/sh\nexec \"${0%/*}/node\" \"${0%/*}/../lib/node_modules/npm/bin/npm-cli.js\" \"$@\"\n",
    )?;
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))?;
    files[name] = json!({"bytes":wrapper.metadata()?.len(),"sha256":super::digest(&wrapper)?});
    // Verify against the bundled Node with no system binaries on PATH.
    let npm = Command::new(wrapper)
        .env("PATH", "")
        .arg("--version")
        .output()?;
    if !npm.status.success() || npm.stdout.is_empty() {
        return Err(io::Error::other(
            "The bundled npm could not run on bundled Node.",
        ));
    }
    Ok(())
}

fn copy_npm(source: &Path, stage: &Path, relative: &Path, files: &mut Value) -> io::Result<()> {
    fs::create_dir_all(stage.join("node-runtime").join(relative))?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let leaf = entry.file_name();
        // npm can include checkout tooling and configuration in a source tree.
        // The release distribution can include its built-in npmrc.
        if leaf == OsStr::new(".git") {
            return Err(io::Error::other(
                "Use the packaged release's npm distribution.",
            ));
        }
        let child = relative.join(leaf);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_npm(&entry.path(), stage, &child, files)?;
        } else if kind.is_file() {
            let name = format!("node-runtime/{}", child.display());
            let executable = entry.metadata()?.permissions().mode() & 0o111 != 0;
            files[&name] = super::copy(&entry.path(), &stage.join(&name), executable)?;
        } else {
            return Err(io::Error::other(
                "Unexpected entry in the npm distribution.",
            ));
        }
    }
    Ok(())
}
