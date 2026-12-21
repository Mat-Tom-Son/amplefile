use super::*;
use crate::RecoverPoison;
use std::{
    io::{BufRead, BufWriter},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Condvar, Mutex, OnceLock, mpsc},
    time::Instant,
};
pub(super) const ID: &str = "llama-granite-embedding-107m-multilingual-q8_0";
#[derive(Clone, Deserialize)]
pub(super) struct Embedding {
    pub vector: Vec<f32>,
    pub baseline: Option<[(f32, f32); 2]>,
}
struct Worker {
    child: Child,
    input: BufWriter<ChildStdin>,
    output: mpsc::Receiver<io::Result<Embedding>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    fn start() -> crate::CoreResult<Self> {
        let parent = std::env::current_exe()?
            .parent()
            .ok_or_else(|| invalid("Missing Smart Search helper directory."))?
            .to_owned();
        let executable = std::env::var_os("AMPLEFILE_INDEX_WORKER")
            .map(PathBuf::from)
            .unwrap_or_else(|| parent.join("amplefile-index-worker"));
        let name = "granite-embedding-107m-multilingual-Q8_0.gguf";
        let model = std::env::var_os("AMPLEFILE_INDEX_MODEL")
            .map(PathBuf::from)
            .or_else(|| {
                [
                    parent.join("index-model").join(name),
                    parent.join("../Resources/index-model").join(name),
                    parent.join("../share/amplefile/index-model").join(name),
                ]
                .into_iter()
                .find(|p| p.is_file())
            })
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        if !executable.is_absolute() || !model.is_absolute() {
            return Err(invalid("The index worker and model require absolute paths.").into());
        }
        let mut command = Command::new(executable);
        command.arg(model).env_clear();
        // The helper embeds on two CPU threads. The pinned ggml backend
        // otherwise probes Metal and compiles shaders even with zero GPU
        // layers, competing with the first query's response deadline.
        #[cfg(target_os = "macos")]
        command.env("GGML_METAL_DEVICES", "0");
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = BufWriter::new(
            child
                .stdin
                .take()
                .expect("The embedding worker is spawned with piped stdin"),
        );
        let mut pipe = BufReader::new(
            child
                .stdout
                .take()
                .expect("The embedding worker is spawned with piped stdout"),
        );
        let (tx, output) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            loop {
                let mut line = String::new();
                let read = (&mut pipe).take(64 * 1024 + 1).read_line(&mut line);
                if !matches!(read,Ok(n) if n>0 && n<=64*1024) {
                    break;
                }
                let value = serde_json::from_str(&line).map_err(io::Error::other);
                if tx.send(value).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            output,
        })
    }
    fn get(
        &mut self,
        text: &str,
        query: bool,
        source: Option<&[f32]>,
    ) -> crate::CoreResult<Embedding> {
        let mut request = json!({"text":text.chars().take(8000).collect::<String>(),"query":query});
        if let Some(vector) = source {
            request["vector"] = json!(vector);
        }
        serde_json::to_writer(&mut self.input, &request)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        let value = self
            .output
            .recv_timeout(Duration::from_secs(if query { 8 } else { 30 }))
            .map_err(io::Error::other)??;
        if value.vector.len() != 384
            || !value.vector.iter().all(|v| v.is_finite())
            || (query && value.baseline.is_none())
        {
            return Err(invalid("Invalid embedding worker response.").into());
        }
        Ok(value)
    }
}
#[derive(Default)]
struct Service {
    worker: Option<Worker>,
    retry_after: Option<Instant>,
    release_at: Option<Instant>,
}
static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_QUERY: OnceLock<Mutex<Option<(String, Embedding)>>> = OnceLock::new();
#[derive(Default)]
struct WorkerPool {
    // A query can fall back immediately when another real request is in
    // progress. The idle timer briefly inspecting the clock is not work.
    requests: Mutex<()>,
    service: Mutex<Service>,
    changed: Condvar,
}
impl WorkerPool {
    fn admit(&self, query: bool) -> Option<std::sync::MutexGuard<'_, ()>> {
        if query {
            self.requests.try_lock().ok()
        } else {
            self.requests.lock().ok()
        }
    }
}
static SERVICE: OnceLock<WorkerPool> = OnceLock::new();
static IDLE_REAPER: OnceLock<io::Result<()>> = OnceLock::new();
const IDLE_PERIOD: Duration = Duration::from_secs(60);

