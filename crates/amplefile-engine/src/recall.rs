//! Model-facing pointers. A Worker can search descendants' files, while the
//! descendants' own Chat logs are visible only to their respective Workers.
use crate::{Engine, TurnRecord, invalid};
use amplefile_core::{ConnectedFolder, RecallHit, RecallOptions, Registry};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io,
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    query: String,
    scope: Option<String>,
    kinds: Vec<String>,
    exact: bool,
    path: Option<PathBuf>,
    limit: Option<usize>,
    connected_folder: Option<String>,
    include_this_chat: bool,
}
fn count(value: u64, noun: &str) -> String {
    let suffix = if value == 1 { "" } else { "s" };
    format!("{value} {noun}{suffix}")
}

fn age(iso: Option<&str>) -> String {
    let Some(time) = iso.and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok()) else {
        return "unknown".into();
    };
    let time = time.to_utc();
    let minutes = ((chrono::Utc::now() - time).num_seconds().max(0) as u64 + 30) / 60;
    let relative = match minutes {
        0..=1 => "just now".to_owned(),
        2..=59 => format!("{} ago", count(minutes, "minute")),
        60..=2879 => format!("{} ago", count((minutes + 30) / 60, "hour")),
        2880..=86399 => format!("{} ago", count((minutes + 720) / 1440, "day")),
        86400..=1051199 => format!("{} ago", count((minutes + 21600) / 43200, "month")),
        _ => format!("{} ago", count((minutes + 262800) / 525600, "year")),
    };
    format!("{}, {relative}", time.date_naive())
}

