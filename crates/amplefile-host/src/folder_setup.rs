//! The interactive setup offer belongs to this computer and a single portable
//! identity. The launch receipt and Chat stay stable across windows and restarts.
use crate::HostClient;
use amplefile_core::ConnectedFolder;
use amplefile_engine::{TurnRecord, TurnRequest};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn path(state: &Path, folder: &str) -> PathBuf {
    state
        .join("native-window/setup-offers")
        .join(format!("{:x}", Sha256::digest(folder.as_bytes())))
}

pub(crate) fn offer(state: &Path, folder: &str) -> crate::HostResult<()> {
    let dest = path(state, folder);
    let dir = dest
        .parent()
        .ok_or_else(|| io::Error::other("Missing setup offer folder."))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut prepared = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(prepared, "{}", Uuid::new_v4())?;
    prepared.as_file().sync_all()?;
    match prepared.persist_noclobber(&dest) {
        Ok(_) => fs::File::open(dir)?.sync_all().map_err(Into::into),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error.into()),
    }
}

pub fn offered(state: &Path, folder: &str) -> crate::HostResult<bool> {
    path(state, folder).try_exists().map_err(Into::into)
}

#[allow(
    clippy::large_enum_variant,
    reason = "Outcome is a public type consumed by the desktop."
)]
pub enum Outcome {
    Dismissed,
    AlreadyAnswered,
    NeedsModel,
    Started(TurnRecord),
}
pub enum Choice {
    SetUp,
    Dismiss,
    Organize,
}
pub fn choose(
    state: &Path,
    folder: &ConnectedFolder,
    choice: Choice,
) -> crate::HostResult<Outcome> {
    if matches!(choice, Choice::Organize) {
        return start(state, folder, Uuid::new_v4(), "Organize this folder.");
    }
    let path = path(state, &folder.id);
    let lock = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Outcome::AlreadyAnswered),
        Err(e) => return Err(e.into()),
    };
    lock.lock()?;
    let data = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Outcome::AlreadyAnswered),
        Err(e) => return Err(e.into()),
    };
    let id = Uuid::parse_str(data.trim()).map_err(io::Error::other)?;
    let result = if matches!(choice, Choice::Dismiss) {
        Outcome::Dismissed
    } else {
        start(state, folder, id, "Set up this Connected Folder for me.")?
    };
    if !matches!(result, Outcome::NeedsModel) {
        fs::remove_file(&path)?;
        fs::File::open(
            path.parent()
                .ok_or_else(|| io::Error::other("Missing setup offer folder."))?,
        )?
        .sync_all()?;
    }
    Ok(result)
}

fn start(
    state: &Path,
    folder: &ConnectedFolder,
    id: Uuid,
    prompt: &str,
) -> crate::HostResult<Outcome> {
    let client = HostClient::launch(state)?;
    // A crash after the Engine accepted this offer and before its file was
    // removed reopens that same Chat. A new user request never re-runs it.
    if let Ok(record) = client.get(id) {
        if record.connected_folder_id.as_deref() == Some(&folder.id)
            && record.request.prompt == prompt
        {
            return Ok(Outcome::Started(record));
        }
        return Err(crate::HostError::failure(
            "The setup turn belongs to another Chat.",
        ));
    }
    let chat_id = format!("conversation-{id}");
    let model = match client.resolve_model(Some(&folder.id), Some(&chat_id)) {
        Ok(m) => m,
        Err(error) => {
            if !client.model_catalog(false)?.iter().any(|h| h.ready()) {
                return Ok(Outcome::NeedsModel);
            }
            return Err(error.into());
        }
    };
    let request = TurnRequest {
        id,
        chat_id,
        cwd: folder.root.clone(),
        prompt: prompt.into(),
        harness: model.id,
        model: Some(model.model),
    };
    client
        .start_worker(request, &folder.id)
        .map(Outcome::Started)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    #[test]
    fn portable_identity_and_concurrent_answers() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let state = tmp.path().join("profile");
        let root = tmp.path().join("Workshop");
        fs::create_dir(&root)?;
        let (folder, minted) = amplefile_core::Registry::connect_with_identity(&state, &root)?;
        assert!(minted);
        assert!(!amplefile_core::Registry::connect_with_identity(&state, &root)?.1);
        offer(&state, &folder.id)?;
        assert!(offered(&state, &folder.id)?);
        let sync = Arc::new(Barrier::new(2));
        let outcomes = std::thread::scope(|s| {
            let handles: Vec<_> = (0..2)
                .map(|_| {
                    let b = sync.clone();
                    let state = &state;
                    let folder = &folder;
                    s.spawn(move || {
                        b.wait();
                        choose(state, folder, Choice::Dismiss)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect::<crate::HostResult<Vec<_>>>()
        })?;
        assert_eq!(
            outcomes
                .iter()
                .filter(|x| matches!(x, Outcome::Dismissed))
                .count(),
            1
        );
        assert_eq!(
            outcomes
                .iter()
                .filter(|x| matches!(x, Outcome::AlreadyAnswered))
                .count(),
            1
        );
        assert!(!offered(&state, &folder.id)?);
        let moved = tmp.path().join("Moved");
        fs::rename(&root, &moved)?;
        let (same, new) = amplefile_core::Registry::connect_with_identity(&state, &moved)?;
        assert_eq!(same.id, folder.id);
        assert!(!new);
        Ok(())
    }
}
