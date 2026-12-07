use super::*;
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallResult {
    pub query: String,
    pub hits: Vec<RecallHit>,
    pub coverage: Value,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallHit {
    pub source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub duplicates: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    pub excerpt: String,
    pub location: Value,
    pub score: f64,
    pub reasons: Vec<&'static str>,
    pub strength: &'static str,
    pub sha256: String,
    pub fresh: bool,
    pub indexed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cosine: Option<f32>,
}
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}
struct Term {
    word: String,
    stem: String,
    shorter: Option<String>,
    weight: f64,
    rare: bool,
    telling: bool,
}
fn ranking_terms(db: &Connection, query: &str, total: usize) -> io::Result<Vec<Term>> {
    let threshold = (total.div_ceil(2)).max(3);
    let rare_limit = total.div_ceil(50).max(3);
    let mut seen = HashSet::new();
    let mut terms = Vec::new();
    let mut counts = Vec::new();
    for word in words(query)
        .into_iter()
        .filter(|w| seen.insert(w.clone()))
        .take(24)
    {
        let count: usize = db
            .query_row(
                "SELECT count(*) FROM (SELECT 1 FROM chunk_text WHERE chunk_text MATCH ? LIMIT ?)",
                params![format!("\"{word}\""), threshold as i64],
                |r| Ok(r.get::<_,u32>(0)? as usize),
            )
            .map_err(sql)?;
        let n = word.chars().count();
        let telling = n >= 3 || !word.is_ascii();
        let stem = word
            .chars()
            .take(if n <= 4 {
                n
            } else {
                (3 * n).div_ceil(5).max(4)
            })
            .collect();
        let shorter = (n >= 4).then(|| word.chars().take(n - 1).collect());
        terms.push(Term {
            word,
            stem,
            shorter,
            telling,
            weight: ((total as f64 + 1.) / (count as f64 + 0.5)).ln(),
            rare: count <= rare_limit && telling,
        });
        counts.push(count);
    }
    if total >= 8 && terms.len() > 1 && counts.iter().any(|c| *c < threshold) {
        terms = terms
            .into_iter()
            .zip(counts)
            .filter_map(|(t, c)| (c < threshold).then_some(t))
            .collect();
    }
    Ok(terms)
}
fn evidence(terms: &[Term], body: &str, rank: usize) -> (f64, bool) {
    if terms.len() == 1 {
        return (1., terms[0].telling);
    }
    if rank >= 60 {
        return (0.1, false);
    }
    let sequence = words(body);
    let found: Vec<_> = terms
        .iter()
        .filter(|t| {
            sequence
                .iter()
                .any(|w| w.starts_with(&t.stem) || t.shorter.as_ref() == Some(w))
        })
        .collect();
    let sum = terms.iter().map(|t| t.weight).sum::<f64>();
    let share = if sum > 0. {
        found.iter().map(|t| t.weight).sum::<f64>() / sum
    } else {
        0.
    };
    let telling: Vec<_> = terms.iter().filter(|t| t.telling).collect();
    let close = !telling.is_empty()
        && (0..sequence.len()).any(|i| {
            let window = &sequence[i..(i + terms.len() + 3).min(sequence.len())];
            telling.iter().all(|t| {
                window.iter().any(|w| {
                    w == &t.word
                        || t.shorter.as_ref() == Some(w)
                        || (w.chars().count() == t.word.chars().count() + 1
                            && w.starts_with(&t.word))
                })
            })
        });
    (
        0.1 + 0.9 * share.clamp(0., 1.),
        share >= 0.5 && (found.iter().any(|t| t.rare) || close),
    )
}
fn excerpt(body: &str, terms: &[Term]) -> String {
    let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 320 {
        return flat;
    }
    let lower = flat.to_lowercase();
    let start = terms
        .iter()
        .filter_map(|t| lower.find(&t.word))
        .min()
        .map(|i| lower[..i].chars().count().saturating_sub(100))
        .unwrap_or(0);
    let part = flat.chars().skip(start).take(320).collect::<String>();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        part.trim(),
        if start + 320 < flat.chars().count() {
            "…"
        } else {
            ""
        }
    )
}
fn recency(now: f64, at: f64) -> f64 {
    if at.is_finite() && at <= now {
        1. + 0.1 * (-(now - at) / (90. * 86400000.)).exp()
    } else {
        1.
    }
}
fn inflate(bytes: &[u8]) -> io::Result<String> {
    if bytes.len() > 128 * 1024 {
        return Err(invalid("Invalid Smart Search excerpt."));
    }
    let mut body = String::new();
    if DeflateDecoder::new(bytes)
        .take(128 * 1024 + 1)
        .read_to_string(&mut body)?
        > 128 * 1024
    {
        return Err(invalid("Invalid Smart Search excerpt."));
    }
    Ok(body)
}
fn better(a: &RecallHit, b: &RecallHit) -> std::cmp::Ordering {
    (b.strength == "strong")
        .cmp(&(a.strength == "strong"))
        .then_with(|| b.score.total_cmp(&a.score))
}
fn keep(map: &mut BTreeMap<String, RecallHit>, k: String, h: RecallHit) {
    if map.get(&k).is_none_or(|old| better(&h, old).is_lt()) {
        map.insert(k, h);
    }
}
fn chat_fresh(
    scope: &Scope,
    id: &str,
    msg: &str,
    sha: &str,
    version: Option<String>,
) -> io::Result<bool> {
    if !crate::valid_chat_id(id) {
        return Ok(false);
    }
    let logs = child_dir(&child_dir(&scope.root, ".amplefile")?, "conversations")?;
    let file = file_at(&logs, &format!("{id}.jsonl"))?;
    let meta = file.metadata()?;
    let before = identity(&meta);
    if Some(&before) == version.as_ref() {
        return Ok(true);
    }
    if meta.len() > 32 * 1024 * 1024 {
        return Ok(false);
    }
    use std::io::BufRead;
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if let Some(m) = crate::chats::parse_line(&line)
            && m.id == msg
            && m.kind.is_none()
            && matches!(m.role.as_str(), "user" | "assistant")
        {
            let digest = format!(
                "{:x}",
                Sha256::digest(format!("chat\0{}", m.content).as_bytes())
            );
            return Ok(digest == sha && identity(&reader.get_ref().metadata()?) == before);
        }
    }
    Ok(false)
}
pub fn smart_search(
    state: &Path,
    folder: &ConnectedFolder,
    query: &str,
    limit: usize,
) -> io::Result<RecallResult> {
    let query = query.trim();
    if query.is_empty() || query.len() > 16 * 1024 {
        return Err(invalid("Enter a search query of up to 16 KiB."));
    }
    let scope = Scope::new(state, folder, false)?;
    let st = status(&scope, state)?;
    let mut result = RecallResult {
        query: query.into(),
        hits: Vec::new(),
        coverage: json!({"state":"not-indexed","complete":false,"files":null,"chunks":null,"chatMessages":null,"ranking":"lexical","embedder":"none","lexicalOnlyReason":"embedder-unavailable","lastSyncAt":st.last_sync_at,"walk":null,"running":false,"staleHits":0}),
    };
    if !st.enabled {
        result.coverage["disabledReason"] = json!("Smart Search is off in this Connected Folder.");
        return Ok(result);
    }
    let Some(db) = open_db(&scope, state, false)? else {
        return Ok(result);
    };
    let tx = db.unchecked_transaction().map_err(sql)?;
    let files: BTreeMap<String, i64> = tx
        .prepare("SELECT status,count(*) FROM files GROUP BY status")
        .map_err(sql)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(sql)?
        .collect::<Result<_, _>>()
        .map_err(sql)?;
    let meta = |k: &str| {
        tx.query_row("SELECT value FROM meta WHERE key=?", [k], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(sql)
    };
    let walk: Value = meta("walk")?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or(Value::Null);
    let words_complete = walk["complete"] == true
        && meta("chatsComplete")?.as_deref() == Some("true")
        && st.pending == Some(0);
    result.coverage = json!({"state":if words_complete{"words-only"}else{"partial"},"complete":false,"wordsComplete":words_complete,"files":files,"chatMessages":st.chat_messages,"chunks":{"total":st.chunks,"embedded":0},"embedder":"none","ranking":"lexical","lexicalOnlyReason":"embedder-unavailable","lastSyncAt":st.last_sync_at,"running":false,"walk":walk,"staleHits":0});
    let terms = ranking_terms(&tx, query, st.chunks.unwrap_or(0))?;
    let expression = terms
        .iter()
        .map(|t| format!("\"{}\"", t.word))
        .collect::<Vec<_>>()
        .join(" OR ");
    let ids: Vec<i64> = if expression.is_empty() {
        vec![]
    } else {
        tx.prepare("SELECT rowid FROM chunk_text WHERE chunk_text MATCH ? ORDER BY bm25(chunk_text) LIMIT 200").map_err(sql)?.query_map([expression],|r|r.get(0)).map_err(sql)?.collect::<Result<_,_>>().map_err(sql)?
    };
    let policy = Policy::new(&scope)?;
    let mut best = BTreeMap::new();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.;
    let mut chunk = tx
        .prepare("SELECT sha256,location,body FROM chunks WHERE id=? AND length(body)<=131072")
        .map_err(sql)?;
    let mut files=tx.prepare("SELECT path,identity,mtime_ms,indexed_at FROM files WHERE sha256=? AND status='indexed' ORDER BY path LIMIT 8").map_err(sql)?;
    let mut chats=tx.prepare("SELECT m.conversation_id,m.message_id,c.title,m.role,m.created_at,c.identity FROM chat_messages m JOIN conversations c USING(conversation_id) WHERE m.sha256=?").map_err(sql)?;
    for (rank, id) in ids.into_iter().enumerate() {
        let Some((key, location, bytes)) = chunk
            .query_row([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })
            .optional()
            .map_err(sql)?
        else {
            continue;
        };
        let sha = key.split(':').next().unwrap_or("");
        if !valid_hash(sha) {
            continue;
        }
        let body = inflate(&bytes)?;
        let (weight, strong) = evidence(&terms, &body, rank);
        let base = RecallHit {
            source: "file",
            path: None,
            duplicates: Vec::new(),
            conversation_id: None,
            message_id: None,
            title: None,
            role: None,
            created_at: None,
            excerpt: excerpt(&body, &terms),
            location: serde_json::from_str(&location).unwrap_or(json!({})),
            score: weight / (61 + rank) as f64,
            reasons: vec!["lexical"],
            strength: if strong { "strong" } else { "weak" },
            sha256: sha.into(),
            fresh: true,
            indexed_at: None,
            modified_at: None,
            cosine: None,
        };
        let mut matches = Vec::new();
        let mut rows = files.query([&key]).map_err(sql)?;
        while let Some(row) = rows.next().map_err(sql)? {
            let path: String = row.get(0).map_err(sql)?;
            if let Ok(file) = policy.file(Path::new(&path))
                && let Ok(meta) = file.metadata()
            {
                let fresh =
                    Some(identity(&meta)) == row.get::<_, Option<String>>(1).map_err(sql)?;
                matches.push((
                    fresh,
                    path,
                    row.get::<_, f64>(2).map_err(sql)?,
                    row.get::<_, Option<String>>(3).map_err(sql)?,
                ));
            }
        }
        matches.sort_by_key(|m| !m.0);
        if let Some((fresh, path, ms, at)) = matches.first() {
            let mut hit = base.clone();
            hit.fresh = *fresh;
            hit.path = Some(path.clone());
            hit.duplicates = matches
                .iter()
                .skip(1)
                .filter(|m| m.0)
                .map(|m| m.1.clone())
                .collect();
            hit.score *= recency(now, *ms);
            hit.indexed_at = at.clone();
            hit.modified_at = DateTime::from_timestamp_millis(*ms as i64)
                .map(|d| d.to_rfc3339_opts(SecondsFormat::Millis, true));
            keep(&mut best, format!("file:{key}"), hit);
        }
        let mut rows = chats.query([&key]).map_err(sql)?;
        while let Some(row) = rows.next().map_err(sql)? {
            let id: String = row.get(0).map_err(sql)?;
            let m: String = row.get(1).map_err(sql)?;
            if !chat_fresh(&scope, &id, &m, &key, row.get(5).map_err(sql)?).unwrap_or(false) {
                continue;
            }
            let mut hit = base.clone();
            hit.source = "chat";
            hit.conversation_id = Some(id.clone());
            hit.message_id = Some(m.clone());
            hit.title = row.get(2).map_err(sql)?;
            hit.role = row.get(3).map_err(sql)?;
            hit.created_at = row.get(4).map_err(sql)?;
            if let Some(at) = hit
                .created_at
                .as_ref()
                .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
            {
                hit.score *= recency(now, at.timestamp_millis() as f64)
            }
            keep(&mut best, format!("chat:{id}:{m}"), hit);
        }
    }
    scope.verify_root()?;
    if mode(&scope)? == "off" {
        return Err(invalid("Smart Search was turned off during this query."));
    }
    result.hits = best.into_values().collect();
    result.hits.sort_by(better);
    result.hits.truncate(limit.clamp(1, 50));
    result.coverage["staleHits"] = json!(result.hits.iter().filter(|h| !h.fresh).count());
    Ok(result)
}
