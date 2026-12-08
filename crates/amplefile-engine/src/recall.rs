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
fn pointer(h: RecallHit, prefix: &Path) -> Value {
    let excerpt = h.excerpt.chars().take(240).collect::<String>();
    let mut v = json!({
        "excerpt": excerpt,
        "at": h.location,
        "fresh": h.fresh,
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
fn coverage(v: &Value) -> String {
    if let Some(reason) = v["disabledReason"].as_str() {
        return reason.into();
    }
    format!(
        "Index state {}. Ranking {}. {}.",
        v["state"].as_str().unwrap_or("unknown"),
        v["ranking"].as_str().unwrap_or("unknown"),
        if v["complete"] == true {
            "Coverage complete"
        } else {
            "Coverage incomplete"
        }
    )
}
pub(crate) fn run(e: &Engine, r: &TurnRecord, args: &Value) -> io::Result<Value> {
    let mut a: Input = serde_json::from_value(args.clone())?;
    let q = a.query.trim();
    if q.is_empty()
        || q.encode_utf16().count() > 1000
        || a.limit == Some(0)
        || a.kinds.iter().any(|k| k != "files" && k != "chats")
    {
        return Err(invalid(
            "Provide a query up to 1,000 characters and choose files or chats.",
        ));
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
        return Err(invalid(
            "Search a relative path inside this Connected Folder.",
        ));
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
        return Err(invalid(
            "The recall scope or arguments do not match this Chat.",
        ));
    }
    if scope == "my-chats" && !a.kinds.is_empty() {
        return Err(invalid("Choose my-chats without kinds."));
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
        return Ok(json!({
            "query": q,
            "hits": result.hits.into_iter().map(|h|pointer(h,Path::new(""))).collect::<Vec<_>>(),
            "coverage": coverage(&result.coverage)
        }));
    }
    let mut refs = std::collections::BTreeMap::new();
    let mut hits = vec![];
    let mut disabled = vec![];
    let mut not_indexed = vec![];
    let mut failed = 0;
    let mut searched = 0;
    for f in std::iter::once(root)
        .chain(
            reg.folders()
                .iter()
                .filter(|f| scope == "tree" && f.id != root.id && f.root.starts_with(&root.root)),
        )
        .take(200)
    {
        let prefix = f.root.strip_prefix(&root.root).map_err(io::Error::other)?;
        let maybe_path = match &a.path {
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
        let reference = identity(f, (!r.is_agent).then_some(prefix));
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
        if result.coverage["state"] == "not-indexed" {
            not_indexed.push(reference);
            continue;
        }
        refs.insert(f.id.clone(), (reference, prefix));
        for h in result.hits {
            hits.push((f.id.clone(), h))
        }
    }
    amplefile_core::order_across_hits(&mut hits, limit);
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
    Ok(json!({
        "query": q,
        "scope": scope,
        "folders": groups,
        "notIndexed": not_indexed.iter().take(20).collect::<Vec<_>>(),
        "disabledFolders": disabled.iter().take(20).collect::<Vec<_>>(),
        "coverage": format!("Asked {searched} Connected Folders. {} have no index, {} are disabled and {failed} could not be searched.",not_indexed.len(),disabled.len())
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
) -> io::Result<Value> {
    let root = base.join("management");
    let mut hits = vec![];
    let mut count = 0;
    let terms = query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let chats = amplefile_core::list_chats(&root)?;
    for chat in chats
        .into_iter()
        .filter(|c| include || c.id != turn.request.chat_id)
        .take(100)
    {
        let messages = amplefile_core::read_chat(&root, &chat.id)?;
        for m in messages.into_iter().rev().take(1000).filter(|m| {
            m.role != "system"
                && m.details.get("requestId").and_then(Value::as_str) != turn.request_id.as_deref()
                && m.details.get("turnId").and_then(Value::as_str)
                    != Some(turn.request.id.to_string().as_str())
        }) {
            count += 1;
            let text = m.content.to_lowercase();
            let score = terms.iter().filter(|t| text.contains(*t)).count();
            if score > 0 {
                hits.push((
                    score,
                    m.created_at.clone(),
                    json!({
                        "chat": chat.title,
                        "conversationId": chat.id,
                        "messageId": m.id,
                        "role": m.role,
                        "written": m.created_at,
                        "fresh": true,
                        "matched": "words",
                        "excerpt": m.content.chars().take(240).collect::<String>()
                    }),
                ))
            }
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    Ok(json!({
        "query": query,
        "scope": "my-chats",
        "hits": hits.into_iter().take(limit).map(|v|v.2).collect::<Vec<_>>(),
        "coverage": format!("Lexical search of {count} available messages from up to 100 Agent Chats and 1,000 recent messages per Chat. The current request was excluded.")
    }))
}
