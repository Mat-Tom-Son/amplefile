//! Only the AmpleFile Agent's top-level, inert proposal documents appear in Settings.
use amplefile_engine::Automations;
use rustix::fs::{Dir, FileType, Mode, OFlags, openat};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    os::{
        fd::OwnedFd,
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::Path,
};

const SUFFIX: &str = ".amplefile-automation.json";
const MAX_FILES: usize = 1000;
const MAX_BYTES: u64 = 64 * 1024 * 1024;
fn root(state: &Path) -> crate::HostResult<OwnedFd> {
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
pub(super) fn document(mut file: File) -> crate::HostResult<Value> {
    let original = file.metadata()?;
    if !original.is_file() {
        return Err(crate::HostError::failure(
            "Automation document must be an ordinary file, not a link or special file.",
        ));
    }
    let oversized = || io::Error::other("Automation document exceeds the 64 MiB bound.");
    if original.len() > MAX_BYTES {
        return Err(oversized().into());
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(oversized().into());
    }
    let current = file.metadata()?;
    if bytes.len() as u64 != original.len()
        || current.len() != original.len()
        || current.mtime() != original.mtime()
        || current.mtime_nsec() != original.mtime_nsec()
        || current.ctime() != original.ctime()
        || current.ctime_nsec() != original.ctime_nsec()
    {
        return Err(crate::HostError::failure(
            "Automation document changed while it was read.",
        ));
    }
    Automations::declaration(serde_json::from_slice(&bytes)?).map_err(Into::into)
}
fn read_at(dir: &OwnedFd, name: &str) -> crate::HostResult<Value> {
    if !valid(name) {
        return Err(crate::HostError::failure(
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
pub(super) fn reviewed(state: &Path, name: &str, digest: &str) -> crate::HostResult<Value> {
    let value = read_at(&root(state)?, name)?;
    if value["digest"] != digest {
        return Err(crate::HostError::failure(
            "The Automation proposal changed. Refresh Settings to review it again.",
        ));
    }
    Ok(value)
}
pub(super) fn scan(state: &Path, registered: &[Value]) -> crate::HostResult<Value> {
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
                }) => {}
            Ok(v) => match Automations::review_declaration(state, &v["declaration"]) {
                Ok(()) => rows.push(
                    json!({"fileName":name,"title":v["declaration"]["title"],"digest":v["digest"]}),
                ),
                Err(e) => rows.push(json!({"fileName":name,"problem":e.to_string()})),
            },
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

    #[test]
    fn proposals_report_missing_folders_and_expired_times_and_keep_large_messages() -> io::Result<()>
    {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("state");
        let folder = temp.path().join("folder");
        fs::create_dir_all(state.join("management"))?;
        fs::create_dir(&folder)?;
        let connected = amplefile_core::Registry::connect(&state, &folder)?;
        let base = json!({
            "kind":"amplefile.automation-proposal","version":4,"name":"Prepare notes",
            "createdBy":"human","createdAt":"2026-12-01T00:00:00.000Z",
            "automation":{"title":"Prepare notes","trigger":{"kind":"manual"},"steps":[
                {"kind":"chat","id":"notes","connectedFolder":connected.id,"message":"Prepare notes"}
            ]}
        });
        let mut missing = base.clone();
        missing["automation"]["steps"][0]["connectedFolder"] = "space-0123456789abcdef".into();
        let mut expired = base.clone();
        expired["automation"]["trigger"] =
            json!({"kind":"at","at":"2000-01-01T00:00:00.000Z","ifMissed":"skip"});
        let mut large = base;
        large["automation"]["steps"][0]["message"] = "n".repeat(2 * 1024 * 1024).into();
        for (name, proposal) in [("missing", missing), ("expired", expired), ("large", large)] {
            fs::write(
                state.join("management").join(format!("{name}{SUFFIX}")),
                serde_json::to_vec(&proposal)?,
            )?;
        }
        let projection = scan(&state, &[])?;
        let items = projection["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(
            items[0]["problem"],
            "Automation one-time trigger must be in the future, and at most ten years ahead, when it is enabled."
        );
        assert!(items[1]["digest"].is_string());
        assert_eq!(
            items[2]["problem"],
            "The Automation references a Connected Folder that is not registered on this machine (space-0123456789abcdef)."
        );
        assert!(!state.join("automations/automations.json").exists());
        Ok(())
    }
}