fn reap_idle(pool: &'static WorkerPool) {
    let mut state = pool.service.lock().recover_poison();
    loop {
        if let Some(deadline) = state.release_at {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                // A warm model stays available for sixty seconds after its
                // last completed use. Indexed vectors and query results persist.
                state.release_at = None;
                let idle = state.worker.take();
                drop(state);
                drop(idle);
                state = pool.service.lock().recover_poison();
            } else {
                state = pool
                    .changed
                    .wait_timeout(state, remaining)
                    .recover_poison()
                    .0;
            }
        } else {
            state = pool.changed.wait(state).recover_poison();
        }
    }
}
pub(super) fn stop() {
    if let Some(pool) = SERVICE.get()
        && let Ok(mut service) = pool.service.lock()
    {
        *service = Service::default();
        pool.changed.notify_one();
    }
    if let Some(cache) = LAST_QUERY.get()
        && let Ok(mut cache) = cache.lock()
    {
        *cache = None;
    }
    READY.store(false, std::sync::atomic::Ordering::Relaxed);
}
pub(super) fn ready() -> bool {
    READY.load(std::sync::atomic::Ordering::Relaxed)
}
pub(super) fn embed(text: &str, query: bool) -> Option<Embedding> {
    request_embedding(text, query, None)
}
fn request_embedding(text: &str, query: bool, source: Option<&[f32]>) -> Option<Embedding> {
    try_embedding(text, query, source).ok()
}

enum EmbeddingMiss {
    Unavailable,
    WorkerEnded,
}

