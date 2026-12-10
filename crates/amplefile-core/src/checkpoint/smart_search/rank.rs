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
impl Term {
    fn new(word: String, weight: f64, rare: bool) -> Self {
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
        Self {
            word,
            stem,
            shorter,
            telling,
            weight,
            rare: rare && telling,
        }
    }
}
fn ranking_terms(db: &Connection, query: &str, total: usize) -> crate::CoreResult<Vec<Term>> {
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
                |r| Ok(r.get::<_, u32>(0)? as usize),
            )
            .map_err(sql)?;
        terms.push(Term::new(
            word,
            ((total as f64 + 1.) / (count as f64 + 0.5)).ln(),
            count <= rare_limit,
        ));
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
pub(super) fn inflate(bytes: &[u8]) -> crate::CoreResult<String> {
    if bytes.len() > 128 * 1024 {
        return Err(invalid("Invalid Smart Search excerpt.").into());
    }
    let mut body = String::new();
    if DeflateDecoder::new(bytes)
        .take(128 * 1024 + 1)
        .read_to_string(&mut body)?
        > 128 * 1024
    {
        return Err(invalid("Invalid Smart Search excerpt.").into());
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
) -> crate::CoreResult<bool> {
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
) -> crate::CoreResult<RecallResult> {
    smart_search_scoped(
        state,
        folder,
        query,
        &RecallOptions {
            limit,
            ..Default::default()
        },
    )
}
#[derive(Clone, Debug)]
pub struct RecallOptions {
    pub limit: usize,
    pub path: Option<PathBuf>,
    pub files: bool,
    pub chats: bool,
    pub exact: bool,
}
impl Default for RecallOptions {
    fn default() -> Self {
        Self {
            limit: 10,
            path: None,
            files: true,
            chats: true,
            exact: false,
        }
    }
}
pub fn smart_search_scoped(
    state: &Path,
    folder: &ConnectedFolder,
    query: &str,
    options: &RecallOptions,
) -> crate::CoreResult<RecallResult> {
    let scope = Scope::new(state, folder, false)?;
    rank(state, &scope, query, options, None, None)
}

/// Return other live files in this Connected Folder that read like the selected file.
pub fn related_files(
    state: &Path,
    folder: &ConnectedFolder,
    source: &Path,
    limit: usize,
) -> crate::CoreResult<Vec<RecallHit>> {
    let options = RecallOptions {
        files: true,
        chats: false,
        limit,
        ..RecallOptions::default()
    };
    let scope = Scope::new(state, folder, false)?;
    Ok(rank(state, &scope, "", &options, Some(source), None)?.hits)
}

struct RelatedSource {
    key: String,
    path: PathBuf,
    identity: String,
    terms: String,
}

fn read_source(
    tx: &Connection,
    policy: &Policy<'_>,
    path: &Path,
) -> crate::CoreResult<Option<RelatedSource>> {
    let rel = relative(path)?;
    let row:Option<(String,String)>=tx.query_row(
        "SELECT sha256,identity FROM files WHERE path=? AND status='indexed' AND sha256 IS NOT NULL AND identity IS NOT NULL",
        [rel],|row|Ok((row.get(0)?,row.get(1)?))).optional().map_err(sql)?;
    let Some((key, id)) = row else {
        return Ok(None);
    };
    if !policy
        .file(path)
        .and_then(|file| file.metadata().map_err(Into::into))
        .is_ok_and(|md| identity(&md) == id)
    {
        return Ok(None);
    }
    let mut chunks=tx.prepare("SELECT body FROM chunks WHERE sha256=? AND length(body)<=131072 ORDER BY ordinal LIMIT 3").map_err(sql)?;
    let mut rows = chunks.query([&key]).map_err(sql)?;
    let mut counts = std::collections::HashMap::<String, (usize, usize)>::new();
    const STOP: &str = "about after also been before being between both could does each from have here into just like more most much must only other over same should some such than that their them then there these they this those through very what when where which while will with would your";
    while let Some(row) = rows.next().map_err(sql)? {
        let text = inflate(
            row.get_ref(0)
                .map_err(sql)?
                .as_blob()
                .map_err(io::Error::other)?,
        )?;
        for word in words(&text) {
            if word.chars().count() < 4
                || !word.starts_with(char::is_alphabetic)
                || STOP.split_whitespace().any(|w| w == word)
            {
                continue;
            }
            let position = counts.len();
            counts.entry(word).or_insert((0, position)).0 += 1;
        }
    }
    let mut terms: Vec<_> = counts.into_iter().collect();
    terms.sort_by_key(|(word, (n, i))| {
        (
            std::cmp::Reverse(*n),
            std::cmp::Reverse(word.chars().count()),
            *i,
        )
    });
    let terms = terms
        .into_iter()
        .take(12)
        .map(|(word, _)| word)
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Some(RelatedSource {
        key,
        path: path.into(),
        identity: id,
        terms,
    }))
}

