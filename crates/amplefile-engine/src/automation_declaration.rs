use crate::{Harness, invalid};
use chrono::SecondsFormat;
use serde_json::{Value, json};
#[path = "automation_digest.rs"]
mod canonical;
pub(crate) use canonical::digest;
use std::{borrow::Cow, collections::HashSet};

pub(crate) fn field<'a>(v: &'a Value, k: &str) -> crate::EngineResult<&'a str> {
    v[k].as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid(format!("Missing Automation field {k}.")))
        .map_err(Into::into)
}
fn keys(v: &Value, allowed: &[&str]) -> crate::EngineResult<()> {
    if v.as_object()
        .is_none_or(|o| o.keys().any(|k| !allowed.contains(&k.as_str())))
    {
        return Err(invalid("Unknown Automation declaration field.").into());
    }
    Ok(())
}
pub(crate) fn valid_id(id: &str) -> bool {
    id.strip_prefix("automation-").is_some_and(|v| {
        (8..=155).contains(&v.len())
            && v.as_bytes()[0].is_ascii_alphanumeric()
            && v.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}
pub(crate) fn folder_id(s: &str) -> bool {
    s.strip_prefix("space-").is_some_and(|s| {
        s.len() == 16
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
fn validate_folder(v: &Value, key: &str) -> crate::EngineResult<()> {
    if !folder_id(field(v, key)?) {
        return Err(invalid("A step must name a portable Connected Folder id.").into());
    }
    Ok(())
}
pub(crate) fn relative(s: &str, root: bool) -> crate::EngineResult<()> {
    DeclarationPolicy::Stored.normalize_path(s, root).map(drop)
}

#[derive(Clone, Copy)]
enum DeclarationPolicy {
    New,
    Stored,
    Execution,
}

impl DeclarationPolicy {
    fn normalize_path(self, path: &str, root: bool) -> crate::EngineResult<Cow<'_, str>> {
        if matches!(self, Self::New) {
            return normalize_target_path(path, root);
        }
        // A stored grant pins its original declaration. Older native builds
        // accepted these relative paths before enforcing the released rule.
        if normalize_target_path(path, root).is_ok_and(|normalized| normalized == path)
            || (!path.is_empty()
                && path.len() <= 4096
                && path.split('/').all(|part| {
                    !part.is_empty()
                        && !matches!(part, "." | ".." | ".amplefile" | ".pi" | ".work-fold")
                        && !part.contains('\\')
                        && !part.chars().any(char::is_control)
                }))
        {
            return Ok(Cow::Borrowed(path));
        }
        Err(invalid("Choose an ordinary relative path in a Connected Folder.").into())
    }
}

fn normalize_target_path(s: &str, root: bool) -> crate::EngineResult<Cow<'_, str>> {
    if root && s.is_empty() {
        return Ok(Cow::Borrowed(s));
    }
    let trim = |c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}';
    let path = if s.contains('\\') {
        Cow::Owned(s.replace('\\', "/"))
    } else {
        Cow::Borrowed(s)
    };
    if s.is_empty()
        || s != s.trim_matches(trim)
        || s.encode_utf16().count() > 512
        || s.bytes().any(|b| b < b' ' || b == 127)
        || path.split('/').any(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            part.is_empty()
                || matches!(part, "." | "..")
                || [".amplefile", ".pi"]
                    .iter()
                    .any(|name| part.eq_ignore_ascii_case(name))
                || part.contains(':')
                || part.ends_with(['.', ' '])
                || matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
                || matches!(
                    stem.as_bytes(),
                    [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
                )
        })
    {
        return Err(invalid("Choose an ordinary relative path in a Connected Folder.").into());
    }
    Ok(path)
}
fn number(v: &Value, k: &str, min: u64, max: u64) -> crate::EngineResult<u64> {
    v[k].as_u64()
        .filter(|v| *v >= min && *v <= max)
        .ok_or_else(|| invalid(format!("Automation {k} must be between {min} and {max}.")))
        .map_err(Into::into)
}
fn extensions(v: &Value) -> crate::EngineResult<()> {
    if v.as_array().is_none_or(|l| {
        l.is_empty()
            || l.len() > 256
            || l.iter().any(|s| {
                s.as_str().is_none_or(|s| {
                    s.len() < 2
                        || s.len() > 25
                        || !s.starts_with('.')
                        || !s.as_bytes()[1].is_ascii_alphanumeric()
                        || !s[1..].bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b"._+-".contains(&b)
                        })
                })
            })
    }) {
        return Err(invalid("Invalid file extension filter.").into());
    }
    Ok(())
}
fn tree(v: &Value, root: bool, policy: DeclarationPolicy) -> crate::EngineResult<()> {
    keys(v, &["kind", "path", "extensions", "recursive"])?;
    if v["kind"] != "tree" || !v["recursive"].is_boolean() {
        return Err(invalid("Invalid tree selector.").into());
    }
    let path = v["path"]
        .as_str()
        .ok_or_else(|| invalid("Invalid folder selector."))?;
    policy.normalize_path(path, root)?;
    if (path.is_empty() || path == ".") && v["recursive"] != false {
        return Err(invalid("A top-level watch cannot be recursive.").into());
    }
    extensions(&v["extensions"])
}
pub(crate) fn placeholders(text: &str) -> crate::EngineResult<Vec<(&str, &str)>> {
    let mut scan = text;
    let mut refs = vec![];
    while let Some(i) = scan.find("{{") {
        scan = &scan[i..];
        let j = scan
            .find("}}")
            .ok_or_else(|| invalid("Unclosed Automation placeholder."))?;
        let word = scan[2..j].trim();
        if !matches!(word, "trigger.summary" | "trigger.changedFiles")
            && !(word.starts_with("steps.") && word.ends_with(".createdFiles"))
        {
            return Err(invalid("Unknown Automation message placeholder.").into());
        }
        refs.push((&scan[..j + 2], word));
        scan = &scan[j + 2..];
    }
    Ok(refs)
}
pub(crate) fn normalize(v: Value) -> crate::EngineResult<Value> {
    normalize_declaration(v, DeclarationPolicy::New)
}

