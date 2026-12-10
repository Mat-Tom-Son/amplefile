use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
const MAX: u64 = 4 * 1024 * 1024;
fn limits() -> Value {
    json!({
        "maxFileBytes": MAX,
        "maxDiffBytes": MAX,
        "maxDiffLines": 200000,
        "maxLineCharacters": 65536,
        "maxDiffCells": 16000000
    })
}
fn checkpoint(history: &OwnedFd, id: &str) -> crate::CoreResult<Checkpoint> {
    if !id.strip_prefix("cp-").is_some_and(|p| {
        (10..=80).contains(&p.len()) && p.bytes().all(|b| b == b'-' || b.is_ascii_alphanumeric())
    }) {
        return Err(invalid("Invalid History checkpoint id.").into());
    }
    let cp: Checkpoint = json_at(
        &child_dir(history, "checkpoints")?,
        &format!("{id}.json"),
        128 * 1024 * 1024,
    )?;
    if cp.summary.checkpoint_id != id || cp.schema_version != "0.2.0" {
        return Err(invalid("Invalid History checkpoint.").into());
    }
    Ok(cp)
}
pub fn checkpoint_skipped_reasons(
    state: &Path,
    folder: &ConnectedFolder,
    id: &str,
) -> crate::CoreResult<BTreeMap<String, usize>> {
    let scope = Scope::new(state, folder, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    let mut counts = BTreeMap::new();
    for file in checkpoint(&history, id)?.skipped_files {
        *counts.entry(file.reason).or_default() += 1
    }
    Ok(counts)
}
fn check_path(scope: &Scope, path: &Path) -> crate::CoreResult<()> {
    let txt = relative(path)?;
    if txt.len() > 1024 || txt.chars().any(char::is_control) || txt.as_bytes().get(1) == Some(&b':')
    {
        return Err(
            invalid("History requires a bounded relative filename without controls.").into(),
        );
    }
    scope.check_read_path(path)?;
    if let Ok((dir, name)) = scope.parent(path)
        && let Ok(st) = fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
        && DiskType::from_raw_mode(st.st_mode) == DiskType::Symlink
    {
        return Err(invalid("History cannot review a symbolic link.").into());
    }
    Ok(())
}
fn set(mut base: Value, status: &str, reason: Option<&str>) -> Value {
    base["status"] = json!(status);
    if let Some(reason) = reason {
        base["reason"] = json!(reason)
    }
    base
}
fn binary_control(b: u8) -> bool {
    matches!(b,0..=8|11|12|14..=31|127)
}
fn classify(base: Value, bytes: Vec<u8>) -> Value {
    match String::from_utf8(bytes) {
        Err(_) => set(base, "binary", Some("invalid_utf8")),
        Ok(s) if s.bytes().any(binary_control) => set(base, "binary", Some("binary_content")),
        Ok(s) => {
            let mut row = set(base, "text", None);
            row["text"] = json!(s);
            row
        }
    }
}
fn released_status(
    base: Value,
    document: &RecordedFile,
    history: &OwnedFd,
) -> crate::CoreResult<Value> {
    let mut base = base;
    base["sizeBytes"] = json!(document.size_bytes);
    base["hashSha256"] = json!(document.hash_sha256);
    base["hashVerified"] = json!(false);
    if document.size_bytes > MAX {
        return Ok(set(base, "too_large", Some("file_size_limit")));
    }
    let mut file = match object(history, &document.hash_sha256) {
        Ok(f) => f,
        Err(e) => {
            return Ok(set(
                base,
                "unavailable",
                Some(if e.kind() == io::ErrorKind::NotFound {
                    "missing_blob"
                } else {
                    "unreadable"
                }),
            ));
        }
    };
    let m = file.metadata()?;
    let mut bytes = Vec::new();
    (&mut file).take(MAX + 1).read_to_end(&mut bytes)?;
    if !same(&m, &file.metadata()?) {
        return Ok(set(base, "unavailable", Some("changed_during_read")));
    }
    if bytes.len() as u64 != document.size_bytes
        || format!("{:x}", Sha256::digest(&bytes)) != document.hash_sha256
    {
        return Ok(set(base, "unavailable", Some("corrupt_blob")));
    }
    base["hashVerified"] = json!(true);
    Ok(classify(base, bytes))
}
fn observation(history: &OwnedFd, id: &str, path: &Path) -> crate::CoreResult<Value> {
    let cp = checkpoint(history, id)?;
    let mut base = json!({"source":"checkpoint","checkpointId":id});
    let safe = |p: &str| relative(Path::new(p)).is_ok();
    if !matches!(cp.summary.scope.as_str(), "full" | "targeted")
        || DateTime::parse_from_rfc3339(&cp.summary.created_at).is_err()
        || cp
            .files
            .iter()
            .any(|f| !safe(&f.path) || !valid_hash(&f.hash_sha256))
        || cp
            .capture_roots
            .iter()
            .chain(&cp.delete_on_restore)
            .any(|p| !p.is_empty() && !safe(p))
    {
        return Ok(set(base, "unavailable", Some("invalid_checkpoint")));
    }
    base["capturedAt"] = json!(cp.summary.created_at);
    let covers = |r: &str| r.is_empty() || path.starts_with(r);
    let mut files = cp.files.iter().filter(|f| path == Path::new(&f.path));
    let file = files.next();
    if files.next().is_some() {
        return Ok(set(base, "unavailable", Some("invalid_checkpoint")));
    }
    if let Some(skip) = cp.skipped_files.iter().find(|r| covers(&r.path)) {
        if Path::new(&skip.path) == path {
            base["sizeBytes"] = json!(skip.size_bytes)
        }
        return Ok(set(
            base,
            "uncaptured",
            Some(&format!("skipped_{}", skip.reason)),
        ));
    }
    if let Some(file) = file {
        return released_status(base, file, history);
    }
    if cp.directories.iter().any(|p| path == Path::new(p)) {
        return Ok(set(base, "unavailable", Some("not_regular_file")));
    }
    if path.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|s| excluded(s) || office_lock(s))
    }) {
        return Ok(set(base, "uncaptured", Some("skipped_excluded")));
    }
    if cp.summary.scope == "full"
        || cp
            .capture_roots
            .iter()
            .chain(&cp.delete_on_restore)
            .any(|p| covers(p))
    {
        Ok(set(base, "absent", None))
    } else {
        Ok(set(base, "uncaptured", Some("outside_capture")))
    }
}
fn live(scope: &Scope, path: &Path) -> crate::CoreResult<Value> {
    let mut base = json!({"source":"current","observedAt":date(SystemTime::now())});
    let mut file = match scope
        .parent(path)
        .and_then(|(dir, name)| file_at(&dir, &name))
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(set(base, "absent", None)),
        Err(e) => {
            return Ok(set(
                base,
                "unavailable",
                Some(if e.kind() == io::ErrorKind::InvalidData {
                    "not_regular_file"
                } else {
                    "unreadable"
                }),
            ));
        }
    };
    let before = file.metadata()?;
    if before.len() > MAX {
        base["sizeBytes"] = json!(before.len());
        return Ok(set(base, "too_large", Some("file_size_limit")));
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX + 1).read_to_end(&mut bytes)?;
    let current = scope
        .parent(path)
        .and_then(|(dir, name)| file_at(&dir, &name)?.metadata().map_err(Into::into));
    if current.is_err()
        || !same(&before, &current?)
        || !same(&before, &file.metadata()?)
        || bytes.len() as u64 != before.len()
    {
        return Ok(set(base, "unavailable", Some("changed_during_read")));
    }
    base["sizeBytes"] = json!(bytes.len());
    base["hashSha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
    base["hashVerified"] = json!(true);
    Ok(classify(base, bytes))
}
#[derive(Default)]
pub struct HistoryRange<'a> {
    pub offset: Option<u64>,
    pub length: Option<usize>,
    pub expected_sha256: Option<&'a str>,
}
fn page(
    history: &OwnedFd,
    obs: &Value,
    offset: u64,
    length: usize,
) -> crate::CoreResult<Option<Value>> {
    if !(4..=MAX as usize).contains(&length) {
        return Err(invalid("Choose a byte range between 4 bytes and 4 MiB.").into());
    }
    let (Some(hash), Some(total)) = (obs["hashSha256"].as_str(), obs["sizeBytes"].as_u64()) else {
        return Ok(None);
    };
    if !matches!(
        obs["status"].as_str(),
        Some("text" | "too_large" | "binary")
    ) {
        return Ok(None);
    }
    if offset > total {
        return Err(invalid("Byte offset is beyond the saved file.").into());
    }
    let mut base = json!({
        "offsetBytes": offset,
        "lengthBytes": 0,
        "totalBytes": total,
        "nextOffsetBytes": null,
        "complete": false,
        "hashSha256": hash,
        "hashVerified": false
    });
    let mut file = match object(history, hash) {
        Ok(f) => f,
        Err(_) => return Ok(Some(set(base, "unavailable", Some("missing_blob")))),
    };
    let before = file.metadata()?;
    if before.len() != total {
        return Ok(Some(set(base, "unavailable", Some("corrupt_blob"))));
    }
    let mut pos = 0u64;
    let mut digest = Sha256::new();
    let mut buf = vec![0; 65536];
    let mut chosen = Vec::new();
    let mut tail = Vec::new();
    let mut binary = None;
    while pos < total {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
        if binary.is_none() {
            tail.extend_from_slice(&buf[..n]);
            match std::str::from_utf8(&tail) {
                Ok(_) => {
                    if tail.iter().copied().any(binary_control) {
                        binary = Some("binary_content")
                    }
                    tail.clear()
                }
                Err(e) if e.error_len().is_none() => {
                    if tail[..e.valid_up_to()].iter().copied().any(binary_control) {
                        binary = Some("binary_content")
                    }
                    tail.drain(..e.valid_up_to());
                }
                Err(_) => binary = Some("invalid_utf8"),
            }
        }
        let from = offset.max(pos);
        let to = (offset.saturating_add(length as u64 + 3)).min(pos + n as u64);
        if from < to {
            chosen.extend_from_slice(&buf[(from - pos) as usize..(to - pos) as usize]);
        }
        pos += n as u64;
    }
    if !tail.is_empty() && binary.is_none() {
        binary = Some("invalid_utf8")
    }
    if !same(&before, &file.metadata()?)
        || !object(history, hash)
            .and_then(|f| f.metadata().map_err(Into::into))
            .is_ok_and(|m| same(&before, &m))
    {
        return Ok(Some(set(base, "unavailable", Some("changed_during_read"))));
    }
    if pos != total || format!("{:x}", digest.finalize()) != hash {
        return Ok(Some(set(base, "unavailable", Some("corrupt_blob"))));
    }
    base["hashVerified"] = json!(true);
    if let Some(reason) = binary {
        return Ok(Some(set(base, "binary", Some(reason))));
    }
    if chosen.first().is_some_and(|b| b & 0xc0 == 0x80) {
        return Err(invalid("Byte offset must start at a UTF-8 character boundary.").into());
    }
    let mut n = length.min(chosen.len());
    while n > 0 && chosen.get(n).is_some_and(|b| b & 0xc0 == 0x80) {
        n -= 1
    }
    base["text"] = json!(std::str::from_utf8(&chosen[..n]).map_err(io::Error::other)?);
    base["lengthBytes"] = json!(n);
    let end = offset + n as u64;
    base["nextOffsetBytes"] = json!((end < total).then_some(end));
    base["complete"] = json!(offset == 0 && end == total);
    Ok(Some(set(base, "text", None)))
}
pub fn read_history_file(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    id: &str,
    range: HistoryRange,
) -> crate::CoreResult<Value> {
    let scope = Scope::new(state, folder, false)?;
    check_path(&scope, path)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockShared)?;
    let obs = observation(&history, id, path)?;
    if let Some(h) = range.expected_sha256
        && (!valid_hash(h) || obs["hashSha256"] != h)
    {
        return Err(invalid("The saved file does not match the expected digest.").into());
    }
    let mut output = json!({"schemaVersion":1,"path":path,"observation":obs,"limits":limits()});
    if (range.offset.is_some() || range.length.is_some())
        && let Some(value) = page(
            &history,
            &obs,
            range.offset.unwrap_or(0),
            range.length.unwrap_or(MAX as usize),
        )?
    {
        output["range"] = value
    }
    check_path(&scope, path)?;
    scope.verify_root()?;
    Ok(output)
}
pub fn compare_history_file(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    from: &str,
    to: Option<&str>,
) -> crate::CoreResult<Value> {
    let scope = Scope::new(state, folder, false)?;
    check_path(&scope, path)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockShared)?;
    let before = observation(&history, from, path)?;
    let after = if let Some(to) = to {
        observation(&history, to, path)?
    } else {
        live(&scope, path)?
    };
    let present = |v: &Value| {
        v["hashVerified"] == true && matches!(v["status"].as_str(), Some("text" | "binary"))
    };
    let change = match (before["status"].as_str(), after["status"].as_str()) {
        (Some("absent"), Some("absent")) => "unchanged",
        (Some("absent"), _) if present(&after) => "added",
        (_, Some("absent")) if present(&before) => "deleted",
        _ if present(&before) && present(&after) => {
            if before["hashSha256"] == after["hashSha256"] {
                "unchanged"
            } else {
                "modified"
            }
        }
        _ => "unknown",
    };
    let diff = if change == "unchanged" {
        json!({"status":"not_needed","truncated":false})
    } else {
        make_diff(path_text(path)?, &before, &after)
    };
    check_path(&scope, path)?;
    scope.verify_root()?;
    Ok(json!({
        "schemaVersion": 1,
        "path": path,
        "before": before,
        "after": after,
        "change": change,
        "diff": diff,
        "limits": limits()
    }))
}
fn make_diff(path: &str, before: &Value, after: &Value) -> Value {
    let supported = |v: &Value| matches!(v["status"].as_str(), Some("absent" | "text"));
    if !supported(before) || !supported(after) {
        return json!({"status":"unsupported","reason":"content_unavailable","truncated":false});
    }
    let limited = |s: &str| json!({"status":"limited","reason":s,"truncated":true});
    let left: Vec<_> = before["text"]
        .as_str()
        .unwrap_or("")
        .split_inclusive('\n')
        .collect();
    let right: Vec<_> = after["text"]
        .as_str()
        .unwrap_or("")
        .split_inclusive('\n')
        .collect();
    if left.len().max(right.len()) > 200000 {
        return limited("line_limit");
    }
    if left
        .iter()
        .chain(&right)
        .any(|s| s.encode_utf16().count() > 65536)
    {
        return limited("long_line");
    }
    let common = left.iter().zip(&right).take_while(|(a, b)| a == b).count();
    let suffix = left[common..]
        .iter()
        .rev()
        .zip(right[common..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let l = &left[common..left.len() - suffix];
    let r = &right[common..right.len() - suffix];
    let w = r.len() + 1;
    if (l.len() + 1).saturating_mul(w) > 16_000_000 {
        return limited("computation_limit");
    }
    let mut lcs = vec![0u32; (l.len() + 1) * w];
    for i in (0..l.len()).rev() {
        for j in (0..r.len()).rev() {
            lcs[i * w + j] = if l[i] == r[j] {
                1 + lcs[(i + 1) * w + j + 1]
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            }
        }
    }
    let mut lines: Vec<_> = left[..common].iter().map(|&v| (' ', v)).collect();
    let (mut i, mut j) = (0, 0);
    while i < l.len() || j < r.len() {
        if i < l.len() && j < r.len() && l[i] == r[j] {
            lines.push((' ', l[i]));
            i += 1;
            j += 1;
        } else if i < l.len() && (j == r.len() || lcs[(i + 1) * w + j] >= lcs[i * w + j + 1]) {
            lines.push(('-', l[i]));
            i += 1;
        } else {
            lines.push(('+', r[j]));
            j += 1;
        }
    }
    lines.extend(left[left.len() - suffix..].iter().map(|&v| (' ', v)));
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for (i, (tag, _)) in lines.iter().enumerate().filter(|(_, l)| l.0 != ' ') {
        let _ = tag;
        let a = i.saturating_sub(3);
        let b = (i + 4).min(lines.len());
        if let Some(prev) = hunks.last_mut()
            && a <= prev.1
        {
            prev.1 = b
        } else {
            hunks.push((a, b))
        }
    }
    let head = |v: &Value, side: &str| {
        if v["status"] == "absent" {
            "/dev/null".into()
        } else {
            json!(format!("{side}/{path}")).to_string()
        }
    };
    let mut out = format!(
        "--- {}\t{}\n+++ {}\t{}\n",
        head(before, "a"),
        before["checkpointId"]
            .as_str()
            .unwrap_or("current observation"),
        head(after, "b"),
        after["checkpointId"]
            .as_str()
            .unwrap_or("current observation")
    );
    let (mut count, mut old, mut new, mut consumed) = (2, 0, 0, 0);
    let mut append = |s: &str| {
        let n = s.bytes().filter(|b| *b == b'\n').count();
        if out.len() + s.len() > MAX as usize || count + n > 200000 {
            return false;
        }
        out.push_str(s);
        count += n;
        true
    };
    let mut trunc = false;
    'hunks: for (a, b) in hunks {
        for (tag, _) in &lines[consumed..a] {
            old += usize::from(*tag != '+');
            new += usize::from(*tag != '-');
        }
        let sel = &lines[a..b];
        let oc = sel.iter().filter(|l| l.0 != '+').count();
        let nc = sel.iter().filter(|l| l.0 != '-').count();
        if !append(&format!(
            "@@ -{},{} +{},{} @@\n",
            old + usize::from(oc > 0),
            oc,
            new + usize::from(nc > 0),
            nc
        )) {
            trunc = true;
            break;
        }
        for (tag, line) in sel {
            let marker = if line.ends_with('\n') {
                ""
            } else {
                "\n\\ No newline at end of file\n"
            };
            if !append(&format!("{tag}{line}{marker}")) {
                trunc = true;
                break 'hunks;
            }
            old += usize::from(*tag != '+');
            new += usize::from(*tag != '-');
        }
        consumed = b;
    }
    if trunc {
        let mut v = limited("output_limit");
        v["text"] = json!(out);
        v
    } else {
        json!({"status":"available","text":out,"truncated":false})
    }
}