fn try_embedding(
    text: &str,
    query: bool,
    source: Option<&[f32]>,
) -> Result<Embedding, EmbeddingMiss> {
    use EmbeddingMiss::{Unavailable, WorkerEnded};
    let cache = LAST_QUERY.get_or_init(Default::default);
    if query
        && source.is_none()
        && let Some((key, v)) = &*cache.lock().map_err(|_| Unavailable)?
        && key == text
    {
        return Ok(v.clone());
    }
    let pool = SERVICE.get_or_init(Default::default);
    IDLE_REAPER
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("amplefile-embedding-idle".into())
                .spawn(|| reap_idle(pool))
                .map(|_| ())
        })
        .as_ref()
        .map_err(|_| Unavailable)?;
    let _request = pool.admit(query).ok_or(Unavailable)?;
    let mut service = pool.service.lock().map_err(|_| Unavailable)?;
    if service.retry_after.is_some_and(|t| Instant::now() < t) {
        return Err(Unavailable);
    }
    if service
        .worker
        .as_mut()
        .is_some_and(|w| matches!(w.child.try_wait(), Ok(Some(_))))
    {
        service.worker = None
    }
    if service.worker.is_none() {
        match Worker::start() {
            Ok(worker) => service.worker = Some(worker),
            Err(_) => {
                READY.store(false, std::sync::atomic::Ordering::Relaxed);
                service.retry_after = Some(Instant::now() + Duration::from_secs(30));
                return Err(Unavailable);
            }
        }
    }
    if let Some(w) = &mut service.worker
        && let Ok(v) = w.get(text, query, source)
    {
        let was_idle = service.release_at.is_none();
        service.release_at = Some(Instant::now() + IDLE_PERIOD);
        if was_idle {
            pool.changed.notify_one();
        }
        READY.store(true, std::sync::atomic::Ordering::Relaxed);
        if query && source.is_none() {
            *cache.lock().map_err(|_| Unavailable)? = Some((text.to_owned(), v.clone()))
        }
        // Workers predating source-vector calibration ignore the optional key.
        // Their embedding of the empty text cannot rank file neighbours.
        if source.is_some_and(|vector| vector != v.vector.as_slice()) {
            return Err(Unavailable);
        }
        return Ok(v);
    }
    READY.store(false, std::sync::atomic::Ordering::Relaxed);
    service.worker = None;
    service.release_at = None;
    if query {
        service.retry_after = Some(Instant::now() + Duration::from_secs(30));
    }
    Err(WorkerEnded)
}
pub(super) fn encode(values: &[f32]) -> Vec<u8> {
    let scale = values.iter().map(|v| v.abs()).fold(0f32, f32::max) / 127.;
    let mut bytes = Vec::with_capacity(6 + values.len());
    bytes.extend_from_slice(&scale.to_le_bytes());
    bytes.extend_from_slice(&(values.len() as u16).to_le_bytes());
    bytes.extend(values.iter().map(|v| {
        ((f64::from(*v) / f64::from(scale) + 0.5)
            .floor()
            .clamp(-127., 127.) as i8) as u8
    }));
    bytes
}
/// The normalized mean of the source file’s already indexed passage vectors.
fn source_vector(db: &Connection, key: &str) -> crate::CoreResult<Option<Vec<f32>>> {
    let mut stmt=db.prepare("SELECT v.encoded FROM chunks c JOIN vectors v ON c.id=v.chunk_id WHERE c.sha256=? AND v.embedder=? AND length(v.encoded)=390 ORDER BY c.ordinal LIMIT 400").map_err(sql)?;
    let mut rows = stmt.query(params![key, ID]).map_err(sql)?;
    let mut sum = vec![0f32; 384];
    while let Some(row) = rows.next().map_err(sql)? {
        let bytes = row
            .get_ref(0)
            .map_err(sql)?
            .as_blob()
            .map_err(io::Error::other)?;
        let scale = f32::from_le_bytes(
            bytes[..4]
                .try_into()
                .expect("This slice is exactly four bytes"),
        );
        if u16::from_le_bytes([bytes[4], bytes[5]]) != 384 || !scale.is_finite() || scale <= 0. {
            continue;
        }
        for (s, byte) in sum.iter_mut().zip(&bytes[6..]) {
            *s += scale * f32::from(*byte as i8);
        }
    }
    let norm = sum.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !norm.is_finite() || norm <= 0. {
        return Ok(None);
    }
    for v in &mut sum {
        *v /= norm;
    }
    Ok(Some(sum))
}
pub(super) struct Candidate {
    pub id: i64,
    pub score: f32,
    pub strength: bool,
    pub weight: f64,
}
pub(super) fn candidates(
    db: &Connection,
    query: &str,
    source: Option<&str>,
    scope: &str,
    arguments: &[rusqlite::types::Value],
) -> crate::CoreResult<Option<Vec<Candidate>>> {
    let known: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM vectors WHERE embedder=? AND length(encoded)=390)",
            [ID],
            |r| r.get(0),
        )
        .map_err(sql)?;
    if !known {
        return Ok(None);
    }
    let query_embedding = if let Some(key) = source {
        source_vector(db, key)?.and_then(|v| request_embedding("", true, Some(&v)))
    } else {
        embed(query, true)
    };
    let Some(input) = query_embedding else {
        return Ok(None);
    };
    let Some([order, strong]) = input.baseline else {
        return Ok(None);
    };
    let mut params = vec![rusqlite::types::Value::Text(ID.into())];
    params.extend_from_slice(arguments);
    let mut q = db
        .prepare(&format!(
            "SELECT chunk_id,encoded FROM vectors WHERE embedder=? AND length(encoded)=390 {scope}"
        ))
        .map_err(sql)?;
    let mut rows = q.query(rusqlite::params_from_iter(params)).map_err(sql)?;
    let mut best = Vec::new();
    while let Some(row) = rows.next().map_err(sql)? {
        let bytes = row
            .get_ref(1)
            .map_err(sql)?
            .as_blob()
            .map_err(io::Error::other)?;
        let dim = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if dim != input.vector.len() {
            continue;
        }
        let scale = f32::from_le_bytes(
            bytes[..4]
                .try_into()
                .expect("This slice is exactly four bytes"),
        );
        let score = (input
            .vector
            .iter()
            .zip(&bytes[6..])
            .map(|(v, b)| f64::from(*v) * f64::from(*b as i8))
            .sum::<f64>()
            * f64::from(scale)) as f32;
        if !score.is_finite() || score < 0.4 {
            continue;
        }
        let strength = (((score - strong.0) / strong.1) * 10.).round() / 10. >= 3.5;
        let weight =
            0.1 + 0.9 * f64::from((((score - order.0) / order.1 - 1.) / 3.5).clamp(0., 1.));
        best.push(Candidate {
            id: row.get(0).map_err(sql)?,
            score,
            strength,
            weight,
        });
        if best.len() >= 400 {
            best.sort_by(|a, b| b.score.total_cmp(&a.score));
            best.truncate(200)
        }
    }
    best.sort_by(|a, b| b.score.total_cmp(&a.score));
    best.truncate(200);
    Ok(Some(best))
}
pub(super) fn index_pending(
    db: &Connection,
    verify: &dyn Fn() -> io::Result<()>,
    progress: &mut progress::Pass<'_>,
) -> crate::CoreResult<bool> {
    const LIMIT: usize = 400;
    const CHUNKS: &str = "FROM chunks c JOIN contents s ON s.sha256=c.sha256
        LEFT JOIN embedding_tries t ON t.chunk_id=c.id AND t.embedder=?1
        LEFT JOIN vectors v ON v.chunk_id=c.id AND v.embedder=?1
        WHERE c.ordinal<400 AND length(c.body)<=131072
        AND s.kind IN ('text','markdown','docx','pptx','pdf','document','picture','chat')";
    const PENDING: &str = "v.chunk_id IS NULL AND coalesce(t.tries,0)<2";
    let (total, pending): (usize, usize) = db
        .query_row(
            &format!("SELECT count(*), count(*) FILTER (WHERE {PENDING}) {CHUNKS}"),
            [ID],
            |row| {
                Ok((
                    row.get::<_, u32>(0)? as usize,
                    row.get::<_, u32>(1)? as usize,
                ))
            },
        )
        .map_err(sql)?;
    if pending == 0 {
        return Ok(false);
    }
    let mut done = total - pending;
    progress.phase_at(IndexPhase::Meaning, Some(total), done);
    let waiting = db
        .prepare(&format!(
            "SELECT c.id, coalesce(t.tries,0) {CHUNKS} AND {PENDING} ORDER BY c.id LIMIT {LIMIT}"
        ))
        .map_err(sql)?
        .query_map([ID], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?))
        })
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    let mut read = db
        .prepare("SELECT body FROM chunks WHERE id=?")
        .map_err(sql)?;
    let mut endings = 0;
    for (chunk, tries) in waiting {
        let bytes: Vec<u8> = read.query_row([chunk], |row| row.get(0)).map_err(sql)?;
        let body = rank::inflate(&bytes)?;
        let result = try_embedding(&body, false, None);
        if matches!(result, Err(EmbeddingMiss::Unavailable)) {
            return Ok(false);
        }
        let tx = db.unchecked_transaction().map_err(sql)?;
        match result {
            Ok(e) => {
                tx.execute(
                    "INSERT INTO vectors(chunk_id,embedder,encoded) VALUES(?,?,?)",
                    params![chunk, ID, encode(&e.vector)],
                )
                .map_err(sql)?;
                tx.execute(
                    "DELETE FROM embedding_tries WHERE chunk_id=? AND embedder=?",
                    params![chunk, ID],
                )
                .map_err(sql)?;
                tx.execute(
                    "INSERT OR REPLACE INTO meta(key,value) VALUES('vectorsToken',?)",
                    [uuid::Uuid::new_v4().to_string()],
                )
                .map_err(sql)?;
                endings = 0;
                done += 1;
            }
            Err(_) => {
                let tries = tries + 1;
                tx.execute(
                    "INSERT INTO embedding_tries(chunk_id,embedder,tries) VALUES(?,?,?)
                     ON CONFLICT(chunk_id,embedder) DO UPDATE SET tries=excluded.tries",
                    params![chunk, ID, tries],
                )
                .map_err(sql)?;
                endings += 1;
                if tries == 2 {
                    tx.execute(
                        "INSERT INTO vectors(chunk_id,embedder,encoded) VALUES(?,?,X'')",
                        params![chunk, ID],
                    )
                    .map_err(sql)?;
                    done += 1;
                }
            }
        }
        verify()?;
        tx.commit().map_err(sql)?;
        progress.advance(done);
        if endings == 9 {
            return Ok(false);
        }
    }
    // A failed passage waits for a later ordinary pass. Only unread work
    // beyond this pass's budget calls for an immediate continuation.
    Ok(pending > LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs as std_fs, os::unix::fs::PermissionsExt};

    #[test]
    fn queries_yield_to_real_work_but_not_to_the_idle_timer() {
        let pool = WorkerPool::default();
        let timer = pool.service.lock().unwrap();
        let query = pool.admit(true).expect("the timer is not using the worker");
        drop(timer);
        assert!(pool.admit(true).is_none());
        drop(query);
        let index = pool.admit(false).unwrap();
        assert!(pool.admit(true).is_none());
        drop(index);
        assert!(pool.admit(true).is_some());
    }

    #[test]
    fn poisoned_passage_is_confirmed_once_and_does_not_block_later_vectors() -> io::Result<()> {
        let Some(fixture) = std::env::var_os("AMPLEFILE_TEST_POISONED_PASSAGE") else {
            let temp = tempfile::tempdir()?;
            let worker = temp.path().join("index-worker");
            std_fs::write(
                &worker,
                r#"#!/usr/bin/python3
import json
import os
import sys
if sys.platform == "darwin" and os.environ.get("GGML_METAL_DEVICES") != "0":
    sys.exit(2)
for line in sys.stdin:
    if json.loads(line)["text"].startswith("poison"):
        sys.exit(3)
    print(json.dumps({"vector": [0.2] * 384, "baseline": None}), flush=True)
"#,
            )?;
            std_fs::set_permissions(&worker, std_fs::Permissions::from_mode(0o700))?;
            let result = Command::new(std::env::current_exe()?)
                .args([
                    "poisoned_passage_is_confirmed_once_and_does_not_block_later_vectors",
                    "--nocapture",
                ])
                .env("AMPLEFILE_TEST_POISONED_PASSAGE", temp.path())
                .env("AMPLEFILE_INDEX_WORKER", &worker)
                .env("AMPLEFILE_INDEX_MODEL", temp.path().join("model"))
                .output()?;
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
            return Ok(());
        };
        let fixture = PathBuf::from(fixture);
        let state = fixture.join("profile");
        let root = fixture.join("Project");
        std_fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;
        // One file orders both chunks independently of directory traversal.
        std_fs::write(
            root.join("notes.txt"),
            format!("poison {}\nhealthy", "word ".repeat(399)),
        )?;
        for expected in [1, 2, 2] {
            let (_, more) =
                super::super::sync::refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
            assert!(!more);
            let scope = Scope::new(&state, &folder, false)?;
            let db = open_db(&scope, &state, false)?.expect("index database");
            let tries: u32 = db
                .query_row(
                    "SELECT t.tries FROM embedding_tries t JOIN chunks c ON c.id=t.chunk_id
                 WHERE t.embedder=? AND c.ordinal=0",
                    [ID],
                    |row| row.get(0),
                )
                .map_err(sql)?;
            assert_eq!(tries, expected);
            let markers = db.prepare(
                "SELECT c.ordinal,length(v.encoded) FROM vectors v JOIN chunks c ON c.id=v.chunk_id
                 WHERE v.embedder=? ORDER BY c.ordinal",
            ).map_err(sql)?
                .query_map([ID], |row| Ok((row.get::<_, u32>(0)?, row.get::<_, u32>(1)?)))
                .map_err(sql)?
                .collect::<Result<Vec<_>, _>>().map_err(sql)?;
            if expected == 1 {
                assert_eq!(markers, [(1, 390)]);
            } else {
                assert_eq!(markers, [(0, 0), (1, 390)]);
            }
        }
        // An exactly full batch does not request another pass. With one
        // more eligible passage, the next pass processes only the remainder.
        std_fs::write(root.join("exact.txt"), "first ".repeat(400 * 400))?;
        let (_, more) =
            super::super::sync::refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
        assert!(!more);
        std_fs::write(root.join("next.txt"), "second ".repeat(400 * 400))?;
        std_fs::write(root.join("final.txt"), "final passage")?;
        let (_, more) =
            super::super::sync::refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
        assert!(more);
        let (_, more) =
            super::super::sync::refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
        assert!(!more);
        let scope = Scope::new(&state, &folder, false)?;
        let db = open_db(&scope, &state, false)?.expect("index database");
        assert_eq!(
            count(&db, "SELECT count(*) FROM vectors WHERE length(encoded)>0").map_err(sql)?,
            802
        );
        stop();
        Ok(())
    }
}