/// Exclude the current Agent Chat, or only its current request when a cutoff
/// was recorded. Apply the exclusion before ranking and before returning hits.
pub struct ChatExclusion<'a> {
    pub conversation_id: &'a str,
    pub from: Option<&'a str>,
}

pub fn smart_search_agent_chats(
    state: &Path,
    query: &str,
    limit: usize,
    exclude: Option<ChatExclusion<'_>>,
) -> crate::CoreResult<RecallResult> {
    let Some(scope) = agent_index_scope(state, false)? else {
        return Ok(RecallResult {
            query: query.into(),
            hits: Vec::new(),
            coverage: json!({"state": "not-indexed", "complete": false, "running": false}),
        });
    };
    let options = RecallOptions {
        limit,
        files: false,
        ..Default::default()
    };
    rank(state, &scope, query, &options, None, exclude)
}

fn rank(
    state: &Path,
    scope: &Scope,
    query: &str,
    options: &RecallOptions,
    similar_to: Option<&Path>,
    exclude_chat: Option<ChatExclusion<'_>>,
) -> crate::CoreResult<RecallResult> {
    let path = options
        .path
        .as_deref()
        .filter(|path| !path.as_os_str().is_empty())
        .map(relative)
        .transpose()?
        .unwrap_or("");
    if !options.files && (!options.chats || !path.is_empty()) {
        return Err(invalid("Choose files or Chats to search.").into());
    }
    let query = query.trim();
    if (query.is_empty() && similar_to.is_none()) || query.len() > 16 * 1024 {
        return Err(invalid("Enter a search query of up to 16 KiB.").into());
    }
    let refreshed = if scope.agent_chats && mode(scope)? == "on" {
        sync::refresh_agent_for_recall(state)?
    } else {
        None
    };
    let scope = refreshed.as_ref().unwrap_or(scope);
    let index_mode = mode(scope)?;
    let running = index_mode == "on"
        && (refresh_in_progress(scope)? || super::service::catching_up(state, &scope.id));
    let mut result = RecallResult {
        query: query.into(),
        hits: Vec::new(),
        coverage: json!({
            "state": "not-indexed",
            "complete": false,
            "files": null,
            "chunks": null,
            "chatMessages": null,
            "ranking": "lexical",
            "embedder": "none",
            "lexicalOnlyReason": "embedder-unavailable",
            "lastSyncAt": null,
            "walk": null,
            "running": running,
            "staleHits": 0
        }),
    };
    if index_mode == "off" {
        result.coverage["disabledReason"] = json!(if settings::enabled_at(scope.state_lease()?)? {
            "Smart Search is off for this Connected Folder."
        } else {
            "Smart Search is turned off in Settings → Search."
        });
        return Ok(result);
    }
    let Some(db) = open_db(scope, state, false)? else {
        return Ok(result);
    };
    let tx = db.unchecked_transaction().map_err(sql)?;
    let (coverage, index) = rank_coverage(&tx, running)?;
    result.coverage = coverage;
    let policy = Policy::new(scope)?;
    let source = if let Some(path) = similar_to {
        let Some(indexed) = read_source(&tx, &policy, path)? else {
            return Ok(result);
        };
        Some(indexed)
    } else {
        None
    };
    let terms = if let Some(source) = &source {
        words(&source.terms)
            .into_iter()
            .map(|word| Term::new(word, 1., true))
            .collect()
    } else {
        ranking_terms(&tx, query, index.chunks)?
    };
    let literal = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let expression = if options.exact {
        format!("\"{}\"", literal.replace('"', "\"\""))
    } else {
        terms
            .iter()
            .map(|t| format!("\"{}\"", t.word))
            .collect::<Vec<_>>()
            .join(" OR ")
    };
    let filter = RankScope {
        options,
        path,
        exclude_chat: exclude_chat.as_ref(),
    };
    let ids = rank_candidates(
        &tx,
        &filter,
        query,
        source.as_ref(),
        expression,
        &index,
        &mut result.coverage,
    )?;
    let best = collect_hits(
        &tx,
        scope,
        &filter,
        ids,
        MatchEvidence {
            terms: &terms,
            literal: &literal,
            source: source.as_ref(),
        },
        &policy,
    )?;
    if let Some(source) = &source
        && !Policy::new(scope)?
            .file(&source.path)
            .and_then(|file| file.metadata().map_err(Into::into))
            .is_ok_and(|md| identity(&md) == source.identity)
    {
        return Ok(result);
    }
    scope.verify_root()?;
    if mode(scope)? == "off" {
        return Err(invalid("Smart Search was turned off during this query.").into());
    }
    result.hits = best.into_values().collect();
    result.hits.sort_by(better);
    if source.is_some() {
        let mut seen = HashSet::new();
        result.hits.retain(|h| seen.insert(h.sha256.clone()));
    }
    trim_hits(&mut result.hits, options.limit);
    result.coverage["staleHits"] = json!(result.hits.iter().filter(|h| !h.fresh).count());
    Ok(result)
}

