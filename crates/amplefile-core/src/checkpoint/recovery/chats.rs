//! Move portable and profile-owned Chat transcripts into and out of Recently Deleted.
use super::*;

pub(super) const AGENT_SCOPE: &str = "amplefile-agent";

pub(super) fn chat_directory(scope: &Scope) -> crate::CoreResult<OwnedFd> {
    let metadata = crate::chats::pinned_metadata(&scope.path, &scope.id)?;
    child_dir(&metadata, "conversations")
}

pub(super) fn agent_chat_directory(state: &Path, create: bool) -> crate::CoreResult<OwnedFd> {
    let open = if create { ensure_dir_at } else { child_dir };
    let management = open(&crate::portable::root_dir_no_link(state)?, "management")?;
    open(&open(&management, ".amplefile")?, "conversations")
}

fn verify_chat_directory(parent: &OwnedFd, live: OwnedFd) -> crate::CoreResult<()> {
    let a = fs::fstat(&live)?;
    let b = fs::fstat(parent)?;
    if (a.st_dev, a.st_ino) != (b.st_dev, b.st_ino) {
        return Err(invalid("The Chat directory changed.").into());
    }
    Ok(())
}

pub(super) fn agent_chat_entry(m: &Value) -> bool {
    m["reason"] == "agent.chat.delete" && m["connectedFolderId"] == AGENT_SCOPE
}

pub(super) fn deleted_chat_id(m: &Value) -> Option<&str> {
    let name = m["payload"]["name"].as_str()?;
    let chat = name.strip_suffix(".jsonl")?;
    let reason = if m["connectedFolderId"] == AGENT_SCOPE {
        "agent.chat.delete"
    } else {
        "chats.delete"
    };
    (m["reason"] == reason
        && m["kind"] == "file"
        && crate::valid_chat_id(chat)
        && m["originalPath"] == format!(".amplefile/conversations/{name}"))
    .then_some(chat)
}
pub fn delete_chat(
    state: &Path,
    folder: &ConnectedFolder,
    chat: &str,
    receipt: &str,
) -> crate::CoreResult<Value> {
    let scope = Scope::new(state, folder, true)?;
    delete_chat_at(state, folder.into(), chat, receipt, || {
        chat_directory(&scope).map_err(Into::into)
    })
}

pub fn delete_agent_chat(state: &Path, chat: &str, receipt: &str) -> crate::CoreResult<Value> {
    let root = state.join("management");
    delete_chat_at(
        state,
        RecoveryOwner {
            id: AGENT_SCOPE,
            name: "AmpleFile Agent",
            root: &root,
        },
        chat,
        receipt,
        || agent_chat_directory(state, false).map_err(Into::into),
    )
}

fn delete_chat_at(
    state: &Path,
    owner: RecoveryOwner<'_>,
    chat: &str,
    receipt: &str,
    open_parent: impl Fn() -> io::Result<OwnedFd>,
) -> crate::CoreResult<Value> {
    let parent = open_parent()?;
    let summary = crate::chats::chat_summary_at(&parent, chat)?;
    let name = format!("{chat}.jsonl");
    let path = Path::new(".amplefile/conversations").join(&name);
    let file = crate::portable::file_at(&parent, &name)?;
    fs::flock(&file, FlockOperation::LockExclusive)?;
    let original = fs::fstat(&file)?;
    if original.st_nlink != 1 {
        return Err(invalid("Expected a Chat transcript with one file link.").into());
    }
    let source = DeleteSource {
        check_parent: &|| verify_chat_directory(&parent, open_parent()?).map_err(Into::into),
        reason: DeleteReason::Chat(&summary.title),
        parent: &parent,
        path: &path,
        name: &name,
        kind: "file",
        original,
    };
    let recovery = keep_in_recently_deleted(state, owner, &source, receipt, &[])?;
    Ok(json!({"conversationId":chat,"recentlyDeleted":recovery}))
}

pub(super) fn restore_chat_payload(
    state: &Path,
    entries: &OwnedFd,
    id: &str,
    initial: &Value,
    open_parent: impl Fn() -> io::Result<OwnedFd>,
) -> crate::CoreResult<bool> {
    let dir = child_dir(entries, id)?;
    if entry_manifest(&dir, id)? != *initial {
        return Err(invalid("The recovery record changed.").into());
    }
    let manifest = read_entry(&dir, id, true)?;
    if !manifest["held"].is_null() {
        return Err(invalid("The deleted Chat is held for recovery.").into());
    }
    let payload = child_dir(&dir, "payload")?;
    let leaf = value_text(&manifest["payload"], "name")?;
    let pinned = fs::statat(&payload, leaf, AtFlags::SYMLINK_NOFOLLOW)?;
    let parent = open_parent()?;
    let name = CString::new(leaf).map_err(io::Error::other)?;
    let verify = || {
        verify_chat_directory(&parent, open_parent()?)?;
        let item = fs::statat(&payload, leaf, AtFlags::SYMLINK_NOFOLLOW)?;
        if (item.st_dev, item.st_ino) != (pinned.st_dev, pinned.st_ino)
            || DiskType::from_raw_mode(item.st_mode) != DiskType::RegularFile
            || item.st_nlink != 1
        {
            return Err(invalid("The deleted Chat changed."));
        }
        Ok(())
    };
    verify()?;
    let transfer = move_checked(state, &payload, &name, &parent, &name, verify, || Ok(()))?;
    if transfer.original_removed {
        fs::fsync(&parent)?;
        fs::unlinkat(&dir, "payload", AtFlags::REMOVEDIR)?;
        fs::unlinkat(&dir, "manifest.json", AtFlags::empty())?;
        fs::unlinkat(entries, id, AtFlags::REMOVEDIR)?;
        fs::fsync(entries)?;
    }
    Ok(!transfer.original_removed)
}
