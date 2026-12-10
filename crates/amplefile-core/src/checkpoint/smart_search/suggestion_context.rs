//! Bounded, read-only material for the folder's suggested requests.
use super::*;
use std::{
    collections::BTreeSet,
    io::BufRead,
    sync::atomic::{AtomicBool, Ordering},
};

fn check(cancel: &AtomicBool) -> crate::CoreResult<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::Interrupted,
            "Left the folder.",
        ));
    }
    Ok(())
}
fn clipped(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn items(policy: &Policy<'_>, path: &Path, cancel: &AtomicBool) -> crate::CoreResult<Vec<Value>> {
    let mut dir = rustix::io::dup(&policy.scope.root)?;
    let mut relative_dir = PathBuf::new();
    let mut git = Vec::new();
    if !path.as_os_str().is_empty() {
        relative(path)?;
    }
    for component in path.components() {
        check(cancel)?;
        if let Some(rule) = read_gitignore(&dir, &policy.scope.path.join(&relative_dir))? {
            git.push(rule);
        }
        let name = component
            .as_os_str()
            .to_str()
            .ok_or_else(|| invalid("Invalid folder."))?;
        relative_dir.push(name);
        if name.starts_with('.') || policy.excluded(&relative_dir, true, &git) {
            return Err(invalid("Excluded folder.").into());
        }
        dir = policy.child(&dir, name)?;
    }
    if let Some(rule) = read_gitignore(&dir, &policy.scope.path.join(path))? {
        git.push(rule);
    }
    let mut entries = Vec::new();
    let mut excerpts = 0;
    for entry in fs::Dir::read_from(&dir)? {
        check(cancel)?;
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(stat) = fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        let ty = DiskType::from_raw_mode(stat.st_mode);
        let folder = ty == DiskType::Directory;
        let rel = path.join(name);
        if !(folder || ty == DiskType::RegularFile) || policy.excluded(&rel, folder, &git) {
            continue;
        }
        if folder && policy.child(&dir, name).is_err() {
            continue;
        }
        let mut item = json!({"name":clipped(name,90),"kind":if folder {"folder"} else {"file"}});
        let text = rel.extension().and_then(|e| e.to_str()).is_some_and(|s| {
            ["md", "txt", "csv", "tsv"]
                .iter()
                .any(|ext| s.eq_ignore_ascii_case(ext))
        });
        if !folder && text && excerpts < 3 {
            excerpts += 1;
            if let Ok(file) = file_at(&dir, name) {
                let meta = file.metadata()?;
                // Opening a dataless file would hydrate it merely by showing Info.
                if !(cfg!(target_os = "macos") && meta.len() > 0 && meta.blocks() == 0) {
                    let mut bytes = Vec::new();
                    if file.take(1024).read_to_end(&mut bytes).is_ok() && !bytes.contains(&0) {
                        let usable = match std::str::from_utf8(&bytes) {
                            Ok(s) => Some(s),
                            Err(e) if e.error_len().is_none() && bytes.len() == 1024 => {
                                std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()
                            }
                            Err(_) => None,
                        };
                        if let Some(s) = usable {
                            item["excerpt"] = json!(clipped(s, 220));
                        }
                    }
                }
            }
        }
        entries.push(item);
        if entries.len() == 32 {
            break;
        }
    }
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(entries)
}

fn recent_chats(metadata: &OwnedFd, cancel: &AtomicBool) -> crate::CoreResult<Vec<Value>> {
    let Some(dir) = optional(child_dir(metadata, "conversations"))? else {
        return Ok(vec![]);
    };
    let mut latest = BTreeSet::new();
    for entry in fs::Dir::read_from(&dir)? {
        check(cancel)?;
        let entry = entry?;
        let Some(id) = entry
            .file_name()
            .to_str()
            .ok()
            .and_then(|s| s.strip_suffix(".jsonl"))
            .filter(|id| crate::valid_chat_id(id))
        else {
            continue;
        };
        let Ok(stat) = fs::statat(&dir, entry.file_name(), AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        if DiskType::from_raw_mode(stat.st_mode) == DiskType::RegularFile {
            latest.insert((stat.st_mtime, stat.st_mtime_nsec, id.to_owned()));
            if latest.len() > 4 {
                latest.pop_first();
            }
        }
    }
    let mut result = Vec::new();
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    for (_, _, id) in latest.into_iter().rev() {
        let Ok(file) = file_at(&dir, &format!("{id}.jsonl")) else {
            continue;
        };
        let before = file.metadata()?;
        let mut reader = BufReader::new((&file).take(MAX_BYTES));
        let mut builder = crate::chats::SummaryBuilder::new(&id);
        let mut request = String::new();
        let mut line = Vec::new();
        let mut count = 0;
        let mut truncated = before.len() > MAX_BYTES;
        loop {
            check(cancel)?;
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            if line.len() > 1024 * 1024 || count >= 5000 {
                truncated = true;
                break;
            }
            if let Some(msg) = crate::chats::parse_line(&line) {
                count += 1;
                if msg.role == "user" {
                    request = clipped(&msg.content, 180);
                }
                builder.observe(msg);
            }
        }
        if identity(&file.metadata()?) != identity(&before) {
            continue;
        }
        if let Some(chat) = builder.finish() {
            let mut summary = json!({"title":clipped(&chat.title,80)});
            if !truncated {
                summary["request"] = json!(request);
            }
            result.push(summary);
        }
    }
    Ok(result)
}

pub fn folder_suggestion_context(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    cancel: &AtomicBool,
) -> crate::CoreResult<Value> {
    let scope = Scope::new(state, folder, false)?;
    let rows = items(&Policy::new(&scope)?, path, cancel)?;
    let metadata = child_dir(&scope.root, ".amplefile")?;
    let chats = recent_chats(&metadata, cancel)?;
    check(cancel)?;
    let name = if path.as_os_str().is_empty() {
        folder.name.clone()
    } else {
        format!("{}/{}", folder.name, path.display())
    };
    let name: String = name
        .chars()
        .rev()
        .take(300)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok(json!({
        "folder": name,
        "items": rows,
        "recentChats": chats,
        "role": crate::read_role(&folder.root),
        "workerInstructions": clipped(&crate::worker_instructions(state,&folder.id)?,700)
    }))
}