struct IndexCoverage {
    chunks: usize,
    embeddable: usize,
    words_complete: bool,
    running: bool,
}

fn rank_coverage(tx: &Connection, running: bool) -> crate::CoreResult<(Value, IndexCoverage)> {
    let mut files: BTreeMap<String, i64> = tx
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
    for status in [
        "indexed",
        "pending",
        "not-downloaded",
        "binary",
        "too-large",
        "unsupported",
        "unreadable",
    ] {
        files.entry(status.into()).or_insert(0);
    }
    let chats_complete = meta("chatsComplete")?.as_deref() == Some("true");
    let words_complete = walk["complete"] == true && chats_complete && files["pending"] == 0;
    let embeddable=count(tx,"SELECT count(*) FROM chunks c JOIN contents s ON s.sha256=c.sha256 WHERE s.kind IN ('text','markdown','docx','pptx','pdf','document','picture','chat') AND c.ordinal<400").map_err(sql)?;
    let partial=count(tx,"SELECT count(*) FROM files f JOIN contents c ON c.sha256=f.sha256 WHERE f.status='indexed' AND c.truncated=1").map_err(sql)?;
    let partly_embedded=count(tx,"SELECT count(*) FROM files f JOIN contents c ON c.sha256=f.sha256 WHERE f.status='indexed' AND c.kind IN ('text','markdown','docx','pptx','pdf','document','picture','chat') AND c.chunk_count>400").map_err(sql)?;
    let interrupted = count(
        tx,
        "SELECT count(*) FROM files WHERE status='unreadable' AND reason='interrupted'",
    )
    .map_err(sql)?;
    let chunks = count(tx, "SELECT count(*) FROM chunks").map_err(sql)?;
    let chat_messages = count(tx, "SELECT count(*) FROM chat_messages").map_err(sql)?;
    let mut coverage = json!({
        "state": if words_complete{"words-only"}else{"partial"},
        "complete": false,
        "wordsComplete": words_complete,
        "chatsComplete": chats_complete,
        "vectors": "none",
        "files": files,
        "chatMessages": chat_messages,
        "chunks": {
            "total": chunks,
            "embedded": 0,
            "embeddable": embeddable
        },
        "partlyIndexed": partial,
        "partlyEmbedded": partly_embedded,
        "stoppedTheApp": interrupted,
        "embedder": "none",
        "ranking": "lexical",
        "lexicalOnlyReason": "embedder-unavailable",
        "lastSyncAt": meta("lastSyncAt")?,
        "running": running,
        "walk": walk,
        "staleHits": 0
    });
    let reasons:BTreeMap<String,u32>=tx.prepare("SELECT reason,count(*) FROM files WHERE status='unreadable' AND lower(path) LIKE '%.pdf' AND reason IN ('locked','damaged','timed-out','reader-ended') GROUP BY reason").map_err(sql)?.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).map_err(sql)?.collect::<Result<_,_>>().map_err(sql)?;
    if !reasons.is_empty() {
        coverage["pdfsNotRead"] = json!(reasons)
    }
    Ok((
        coverage,
        IndexCoverage {
            chunks,
            embeddable,
            words_complete,
            running,
        },
    ))
}

type Ranks = (Option<usize>, Option<(usize, semantic::Candidate)>);

struct RankScope<'a> {
    options: &'a RecallOptions,
    path: &'a str,
    exclude_chat: Option<&'a ChatExclusion<'a>>,
}