fn pointer(h: RecallHit, prefix: &Path) -> Value {
    let excerpt = h.excerpt.chars().take(240).collect::<String>();
    let mut v = json!({
        "excerpt": excerpt,
        "at": h.location,
        "fresh": h.fresh,
        "age": age(h.modified_at.as_deref().or(h.created_at.as_deref())),
        "matched": match (h.reasons.contains(&"semantic"),h.reasons.len(),h.strength) {(true,1,"weak")=>"meaning, possibly related",(true,1,_)=>"meaning",(true,_,_)=>"words and meaning",(_,_, "weak")=>"words, possibly related",_=>"words"}
    });
    if let Some(path) = h.path {
        v["path"] = json!(prefix.join(path));
        if !h.duplicates.is_empty() {
            v["sameBytesAlsoAt"] = json!(
                h.duplicates
                    .iter()
                    .map(|x| prefix.join(x))
                    .collect::<Vec<_>>()
            )
        }
        v["modified"] = json!(h.modified_at);
    } else {
        v["chat"] = json!(h.title);
        v["conversationId"] = json!(h.conversation_id);
        v["messageId"] = json!(h.message_id);
        v["role"] = json!(h.role);
        v["written"] = json!(h.created_at);
    }
    v
}
fn identity(f: &ConnectedFolder, prefix: Option<&Path>) -> Value {
    let mut v = json!({"connectedFolder":f.id,"name":f.name});
    if let Some(path) = prefix {
        v["path"] = json!(if path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            path
        });
    } else {
        v["root"] = json!(f.root);
    }
    if let Ok(Some(role)) = amplefile_core::read_role_purpose(&f.root) {
        v["role"] = json!(role);
    }
    v
}
fn coverage(v: &Value, empty: bool) -> String {
    if let Some(reason) = v["disabledReason"].as_str() {
        return reason.into();
    }
    let mut notes = Vec::new();
    if v["state"] == "not-indexed" {
        notes.push("This Connected Folder has not been indexed yet; nothing here means unknown, not absent. Use grep or search now.".into());
        if v["running"] == true {
            notes.push("The index is catching up now.".into());
        }
    } else {
        let running = v["running"] == true;
        let files = |status: &str| v["files"][status].as_u64().unwrap_or_default();
        let partial = running || v["wordsComplete"] != true || files("pending") != 0;
        let mut index = format!(
            "Index {}: {} indexed",
            if partial { "partial" } else { "up to date" },
            count(files("indexed"), "file"),
        );
        let gaps = [
            (
                files("pending"),
                if running {
                    "still being read"
                } else {
                    "waiting to be indexed"
                },
            ),
            (
                files("not-downloaded"),
                "not downloaded from a sync service (never read)",
            ),
            (
                files("binary") + files("unsupported"),
                "of a kind the index does not read",
            ),
            (files("too-large"), "too large"),
            (files("unreadable"), "unreadable"),
        ]
        .into_iter()
        .filter(|(n, _)| *n != 0)
        .map(|(n, description)| format!("{n} {description}"))
        .collect::<Vec<_>>();
        if !gaps.is_empty() {
            index.push_str(if partial { "; " } else { "; left out: " });
            index.push_str(&gaps.join(", "));
        }
        if running {
            index.push_str("; catching up now");
        }
        index.push('.');
        notes.push(index);
        notes.push(
            match v["ranking"].as_str() {
                Some("hybrid") => "Smart Search matched words and meaning.",
                Some("mixed") => {
                    "Ranked by words and meaning where meaning is ready, by words elsewhere."
                }
                _ => "Smart Search matched words only.",
            }
            .into(),
        );
        let stale = v["staleHits"].as_u64().unwrap_or_default();
        if stale > 0 {
            let pronoun = if stale == 1 { "it" } else { "them" };
            notes.push(format!(
                "{} changed since indexed (fresh:false): read {pronoun} again.",
                count(stale, "hit")
            ));
        }
    }
    if empty {
        notes.push(
            "No hits: that does not prove it is not here. Try other words, a wider path, or grep."
                .into(),
        );
    }
    notes.join(" ")
}
pub(crate) fn run(e: &Engine, r: &TurnRecord, args: &Value) -> crate::EngineResult<Value> {
    let mut a: Input = serde_json::from_value(args.clone())?;
    let q = a.query.trim();
    if q.is_empty()
        || q.encode_utf16().count() > 1000
        || a.limit == Some(0)
        || a.kinds.iter().any(|k| k != "files" && k != "chats")
    {
        return Err(
            invalid("Provide a query up to 1,000 characters and choose files or chats.").into(),
        );
    }
    let limit = a.limit.unwrap_or(8).min(20);
    let base = &e.inner.store.base;
    a.connected_folder = a
        .connected_folder
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    if a.path.as_ref().is_some_and(|p| {
        p.components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    }) {
        return Err(invalid("Search a relative path inside this Connected Folder.").into());
    }
    let opts = RecallOptions {
        limit,
        files: a.kinds.is_empty() || a.kinds.iter().any(|s| s == "files"),
        chats: a.kinds.is_empty() || a.kinds.iter().any(|s| s == "chats"),
        exact: a.exact,
        path: a.path.clone(),
    };
    let default_scope = if !r.is_agent {
        "folder"
    } else if a.connected_folder.is_some() {
        "connected-folder"
    } else {
        "everywhere"
    };
    let scope = a.scope.as_deref().unwrap_or(default_scope);
    if !r.is_agent
        && (a.connected_folder.is_some()
            || a.include_this_chat
            || !matches!(scope, "folder" | "tree"))
        || r.is_agent
            && (a.path.is_some()
                || a.exact
                || a.connected_folder.is_some() != (scope == "connected-folder")
                || a.include_this_chat && scope != "my-chats"
                || !matches!(scope, "my-chats" | "everywhere" | "connected-folder"))
    {
        return Err(invalid("The recall scope or arguments do not match this Chat.").into());
    }
    if scope == "my-chats" && !a.kinds.is_empty() {
        return Err(invalid("Choose my-chats without kinds.").into());
    }
    if !amplefile_core::smart_search_master_enabled(base)? {
        let coverage = "Smart Search is turned off in Settings → Search.";
        return Ok(match scope {
            "folder" => json!({"query":q,"hits":[],"coverage":coverage}),
            "my-chats" => json!({"query":q,"scope":scope,"hits":[],"coverage":coverage}),
            _ => json!({"query":q,"scope":scope,"folders":[],"coverage":coverage}),
        });
    }
    if scope == "my-chats" {
        return agent_chats(base, r, q, a.include_this_chat, limit);
    }
    if scope == "everywhere" {
        let res = amplefile_core::smart_search_everywhere(base, q, &opts)?;
        let groups = res
            .groups
            .into_iter()
            .map(|g| {
                let f = g.connected_folder;
                json!({
                    "connectedFolder": f["id"],
                    "name": f["name"],
                    "root": f["connectedFolderRoot"],
                    "role": f["rolePurpose"],
                    "hits": g.hits.into_iter().map(|h|pointer(h,Path::new(""))).collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        return Ok(json!({
            "query": q,
            "scope": scope,
            "folders": groups,
            "notIndexed": res.not_indexed.iter().take(20).collect::<Vec<_>>(),
            "disabledFolders": res.disabled_folders.iter().take(20).collect::<Vec<_>>(),
            "coverage": format!("Asked {} Connected Folders. {} have no index, {} are disabled and {} could not be searched.",res.searched,res.not_indexed.len(),res.disabled_folders.len(),res.failed.len()),
            "leftOut": res.left_out
        }));
    }
    let reg = Registry::load(base)?;
    let root = reg.select(
        a.connected_folder
            .as_deref()
            .or(r.connected_folder_id.as_deref())
            .ok_or_else(|| invalid("Choose a Connected Folder."))?,
    )?;
    if r.is_agent && is_copy(base, &root.root) {
        return Ok(
            json!({"query":q,"scope":scope,"folders":[],"coverage":"Managed working copies are omitted."}),
        );
    }
    if scope == "folder" {
        let result = amplefile_core::smart_search_scoped(base, root, q, &opts)?;
        let coverage = coverage(&result.coverage, result.hits.is_empty());
        return Ok(json!({
            "query": q,
            "hits": result.hits.into_iter().map(|h|pointer(h,Path::new(""))).collect::<Vec<_>>(),
            "coverage": coverage
        }));
    }
    recall_folders(base, &reg, root, &opts, q, scope)
}

#[derive(Default)]
struct AcrossCoverage {
    files: std::collections::BTreeMap<String, u64>,
    indexed: usize,
    partial: bool,
    running: bool,
    hybrid: usize,
    stale: usize,
}

impl AcrossCoverage {
    fn observe(&mut self, coverage: &Value) {
        self.running |= coverage["running"] == true;
        if coverage["state"] == "not-indexed" {
            return;
        }
        self.indexed += 1;
        self.partial |= coverage["wordsComplete"] != true;
        self.hybrid += usize::from(coverage["ranking"] == "hybrid");
        for (reason, count) in coverage["files"].as_object().into_iter().flatten() {
            *self.files.entry(reason.clone()).or_default() += count.as_u64().unwrap_or_default();
        }
    }

    fn details(&self) -> Value {
        let ranking = if self.hybrid == 0 {
            "lexical"
        } else if self.hybrid == self.indexed {
            "hybrid"
        } else {
            "mixed"
        };
        json!({"files":self.files, "wordsComplete":!self.partial, "running":self.running, "ranking":ranking, "staleHits":self.stale})
    }
}

fn folder_names(folders: &[Value]) -> String {
    let mut names = folders
        .iter()
        .take(5)
        .filter_map(|folder| folder["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if folders.len() > 5 {
        names.push_str(", …");
    }
    names
}

fn recall_folders(
    base: &Path,
    registry: &Registry,
    root: &ConnectedFolder,
    opts: &RecallOptions,
    q: &str,
    scope: &str,
) -> crate::EngineResult<Value> {
    let mut refs = std::collections::BTreeMap::new();
    let mut hits = vec![];
    let mut disabled = vec![];
    let mut not_indexed = vec![];
    let mut failed = 0;
    let mut searched: usize = 0;
    let mut index = AcrossCoverage::default();
    for f in std::iter::once(root)
        .chain(
            registry
                .folders()
                .iter()
                .filter(|f| scope == "tree" && f.id != root.id && f.root.starts_with(&root.root)),
        )
        .take(200)
    {
        let prefix = f.root.strip_prefix(&root.root).map_err(io::Error::other)?;
        let maybe_path = match &opts.path {
            Some(path) if prefix.starts_with(path) => None,
            Some(path) => match path.strip_prefix(prefix) {
                Ok(p) => Some(p.to_owned()),
                Err(_) => continue,
            },
            None => None,
        };
        let options = RecallOptions {
            path: maybe_path,
            chats: opts.chats && f.id == root.id,
            ..opts.clone()
        };
        if !options.chats && !options.files {
            continue;
        }
        let reference = identity(f, (scope == "tree").then_some(prefix));
        searched += 1;
        let result = match amplefile_core::smart_search_scoped(base, f, q, &options) {
            Ok(v) => v,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        if result.coverage.get("disabledReason").is_some() {
            disabled.push(reference);
            continue;
        }
        index.observe(&result.coverage);
        if result.coverage["state"] == "not-indexed" {
            not_indexed.push(reference);
            continue;
        }
        refs.insert(f.id.clone(), (reference, prefix));
        for h in result.hits {
            hits.push((f.id.clone(), h))
        }
    }
    amplefile_core::order_across_hits(&mut hits, opts.limit);
    index.stale = hits.iter().filter(|(_, hit)| !hit.fresh).count();
    let mut grouped: Vec<(Value, Vec<Value>)> = Vec::new();
    for (id, hit) in hits {
        let Some((reference, prefix)) = refs.get(&id) else {
            continue;
        };
        let hit = pointer(hit, prefix);
        if let Some((_, hits)) = grouped
            .iter_mut()
            .find(|(folder, _)| folder["connectedFolder"] == id)
        {
            hits.push(hit);
        } else {
            grouped.push((reference.clone(), vec![hit]));
        }
    }
    let groups = grouped
        .into_iter()
        .map(|(mut f, hits)| {
            f["hits"] = json!(hits);
            f
        })
        .collect::<Vec<_>>();
    let summary = if scope == "tree" {
        let nested = searched.saturating_sub(1) as u64;
        let action = if disabled.is_empty() {
            "Searched"
        } else {
            "Checked Smart Search for"
        };
        let mut notes = vec![format!(
            "{action} this Connected Folder and {}; nested Workers' Chats are not searched.",
            count(nested, "nested Connected Folder")
        )];
        if !not_indexed.is_empty() {
            notes.push(format!("{} not indexed yet ({}): this is not the same as empty, so search again shortly or grep there.",
                count(not_indexed.len() as u64, "folder"), folder_names(&not_indexed)));
        }
        if !disabled.is_empty() {
            notes.push(format!(
                "Smart Search is off for {}.",
                folder_names(&disabled)
            ));
        }
        if failed > 0 {
            notes.push(format!(
                "{} could not be read this time.",
                count(failed, "index")
            ));
        }
        if index.indexed > 0 {
            notes.push(coverage(&index.details(), groups.is_empty()));
        } else if disabled.len() != searched {
            if index.running {
                notes.push("The index is catching up now.".into());
            }
            notes.push("No hits: that does not prove it is not here. Try other words, a wider path, or grep.".into());
        }
        notes.join(" ")
    } else {
        format!(
            "Asked {searched} Connected Folders. {} have no index, {} are disabled and {failed} could not be searched.",
            not_indexed.len(),
            disabled.len()
        )
    };
    Ok(json!({
        "query": q,
        "scope": scope,
        "folders": groups,
        "notIndexed": not_indexed.iter().take(20).collect::<Vec<_>>(),
        "disabledFolders": disabled.iter().take(20).collect::<Vec<_>>(),
        "coverage": summary
    }))
}
fn is_copy(base: &Path, folder: &Path) -> bool {
    let mut path = base.as_os_str().to_owned();
    path.push("-working-copies");
    folder.starts_with(Path::new(&path))
}
fn agent_chats(
    base: &Path,
    turn: &TurnRecord,
    query: &str,
    include: bool,
    limit: usize,
) -> crate::EngineResult<Value> {
    let from = (include && turn.user_message_persisted).then(|| crate::stamp(turn.started_at_ms));
    let result = amplefile_core::smart_search_agent_chats(
        base,
        query,
        limit,
        Some(amplefile_core::ChatExclusion {
            conversation_id: &turn.request.chat_id,
            from: from.as_deref(),
        }),
    )?;
    let coverage = &result.coverage;
    if let Some(reason) = coverage["disabledReason"].as_str() {
        return Ok(json!({"query": query, "scope": "my-chats", "hits": [], "coverage": reason}));
    }
    let mut notes = Vec::new();
    if coverage["state"] == "not-indexed" {
        notes.push("Your own earlier Chats have not been indexed yet; nothing here means unknown, not absent. Search again shortly.".to_owned());
    } else {
        let count = coverage["chatMessages"].as_u64().unwrap_or_default();
        let messages = if count == 1 { "message" } else { "messages" };
        let status = match (
            coverage["wordsComplete"] == true,
            coverage["running"] == true,
        ) {
            (true, false) => "indexed, up to date.",
            (true, true) => {
                "indexed; the index is catching up now, so a very recent change may be missing."
            }
            (false, false) => "indexed so far; the index is partial.",
            (false, true) => "indexed so far; the index is partial and catching up now.",
        };
        notes.push(format!(
            "Searched your own earlier Chats on this computer: {count} {messages} {status}"
        ));
        notes.push(if from.is_some() {
            "This Chat is searched, except the request you are answering now."
        } else if include {
            "The Chat you are in is left out because the start of the current request is unknown."
        } else {
            "The Chat you are in is left out (includeThisChat true searches it)."
        }.to_owned());
        notes.push(
            if coverage["ranking"] == "hybrid" {
                "Smart Search matched words and meaning."
            } else {
                "Smart Search matched words only."
            }
            .to_owned(),
        );
        notes.push("Deleted Chats are not searched.".to_owned());
    }
    if result.hits.is_empty() {
        notes.push("No hits: that does not prove it was never said. Try other words.".to_owned());
    }
    let hits = result
        .hits
        .into_iter()
        .map(|hit| pointer(hit, Path::new("")))
        .collect::<Vec<_>>();
    Ok(json!({"query": query, "scope": "my-chats", "hits": hits, "coverage": notes.join(" ")}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn tree_recall_combines_nested_coverage_and_reports_empty_results() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("profile");
        let root_path = fixture.path().join("Project");
        let nested_path = root_path.join("Nested");
        fs::create_dir_all(&nested_path)?;
        let root = Registry::connect(&state, &root_path)?;
        let nested = Registry::connect(&state, &nested_path)?;
        fs::write(root_path.join("recording.mp3"), [0, 1, 2])?;
        fs::write(nested_path.join("memo.txt"), "Cobalt archive")?;
        fs::File::create(nested_path.join("large.txt"))?.set_len(8 * 1024 * 1024)?;
        for folder in [&root, &nested] {
            amplefile_core::set_smart_search_enabled(&state, folder, true)?;
            amplefile_core::refresh_smart_search(&state, folder)?;
        }
        fs::write(nested_path.join("memo.txt"), "Changed since it was indexed")?;
        let registry = Registry::load(&state)?;
        let options = RecallOptions {
            files: true,
            chats: false,
            ..Default::default()
        };
        let hit = recall_folders(&state, &registry, &root, &options, "cobalt", "tree")?;
        let text = hit["coverage"].as_str().unwrap();
        for expected in [
            "1 nested Connected Folder",
            "1 file indexed",
            "1 of a kind the index does not read",
            "1 too large",
            "1 hit changed since indexed",
        ] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
        assert_eq!(hit["folders"][0]["hits"][0]["path"], "Nested/memo.txt");
        let empty = recall_folders(&state, &registry, &root, &options, "gannet", "tree")?;
        assert!(
            empty["coverage"]
                .as_str()
                .unwrap()
                .contains("that does not prove it is not here")
        );
        Ok(())
    }

    #[test]
    fn worker_coverage_explains_omitted_files_stale_hits_and_empty_results() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("profile");
        let root = fixture.path().join("work");
        fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        fs::write(root.join("memo.txt"), "Cobalt archive")?;
        fs::write(root.join("recording.mp3"), [0, 1, 2])?;
        fs::File::create(root.join("large.txt"))?.set_len(8 * 1024 * 1024)?;
        amplefile_core::set_smart_search_enabled(&state, &folder, true)?;
        amplefile_core::refresh_smart_search(&state, &folder)?;
        fs::write(root.join("memo.txt"), "Material edited after indexing")?;
        let stale = amplefile_core::smart_search(&state, &folder, "cobalt", 8)?;
        let text = coverage(&stale.coverage, stale.hits.is_empty());
        assert!(text.contains("1 file indexed"), "{text}");
        assert!(
            text.contains("1 of a kind the index does not read"),
            "{text}"
        );
        assert!(text.contains("1 too large"), "{text}");
        assert!(text.contains("1 hit changed since indexed"), "{text}");
        let missing = amplefile_core::smart_search(&state, &folder, "gannet", 8)?;
        assert!(
            coverage(&missing.coverage, missing.hits.is_empty())
                .contains("that does not prove it is not here")
        );
        Ok(())
    }
}