pub(crate) fn normalize_stored(v: Value) -> crate::EngineResult<Value> {
    normalize_declaration(v, DeclarationPolicy::Stored)
}

pub(crate) fn normalize_for_run(v: Value) -> crate::EngineResult<Value> {
    normalize_declaration(v, DeclarationPolicy::Execution)
}

fn valid_step_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

pub(crate) fn created_files_step(name: &str) -> Option<&str> {
    name.strip_prefix("steps.")?
        .strip_suffix(".createdFiles")
        .filter(|id| valid_step_id(id))
}

fn normalize_declaration(mut v: Value, policy: DeclarationPolicy) -> crate::EngineResult<Value> {
    fn clean_definition(def: &mut Value, policy: DeclarationPolicy) -> crate::EngineResult<()> {
        fn clean_path(
            value: &mut Value,
            root: bool,
            policy: DeclarationPolicy,
        ) -> crate::EngineResult<()> {
            if let Some(path) = value.as_str() {
                let path = policy.normalize_path(path, root)?;
                if let Cow::Owned(path) = path {
                    *value = json!(path);
                }
            }
            Ok(())
        }
        fn clean_extensions(selector: &mut Value) -> crate::EngineResult<()> {
            if let Some(ext) = selector.get_mut("extensions") {
                let list = ext
                    .as_array()
                    .filter(|l| !l.is_empty() && l.len() <= 256)
                    .ok_or_else(|| invalid("Choose between 1 and 256 extension filters."))?;
                let mut names = std::collections::BTreeSet::new();
                for s in list {
                    let ext = s
                        .as_str()
                        .ok_or_else(|| invalid("Invalid extension."))?
                        .trim()
                        .to_ascii_lowercase();
                    names.insert(if ext.starts_with('.') {
                        ext
                    } else {
                        format!(".{ext}")
                    });
                }
                *ext = json!(names);
            }
            Ok(())
        }
        if let Some(title) = def["title"].as_str() {
            def["title"] = title.trim().into();
        }
        if let Some(w) = def["trigger"].get_mut("watch") {
            clean_extensions(w)?;
            if let Some(path) = w.get_mut("path") {
                clean_path(path, true, policy)?;
            }
        }
        if let Some(steps) = def["steps"].as_array_mut() {
            for s in steps {
                if let Some(id) = s["id"].as_str() {
                    s["id"] = id.trim().to_ascii_lowercase().into();
                }
                if let Some(from) = s.get_mut("from") {
                    clean_extensions(from)?;
                    if let Some(path) = from.get_mut("path") {
                        clean_path(path, false, policy)?;
                    }
                    if let Some(paths) = from.get_mut("paths").and_then(Value::as_array_mut) {
                        for path in paths {
                            clean_path(path, false, policy)?;
                        }
                    }
                }
                if let Some(to) = s.get_mut("to") {
                    clean_path(to, false, policy)?;
                }
            }
        }
        Ok(())
    }
    if v["kind"] == "amplefile.automation-proposal" {
        keys(
            &v,
            &[
                "kind",
                "name",
                "version",
                "automation",
                "createdBy",
                "createdAt",
            ],
        )?;
        keys(&v["automation"], &["title", "trigger", "steps"])?;
        v["createdAt"] = iso(field(&v, "createdAt")?)?.into();
        let name = field(&v, "name")?.trim().to_owned();
        if name.chars().count() > 120 {
            return Err(invalid("Automation name exceeds 120 characters.").into());
        }
        v["name"] = name.into();
        clean_definition(&mut v["automation"], policy)?;
        let id = format!("automation-{}", &digest(&v)?[..16]);
        v = json!({
            "kind": "amplefile.automation",
            "version": v["version"],
            "id": id,
            "createdAt": v["createdAt"],
            "createdBy": v["createdBy"],
            "title": v["automation"]["title"],
            "trigger": v["automation"]["trigger"],
            "steps": v["automation"]["steps"]
        });
    }
    keys(
        &v,
        &[
            "kind",
            "version",
            "id",
            "createdAt",
            "createdBy",
            "title",
            "trigger",
            "steps",
        ],
    )?;
    if v["kind"] != "amplefile.automation"
        || !matches!(
            v["createdBy"].as_str(),
            Some("human" | "assistant" | "codex" | "claude-code" | "other")
        )
    {
        return Err(invalid("Invalid Automation declaration.").into());
    }
    let version = number(&v, "version", 1, 6)?;
    clean_definition(&mut v, policy)?;
    if let Some(id) = v["id"].as_str() {
        v["id"] = id.trim().to_ascii_lowercase().into();
    }
    if !valid_id(field(&v, "id")?) {
        return Err(invalid("Invalid Automation id.").into());
    }
    if field(&v, "title")?.chars().count() > 160 {
        return Err(invalid("Automation title is too long.").into());
    }
    v["createdAt"] = iso(field(&v, "createdAt")?)?.into();
    let tr = &mut v["trigger"];
    match field(tr, "kind")? {
        "manual" => keys(tr, &["kind"])?,
        "interval" => {
            keys(tr, &["kind", "intervalMinutes"])?;
            number(tr, "intervalMinutes", 1, 527040)?;
        }
        "at" if version >= 2 => {
            keys(tr, &["kind", "at", "ifMissed"])?;
            tr["at"] = iso(field(tr, "at")?)?.into();
            if !matches!(tr["ifMissed"].as_str(), Some("skip" | "run")) {
                return Err(invalid("Invalid missed occurrence policy.").into());
            }
        }
        "files-changed" if version >= 3 => {
            keys(
                tr,
                &[
                    "kind",
                    "connectedFolder",
                    "watch",
                    "debounceSeconds",
                    "cooldownMinutes",
                    "ifMissed",
                ],
            )?;
            validate_folder(tr, "connectedFolder")?;
            tree(&tr["watch"], version >= 6, policy)?;
            number(tr, "debounceSeconds", 1, 3600)?;
            number(tr, "cooldownMinutes", 0, 10080)?;
            if tr.get("ifMissed").is_some()
                && (version < 5 || !matches!(tr["ifMissed"].as_str(), Some("skip" | "run")))
            {
                return Err(invalid("Invalid missed folder changes policy.").into());
            }
        }
        _ => return Err(invalid("Unsupported Automation trigger.").into()),
    }
    let folder_trigger = tr["kind"] == "files-changed";
    let mut seen = HashSet::new();
    let mut prior_chat = HashSet::new();
    let steps = v["steps"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("An Automation needs at least one step."))?;
    for step in steps {
        let id = field(step, "id")?;
        if !valid_step_id(id) || !seen.insert(id) {
            return Err(invalid("Invalid or duplicate Automation step id.").into());
        }
        match field(step, "kind")? {
            k @ ("chat" | "agent") => {
                if k == "agent" && version < 4 {
                    return Err(invalid("Agent steps need version 4.").into());
                }
                if k == "chat" {
                    keys(step, &["id", "kind", "connectedFolder", "message", "model"])?;
                    validate_folder(step, "connectedFolder")?;
                } else {
                    keys(step, &["id", "kind", "message", "model"])?;
                }
                let message = field(step, "message")?;
                if message.len() > crate::limits::DECLARED_MESSAGE_BYTES {
                    return Err(invalid("Automation message exceeds 4 MiB.").into());
                }
                if version >= 4 {
                    for (_, name) in placeholders(message)? {
                        if name == "trigger.changedFiles" && !folder_trigger {
                            return Err(invalid(format!(
                                "Automation step \"{id}\" uses {{{{trigger.changedFiles}}}}, but the trigger is not a folder-change trigger."
                            )).into());
                        }
                        if name.starts_with("steps.") {
                            // Older previews accepted this missing id. Keep the
                            // saved grant readable, but reject it before hop one.
                            if matches!(policy, DeclarationPolicy::Stored)
                                && name == "steps.createdFiles"
                            {
                                continue;
                            }
                            let previous = created_files_step(name).ok_or_else(|| invalid(format!(
                                "Automation step \"{id}\" needs a valid step id in {{{{steps.<id>.createdFiles}}}}."
                            )))?;
                            if !prior_chat.contains(previous) {
                                return Err(invalid(format!(
                                    "Automation step \"{id}\" uses {{{{{name}}}}}, but \"{previous}\" is not an earlier chat step in this automation."
                                )).into());
                            }
                        }
                    }
                }
                if let Some(m) = step.get("model") {
                    keys(m, &["provider", "id"])?;
                    field(m, "provider")?.parse::<Harness>()?;
                    field(m, "id")?;
                }
                if k == "chat" {
                    prior_chat.insert(id);
                }
            }
            "files" => {
                keys(
                    step,
                    &[
                        "id",
                        "kind",
                        "fromConnectedFolder",
                        "from",
                        "toConnectedFolder",
                        "to",
                    ],
                )?;
                validate_folder(step, "fromConnectedFolder")?;
                validate_folder(step, "toConnectedFolder")?;
                if step["fromConnectedFolder"] == step["toConnectedFolder"] {
                    return Err(
                        invalid("A files handoff needs two distinct Connected Folders.").into(),
                    );
                }
                policy.normalize_path(
                    step["to"]
                        .as_str()
                        .ok_or_else(|| invalid("Missing destination."))?,
                    false,
                )?;
                let source = &step["from"];
                match field(source, "kind")? {
                    "paths" => {
                        keys(source, &["kind", "paths"])?;
                        let from_paths = source["paths"]
                            .as_array()
                            .filter(|p| !p.is_empty())
                            .ok_or_else(|| invalid("Select paths to hand off."))?;
                        for p in from_paths {
                            policy.normalize_path(
                                p.as_str().ok_or_else(|| invalid("Invalid source path."))?,
                                false,
                            )?;
                        }
                    }
                    "tree" => tree(source, false, policy)?,
                    "step-created-files" => {
                        keys(
                            source,
                            &["kind", "step", "extensions", "maxFiles", "maxTotalBytes"],
                        )?;
                        let prev = field(source, "step")?;
                        if !prior_chat.contains(prev)
                            || !steps.iter().any(|s| {
                                s["id"] == prev
                                    && s["connectedFolder"] == step["fromConnectedFolder"]
                            })
                        {
                            return Err(invalid(
                                "Created files must come from an earlier Chat in the source Connected Folder.",
                            ).into());
                        }
                        number(source, "maxFiles", 1, 100000)?;
                        number(source, "maxTotalBytes", 1, 64 * 1024 * 1024 * 1024)?;
                        if let Some(ext) = source.get("extensions") {
                            extensions(ext)?;
                        }
                    }
                    _ => return Err(invalid("Unknown Automation file source.").into()),
                }
            }
            _ => return Err(invalid("Unsupported Automation step.").into()),
        }
    }
    Ok(v)
}
pub(crate) fn iso(s: &str) -> crate::EngineResult<String> {
    Ok(chrono::DateTime::parse_from_rfc3339(s)
        .map_err(|_| invalid("Expected an ISO timestamp with a UTC offset."))?
        .to_utc()
        .to_rfc3339_opts(SecondsFormat::Millis, true))
}
pub(crate) fn check_at_horizon(trigger: &Value, now: u64) -> crate::EngineResult<()> {
    if trigger["kind"] != "at" {
        return Ok(());
    }
    const MAX_ADVANCE: u64 = 10 * 366 * 24 * 60 * 60 * 1000;
    let advance =
        super::automations::millis(&trigger["at"]).and_then(|instant| instant.checked_sub(now));
    if advance.is_none_or(|ms| !(1_000..=MAX_ADVANCE).contains(&ms)) {
        return Err(invalid(
            "Automation one-time trigger must be in the future, and at most ten years ahead, when it is enabled.",
        ).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn created_files_must_name_an_earlier_chat_before_any_step_runs() {
        let mut declaration = json!({
            "kind":"amplefile.automation","version":6,"id":"automation-delivery",
            "createdAt":"2026-01-01T00:00:00.000Z","createdBy":"human","title":"Delivery",
            "trigger":{"kind":"manual"},
            "steps":[
                {"kind":"chat","id":"prepare","connectedFolder":"space-0000000000000001","message":"Write the invoice."},
                {"kind":"agent","id":"review","message":"Review {{steps.createdFiles}}"}
            ]
        });
        let saved = normalize_stored(declaration.clone()).unwrap();
        assert_eq!(saved, declaration);
        assert!(normalize_for_run(saved).is_err());
        for bad in [
            "steps.createdFiles",
            "steps..createdFiles",
            "steps.a.b.createdFiles",
            "steps.review.createdFiles",
            "steps.missing.createdFiles",
        ] {
            declaration["steps"][1]["message"] = format!("Review {{{{{bad}}}}}").into();
            let error = normalize(declaration.clone()).unwrap_err().to_string();
            assert!(error.contains("review"), "{error}");
            if bad == "steps.missing.createdFiles" {
                assert!(error.contains("{{steps.missing.createdFiles}}"), "{error}");
            }
        }
        declaration["steps"][1]["message"] = "Review {{ steps.prepare.createdFiles }}".into();
        let valid = normalize(declaration).unwrap();
        assert_eq!(normalize_for_run(valid.clone()).unwrap(), valid);
    }

    #[test]
    fn declaration_paths_match_the_released_target_normalizer() {
        let declaration = |from: &str| {
            serde_json::json!({
                "kind": "amplefile.automation",
                "version": 1,
                "id": "automation-copy-notes",
                "createdAt": "2026-01-01T00:00:00.000Z",
                "createdBy": "human",
                "title": "Copy Notes",
                "trigger": {"kind": "manual"},
                "steps": [{
                    "id": "copy",
                    "kind": "files",
                    "fromConnectedFolder": "space-0000000000000001",
                    "from": {"kind": "paths", "paths": [from]},
                    "toConnectedFolder": "space-0000000000000002",
                    "to": "notes",
                }],
            })
        };
        // Generated by applying the tagged release's normalizeFolderTargetPath
        // to each input in this table. A null result records a release refusal.
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../tests/fixtures/linux-0.4.1-folder-target-paths.json"
        ))
        .unwrap();
        for case in cases {
            let path = case["input"].as_str().unwrap();
            let expected = case["normalized"].as_str();
            let draft = declaration(path);
            let mut destination = declaration("ordinary.md");
            destination["steps"][0]["to"] = json!(path);
            let mut tree = declaration("ordinary.md");
            tree["steps"][0]["from"] = json!({
                "kind":"tree", "path":path, "extensions":[".md"], "recursive":false
            });
            let mut watch = declaration("ordinary.md");
            watch["version"] = json!(6);
            watch["trigger"] = json!({
                "kind":"files-changed", "connectedFolder":"space-0000000000000001",
                "debounceSeconds":1, "cooldownMinutes":0,
                "watch":{"kind":"tree", "path":path, "extensions":[".md"], "recursive":false}
            });
            let loaded_watch = normalize(watch);
            assert_eq!(
                loaded_watch
                    .as_ref()
                    .ok()
                    .and_then(|v| v["trigger"]["watch"]["path"].as_str()),
                if path.is_empty() { Some("") } else { expected },
                "watch: {path:?}"
            );
            for (draft, field) in [
                (draft, "/steps/0/from/paths/0"),
                (destination, "/steps/0/to"),
                (tree, "/steps/0/from/path"),
            ] {
                let loaded = normalize(draft);
                let actual = loaded
                    .as_ref()
                    .ok()
                    .and_then(|v| v.pointer(field))
                    .and_then(Value::as_str);
                assert_eq!(actual, expected, "{field}: {path:?}");
            }
        }
    }

    #[test]
    fn a_saved_automation_keeps_its_grant_and_reports_filename_errors_at_the_file_hop() {
        use crate::{Automations, Engine};
        use serde_json::json;
        use std::{
            collections::HashMap,
            fs, thread,
            time::{Duration, Instant},
        };

        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let source = temp.path().join("source");
        let destination = temp.path().join("destination");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&destination).unwrap();
        fs::create_dir(destination.join("incoming")).unwrap();
        let from = amplefile_core::Registry::connect(&state, &source).unwrap();
        let to = amplefile_core::Registry::connect(&state, &destination).unwrap();
        let declaration = |id: &str, path: &str| {
            json!({
                "kind":"amplefile.automation", "version":1, "id":id, "createdBy":"human",
                "createdAt":"2026-01-01T00:00:00.000Z", "title":"Copy Notes", "trigger":{"kind":"manual"},
                "steps":[{
                    "kind":"files", "id":"copy", "fromConnectedFolder":from.id,
                    "from":{"kind":"paths", "paths":[path]}, "toConnectedFolder":to.id, "to":"incoming"
                }]
            })
        };
        // A declaration accepted by the older preview keeps its pinned digest.
        let legacy_id = "automation-legacy-notes";
        let legacy = declaration(legacy_id, "notes:old.md");
        let legacy_digest = digest(&legacy).unwrap();
        let authority = state.join("automations/automations.json");
        fs::create_dir_all(authority.parent().unwrap()).unwrap();
        fs::write(
            authority,
            json!({
                "schemaVersion":3,
                "automations":[{
                    "declaration":legacy, "digest":legacy_digest, "health":"enabled",
                    "grants":[{
                        "digest":legacy_digest, "requestId":uuid::Uuid::new_v4(),
                        "enabledAt":"2026-01-01T00:00:00.000Z", "surface":"cli"
                    }]
                }]
            })
            .to_string(),
        )
        .unwrap();
        let engine = Engine::open_with_programs(&state, HashMap::new()).unwrap();
        let automations = Automations::open(&state, engine.clone()).unwrap();
        assert_eq!(
            automations.show(legacy_id).unwrap()["digest"],
            legacy_digest
        );

        let new_id = "automation-new-notes";
        let fresh = declaration(new_id, "Notes?.md");
        let normalized = Automations::declaration(fresh.clone()).unwrap();
        automations
            .enable(
                uuid::Uuid::new_v4(),
                "cli",
                fresh,
                normalized["digest"].as_str().unwrap(),
            )
            .unwrap();
        for (id, name) in [(legacy_id, "notes:old.md"), (new_id, "Notes?.md")] {
            let original = source.join(name);
            fs::write(&original, b"keep my notes").unwrap();
            let accepted = automations.run(uuid::Uuid::new_v4(), "cli", id).unwrap();
            assert_eq!(accepted["outcome"], "accepted");
            let id = accepted["runId"].as_str().unwrap();
            let until = Instant::now() + Duration::from_secs(3);
            let outcome = loop {
                let status = automations.run_status(id).unwrap();
                if status["outcome"] != "accepted" {
                    break status;
                }
                assert!(
                    Instant::now() < until,
                    "the file hop did not finish: {status}"
                );
                thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(outcome["outcome"], "failed", "{outcome}");
            assert!(
                outcome["detail"]
                    .as_str()
                    .unwrap()
                    .contains("File name is not allowed.")
            );
            assert_eq!(fs::read(&original).unwrap(), b"keep my notes");
            assert!(!destination.join("incoming").join(name).exists());
        }
        automations.shutdown();
        engine.shutdown();
    }
}