fn rank_candidates(
    tx: &Connection,
    filter: &RankScope<'_>,
    query: &str,
    source: Option<&RelatedSource>,
    expression: String,
    index: &IndexCoverage,
    coverage: &mut Value,
) -> crate::CoreResult<BTreeMap<i64, Ranks>> {
    let RankScope {
        options,
        path,
        exclude_chat,
    } = *filter;
    let mut sources = Vec::new();
    let mut arguments = Vec::new();
    if options.files {
        let mut f = "SELECT sha256 FROM files WHERE status='indexed'".to_owned();
        if !path.is_empty() {
            f.push_str(" AND (path=? OR instr(path,?)=1)");
            arguments.push(rusqlite::types::Value::Text(path.into()));
            arguments.push(format!("{path}/").into());
        }
        sources.push(f);
    }
    if options.chats && path.is_empty() {
        let mut chats = "SELECT sha256 FROM chat_messages".to_owned();
        if let Some(exclude) = &exclude_chat {
            chats.push_str(" WHERE conversation_id<>? OR created_at<?");
            arguments.push(exclude.conversation_id.to_owned().into());
            arguments.push(exclude.from.map(str::to_owned).into());
        }
        sources.push(chats);
    }
    let scope_clause = |column: &str| {
        if options.files && options.chats && path.is_empty() && exclude_chat.is_none() {
            String::new()
        } else {
            format!(
                " AND {column} IN (SELECT id FROM chunks WHERE sha256 IN ({}))",
                sources.join(" UNION ALL ")
            )
        }
    };
    let mut ids: BTreeMap<i64, Ranks> = BTreeMap::new();
    if !expression.is_empty() {
        let mut params = vec![rusqlite::types::Value::Text(expression)];
        params.extend_from_slice(&arguments);
        let mut stmt=tx.prepare(&format!("SELECT rowid FROM chunk_text WHERE chunk_text MATCH ? {} ORDER BY bm25(chunk_text) LIMIT 200",scope_clause("rowid"))).map_err(sql)?;
        for (rank, id) in stmt
            .query_map(rusqlite::params_from_iter(params), |r| r.get(0))
            .map_err(sql)?
            .enumerate()
        {
            ids.insert(id.map_err(sql)?, (Some(rank), None));
        }
    }
    if !options.exact
        && let Some(candidates) = semantic::candidates(
            tx,
            query,
            source.map(|s| s.key.as_str()),
            &scope_clause("chunk_id"),
            &arguments,
        )?
    {
        for (rank, c) in candidates.into_iter().enumerate() {
            let id = c.id;
            ids.entry(id).or_default().1 = Some((rank, c));
        }
        let embedded=count(tx,"SELECT count(*) FROM vectors WHERE embedder='llama-granite-embedding-107m-multilingual-q8_0' AND length(encoded)=390").map_err(sql)?;
        let total = index.embeddable;
        let attempted=count(tx,"SELECT count(*) FROM vectors WHERE embedder='llama-granite-embedding-107m-multilingual-q8_0'").map_err(sql)?;
        coverage["chunks"]["withVector"] = json!(embedded);
        coverage["chunks"]["withoutVector"] = json!(attempted.saturating_sub(embedded));
        coverage["vectors"] = json!(if total == embedded {
            "complete"
        } else {
            "partial"
        });
        coverage["ranking"] = json!("hybrid");
        coverage["embedder"] = json!(semantic::ID);
        coverage["chunks"]["embedded"] = json!(attempted);
        coverage["chunks"]["embeddable"] = json!(total);
        if index.words_complete && total == embedded && !index.running {
            coverage["state"] = json!("complete");
            coverage["complete"] = json!(true)
        } else {
            coverage["state"] = json!("partial")
        }
        coverage
            .as_object_mut()
            .ok_or_else(|| invalid("Invalid Smart Search coverage."))?
            .remove("lexicalOnlyReason");
    }
    Ok(ids)
}

struct MatchEvidence<'a> {
    terms: &'a [Term],
    literal: &'a str,
    source: Option<&'a RelatedSource>,
}

