//! Only the AmpleFile Agent's top-level, inert proposal documents appear in Settings.
use amplefile_engine::Automations;
use rustix::fs::{Dir, FileType, Mode, OFlags, openat};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    os::{fd::OwnedFd, unix::ffi::OsStrExt},
    path::Path,
};

const SUFFIX: &str = ".amplefile-automation.json";
const MAX_FILES: usize = 1000;
const MAX_BYTES: u64 = 1024 * 1024;
fn root(state: &Path) -> io::Result<OwnedFd> {
    let state = amplefile_platform::directory(state)?;
    Ok(openat(
        &state,
        "management",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}
fn valid(name: &str) -> bool {
    name.len() > SUFFIX.len()
        && name.ends_with(SUFFIX)
        && Path::new(name).file_name() == Some(OsStr::new(name))
}
pub(super) fn document(file: File) -> io::Result<Value> {
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(
            "Choose a regular Automation proposal file.",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other(
            "The Automation proposal is larger than 1 MiB.",
        ));
    }
    Automations::declaration(serde_json::from_slice(&bytes)?)
}
fn read_at(dir: &OwnedFd, name: &str) -> io::Result<Value> {
    if !valid(name) {
        return Err(io::Error::other(
            "Choose a proposal in the AmpleFile Agent’s working folder.",
        ));
    }
    document(File::from(openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?))
}
pub(super) fn reviewed(state: &Path, name: &str, digest: &str) -> io::Result<Value> {
    let value = read_at(&root(state)?, name)?;
    if value["digest"] != digest {
        return Err(io::Error::other(
            "The Automation proposal changed. Refresh Settings to review it again.",
        ));
    }
    Ok(value)
}
pub(super) fn scan(state: &Path, registered: &[Value]) -> io::Result<Value> {
    let dir = match root(state) {
        Ok(dir) => dir,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(json!({"items":[],"truncated":false}));
        }
        Err(e) => return Err(e),
    };
    let mut files = BTreeSet::new();
    let mut truncated = false;
    for entry in Dir::read_from(&dir)? {
        let entry = entry?;
        if !matches!(
            entry.file_type(),
            FileType::RegularFile | FileType::Symlink | FileType::Unknown
        ) {
            continue;
        }
        let Some(name) = OsStr::from_bytes(entry.file_name().to_bytes())
            .to_str()
            .filter(|n| valid(n))
        else {
            continue;
        };
        files.insert(name.to_owned());
        if files.len() > MAX_FILES {
            files.pop_last();
            truncated = true;
        }
    }
    let mut rows = Vec::new();
    for name in files {
        match read_at(&dir, &name) {
            Ok(v)
                if registered.iter().any(|r| {
                    r["automationId"] == v["declaration"]["id"] && r["digest"] == v["digest"]
                }) =>
            {
                ()
            }
            Ok(v) => rows.push(
                json!({"fileName":name,"title":v["declaration"]["title"],"digest":v["digest"]}),
            ),
            Err(e) => rows.push(json!({"fileName":name,"problem":e.to_string()})),
        }
    }
    Ok(json!({"items":rows,"truncated":truncated}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn top_level_only_and_never_follow_a_proposal_link() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let r = temp.path().join("management");
        fs::create_dir_all(r.join("nested"))?;
        fs::write(r.join("bad.amplefile-automation.json"), b"broken")?;
        fs::write(
            r.join("nested/hidden.amplefile-automation.json"),
            b"also broken",
        )?;
        symlink(temp.path(), r.join("outside.amplefile-automation.json"))?;
        let result = scan(temp.path(), &[])?;
        let items = result["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|v| v["problem"].is_string()));
        assert!(reviewed(temp.path(), "../outside.amplefile-automation.json", "test").is_err());
        Ok(())
    }
}