fn collect_hits(
    tx: &Connection,
    scope: &Scope,
    filter: &RankScope<'_>,
    ids: BTreeMap<i64, Ranks>,
    evidence_input: MatchEvidence<'_>,
    policy: &Policy<'_>,
) -> crate::CoreResult<BTreeMap<String, RecallHit>> {
    let RankScope {
        options,
        path,
        exclude_chat,
    } = *filter;
    let MatchEvidence {
        terms,
        literal,
        source,
    } = evidence_input;
    let mut best = BTreeMap::new();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.;
    let mut chunk = tx
        .prepare("SELECT sha256,location,body FROM chunks WHERE id=? AND length(body)<=131072")
        .map_err(sql)?;
    let mut files=tx.prepare("SELECT path,identity,mtime_ms,indexed_at FROM files WHERE sha256=? AND status='indexed' AND (?='' OR path=? OR instr(path,?)=1) ORDER BY path LIMIT 8").map_err(sql)?;
    let mut chats=tx.prepare("SELECT m.conversation_id,m.message_id,c.title,m.role,m.created_at,c.identity FROM chat_messages m JOIN conversations c USING(conversation_id) WHERE m.sha256=?").map_err(sql)?;
    for (id, (lexical, semantic)) in ids {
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
        if !valid_hash(sha) || source.is_some_and(|s| s.key.split(':').next() == Some(sha)) {
            continue;
        }
        let body = inflate(&bytes)?;
        if options.exact
            && !body
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
                .contains(literal)
        {
            continue;
        }
        let mut score = 0.;
        let mut strong = options.exact;
        let mut reasons = Vec::new();
        let mut cosine = None;
        if let Some(rank) = lexical {
            let (weight, s) = evidence(terms, &body, rank);
            score += weight / (61 + rank) as f64;
            strong |= s;
            reasons.push("lexical")
        }
        if let Some((rank, c)) = semantic {
            score += c.weight / (61 + rank) as f64;
            strong |= c.strength;
            reasons.push("semantic");
            cosine = Some(c.score)
        }
        let base = RecallHit {
            source: "file",
            path: None,
            duplicates: Vec::new(),
            conversation_id: None,
            message_id: None,
            title: None,
            role: None,
            created_at: None,
            excerpt: excerpt(&body, terms),
            location: serde_json::from_str(&location).unwrap_or(json!({})),
            score,
            reasons,
            strength: if strong { "strong" } else { "weak" },
            sha256: sha.into(),
            fresh: true,
            indexed_at: None,
            modified_at: None,
            cosine,
        };
        let mut matches = Vec::new();
        let mut rows = files
            .query(params![key, path, path, format!("{path}/")])
            .map_err(sql)?;
        while options.files
            && let Some(row) = rows.next().map_err(sql)?
        {
            let path: String = row.get(0).map_err(sql)?;
            if let Ok(file) = policy.file(Path::new(&path))
                && let Ok(meta) = file.metadata()
            {
                let fresh =
                    Some(identity(&meta)) == row.get::<_, Option<String>>(1).map_err(sql)?;
                if source.is_some() && !fresh {
                    continue;
                }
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
        while options.chats
            && path.is_empty()
            && let Some(row) = rows.next().map_err(sql)?
        {
            let id: String = row.get(0).map_err(sql)?;
            let m: String = row.get(1).map_err(sql)?;
            let created_at: Option<String> = row.get(4).map_err(sql)?;
            if exclude_chat.is_some_and(|exclude| {
                id == exclude.conversation_id
                    && exclude
                        .from
                        .is_none_or(|from| created_at.as_deref().is_none_or(|at| at >= from))
            }) {
                continue;
            }
            if !chat_fresh(scope, &id, &m, &key, row.get(5).map_err(sql)?).unwrap_or(false) {
                continue;
            }
            let mut hit = base.clone();
            hit.source = "chat";
            hit.conversation_id = Some(id.clone());
            hit.message_id = Some(m.clone());
            hit.title = row.get(2).map_err(sql)?;
            hit.role = row.get(3).map_err(sql)?;
            hit.created_at = created_at;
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
    Ok(best)
}

fn trim_hits(hits: &mut Vec<RecallHit>, limit: usize) {
    let mut weak = 0;
    hits.retain(|h| {
        if h.strength == "weak" && h.reasons == ["semantic"] {
            weak += 1;
            weak <= 4
        } else {
            true
        }
    });
    hits.truncate(limit.clamp(1, 50));
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcrossRecallResult {
    pub query: String,
    pub groups: Vec<RecallGroup>,
    pub not_indexed: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disabled_folders: Vec<Value>,
    pub failed: Vec<Value>,
    pub searched: usize,
    pub without_hits: usize,
    pub left_out: Value,
    pub coverage: Value,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallGroup {
    pub connected_folder: Value,
    pub hits: Vec<RecallHit>,
    pub coverage: Value,
}

/// Merge ranked results before grouping them by the folder that owns each hit.
pub fn order_across_hits(hits: &mut Vec<(String, RecallHit)>, limit: usize) {
    hits.sort_by(|a, b| better(&a.1, &b.1));
    let mut weak = 0;
    hits.retain(|(_, hit)| {
        if hit.strength == "weak" && hit.reasons == ["semantic"] {
            weak += 1;
            weak <= 4
        } else {
            true
        }
    });
    hits.truncate(limit.clamp(1, 50));
}

pub fn smart_search_everywhere(
    state: &Path,
    query: &str,
    options: &RecallOptions,
) -> crate::CoreResult<AcrossRecallResult> {
    if query.trim().is_empty() || query.len() > 16384 {
        return Err(invalid("Enter a search query of up to 16 KiB.").into());
    }
    if options.path.is_some() || (!options.files && !options.chats) {
        return Err(
            invalid("Everywhere searches all enabled folders. Choose files or Chats.").into(),
        );
    }
    let registry = Registry::load(state)?;
    let mut working_copies = state.canonicalize()?.into_os_string();
    working_copies.push("-working-copies");
    let working_copies = PathBuf::from(working_copies);
    let (copies, folders): (Vec<_>, Vec<_>) = registry
        .folders()
        .iter()
        .partition(|f| f.root.starts_with(&working_copies));
    let beyond = folders.len().saturating_sub(200);
    let mut result = AcrossRecallResult {
        query: query.trim().into(),
        groups: vec![],
        not_indexed: vec![],
        disabled_folders: vec![],
        failed: vec![],
        searched: 0,
        without_hits: 0,
        left_out: json!({"workingCopies":copies.len(),"beyondLimit":beyond}),
        coverage: Value::Null,
    };
    let mut references = BTreeMap::new();
    let mut merged = Vec::new();
    let (mut answered, mut complete, mut lexical, mut hybrid, mut stale) = (0, 0, 0, 0, 0);
    let mut running = false;
    let mut files: BTreeMap<String, u64> = BTreeMap::new();
    for folder in folders.into_iter().take(200) {
        result.searched += 1;
        let mut reference =
            json!({"id":folder.id,"name":folder.name,"connectedFolderRoot":folder.root});
        if let Ok(Some(role)) = crate::read_role_purpose(&folder.root) {
            reference["rolePurpose"] = json!(role)
        }
        let Ok(r) = smart_search_scoped(state, folder, query, options) else {
            result.failed.push(reference);
            continue;
        };
        running |= r.coverage["running"] == true;
        if r.coverage.get("disabledReason").is_some() {
            result.disabled_folders.push(reference);
            continue;
        }
        if r.coverage["state"] == "not-indexed" {
            result.not_indexed.push(reference);
            continue;
        }
        answered += 1;
        complete += usize::from(r.coverage["complete"] == true);
        lexical += usize::from(r.coverage["state"] == "words-only");
        hybrid += usize::from(r.coverage["ranking"] == "hybrid");
        stale += r.coverage["staleHits"].as_u64().unwrap_or(0);
        for (k, n) in r.coverage["files"].as_object().into_iter().flatten() {
            *files.entry(k.clone()).or_default() += n.as_u64().unwrap_or(0)
        }
        result.without_hits += usize::from(r.hits.is_empty());
        references.insert(folder.id.clone(), (reference, r.coverage));
        for h in r.hits {
            merged.push((folder.id.clone(), h))
        }
    }
    order_across_hits(&mut merged, options.limit);
    let mut by_id: BTreeMap<String, usize> = BTreeMap::new();
    for (id, h) in merged {
        let i = *by_id.entry(id.clone()).or_insert_with(|| {
            let i = result.groups.len();
            let (r, c) = references
                .remove(&id)
                .expect("Every merged hit is added with its folder reference");
            result.groups.push(RecallGroup {
                connected_folder: r,
                hits: vec![],
                coverage: c,
            });
            i
        });
        result.groups[i].hits.push(h);
    }
    result.coverage = json!({
        "complete": !running&&complete==result.searched&&beyond==0,
        "folders": {
            "complete": complete,
            "wordsOnly": lexical,
            "partial": answered-complete-lexical,
            "notIndexed": result.not_indexed.len(),
            "disabled": result.disabled_folders.len(),
            "failed": result.failed.len()
        },
        "files": files,
        "ranking": if hybrid==0{"lexical"}else if hybrid==answered{"hybrid"}else{"mixed"},
        "staleHits": stale,
        "running": running
    });
    Ok(result)
}
