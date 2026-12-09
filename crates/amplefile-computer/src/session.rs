//! One reference space per active turn. Track epochs by native application and
//! serialize physical effects across Chats. No raw bus names, window IDs, or
//! helper commands are model-selectable.
#[cfg(target_os = "linux")]
use crate::linux_helper::{self as platform, HelperState};
#[cfg(target_os = "macos")]
use crate::mac::{self as platform, HelperState};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::{watch, Mutex as AsyncMutex};
use uuid::Uuid;
mod action;
mod note;
mod observations;
mod outline;
mod outputs;
mod ranking;
use outline::{Capture, ObservationMode, Window};

type Result<T> = io::Result<T>;
fn bad(msg: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_string())
}
#[cfg(target_os = "linux")]
fn native_error(error: crate::ProtocolError) -> io::Error {
    if error.message == crate::atspi::SETUP_GUIDANCE {
        return bad(error.message);
    }
    io::Error::other(error.message)
}
#[cfg(target_os = "macos")]
fn native_error(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::other(error)
}
fn field<'a>(v: &'a Value, k: &str, limit: usize) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty() && s.len() <= limit)
        .ok_or_else(|| bad(format!("A valid {k} is required.")))
}
pub fn runtime() -> Result<&'static tokio::runtime::Runtime> {
    static RT: OnceLock<Result<tokio::runtime::Runtime>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
    })
    .as_ref()
    .map_err(io::Error::other)
}
#[derive(Default)]
struct Sessions {
    live: HashMap<String, Arc<Session>>,
    revoked: HashSet<String>,
}
#[derive(Default)]
pub struct Service {
    #[cfg(target_os = "macos")]
    pub(crate) mac: Arc<crate::mac::Bridge>,
    #[cfg(target_os = "linux")]
    pub(crate) sharing: crate::sharing::Sharing,
    sessions: Mutex<Sessions>,
    input: AsyncMutex<()>,
    epochs: Mutex<HashMap<u64, u64>>,
}
struct Session {
    used: std::sync::atomic::AtomicBool,
    outputs: Mutex<outputs::Pages>,
    native: Native,
    data: AsyncMutex<Data>,
    stop: watch::Sender<bool>,
}
#[cfg(target_os = "linux")]
type Native = Arc<HelperState>;
#[cfg(target_os = "macos")]
type Native = Arc<Mutex<HelperState>>;
#[derive(Default)]
struct Data {
    #[cfg(target_os = "linux")]
    generation: u64,
    roots: HashMap<String, Window>,
    next_root: usize,
    captures: Vec<Capture>,
}
impl Service {
    pub fn close(&self, key: &str) {
        self.end_session(key);
        #[cfg(target_os = "linux")]
        self.sharing.release(key);
        #[cfg(target_os = "macos")]
        self.mac.release(key);
    }
    pub fn revoke(&self, key: &str) -> impl FnOnce() + 'static {
        self.end_session(key);
        #[cfg(target_os = "linux")]
        let helper = self.sharing.revoke(key);
        #[cfg(target_os = "macos")]
        self.mac.release(key);
        move || {
            #[cfg(target_os = "linux")]
            if let Some(helper) = helper {
                let _ = helper.stop();
            }
        }
    }
    fn end_session(&self, key: &str) {
        let mut s = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(live) = s.live.remove(key) {
            live.stop.send_replace(true);
        }
        s.revoked.remove(key);
    }
    pub fn take_over(&self, key: &str) {
        let mut s = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        s.revoked.insert(key.to_string());
        if let Some(live) = s.live.remove(key) {
            live.stop.send_replace(true);
        }
        drop(s);
        #[cfg(target_os = "linux")]
        if let Some(helper) = self.sharing.revoke(key) {
            let _ = helper.stop();
        }
        #[cfg(target_os = "macos")]
        self.mac.release(key);
    }
    pub fn active_sessions(&self) -> Vec<String> {
        let sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        let mut keys = sessions
            .live
            .iter()
            .filter(|(_, s)| s.used.load(std::sync::atomic::Ordering::Acquire))
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        keys.sort();
        keys
    }
    fn epoch(&self, pid: u64) -> u64 {
        *self
            .epochs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&pid)
            .unwrap_or(&0)
    }
    fn changed(&self, pid: u64) {
        let mut m = self.epochs.lock().unwrap_or_else(|p| p.into_inner());
        *m.entry(pid).or_default() += 1;
    }
    pub fn begin(&self, key: &str) -> Result<()> {
        if key.is_empty() || key.len() > 512 {
            return Err(bad("Invalid Computer Control session."));
        }
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| io::Error::other("Computer Control service is unavailable."))?;
        if sessions.revoked.contains(key) {
            return Err(bad("The person took over this session."));
        }
        if sessions.live.len() >= 128 && !sessions.live.contains_key(key) {
            return Err(bad("Too many active Computer Control sessions."));
        }
        if let std::collections::hash_map::Entry::Vacant(entry) = sessions.live.entry(key.into()) {
            entry.insert(Arc::new(Session {
                used: Default::default(),
                outputs: Default::default(),
                #[cfg(target_os = "linux")]
                native: Arc::new(HelperState::default()),
                #[cfg(target_os = "macos")]
                native: Arc::new(Mutex::new(HelperState {
                    bridge: self.mac.clone(),
                    session: key.to_owned(),
                })),
                data: AsyncMutex::default(),
                stop: watch::channel(false).0,
            }));
        }
        #[cfg(target_os = "macos")]
        self.mac.begin(key);
        Ok(())
    }
    pub fn call(&self, key: &str, name: &str, args: Value) -> Result<Value> {
        if key.is_empty()
            || key.len() > 512
            || !args.is_object()
            || serde_json::to_vec(&args)?.len() > 128 * 1024
        {
            return Err(bad("Invalid Computer Control request."));
        }
        if !matches!(
            name,
            "find_roots"
                | "observe_ui"
                | "search_ui"
                | "inspect_ui"
                | "expand_ui"
                | "act_ui"
                | "wait_for"
                | "read_text"
        ) {
            return Err(bad("Unknown Computer Control tool."));
        }
        let live = self
            .sessions
            .lock()
            .map_err(|_| io::Error::other("Computer Control service is unavailable."))?
            .live
            .get(key)
            .cloned()
            .ok_or_else(|| bad("This turn no longer controls the desktop."))?;
        live.used.store(true, std::sync::atomic::Ordering::Release);
        if name == "read_text" && args["ref"].as_str().is_some_and(|r| r.starts_with("@o")) {
            if *live.stop.borrow() {
                return Err(bad("Computer Control stopped."));
            }
            return live
                .outputs
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .read(&args);
        }
        #[cfg(target_os = "linux")]
        if let Some(reply) = self.sharing.route(key, name, &args, &live.stop)? {
            return if name == "find_roots" {
                outputs::root_reply(reply, &args)
            } else {
                Ok(reply)
            };
        }
        let result=runtime()?.block_on(async {
            let mut stop=live.stop.subscribe();
            if *stop.borrow(){return Err(bad("Computer Control stopped."));}
            let execute = self.execute(&live, name, &args);
            if name == "act_ui" {
                return tokio::time::timeout(Duration::from_secs(100), execute)
                    .await.map_err(|_| io::Error::new(io::ErrorKind::TimedOut,
                        "Computer Control timed out; its external effects are uncertain. Observe again before issuing more input."))?;
            }
            tokio::select!{biased;
                _=stop.changed()=>Err(bad("Computer Control stopped. Observe again before issuing more input.")),
                v=tokio::time::timeout(Duration::from_secs(if name=="wait_for"{100}else{35}),execute)=>v.map_err(|_| io::Error::new(io::ErrorKind::TimedOut,"Computer Control timed out."))?,
            }
        });
        #[cfg(target_os = "linux")]
        let result = if name == "find_roots"
            && args.get("kind").is_none()
            && self.sharing.matching(&args)
            && self.sharing.summary()["state"] == "active"
        {
            let mut query = args.clone();
            query["kind"] = "shared_screen".into();
            match self.sharing.route(key, name, &query, &live.stop) {
                Ok(Some(screen)) => {
                    let extra: Value = serde_json::from_str(
                        screen["content"][0]["text"].as_str().unwrap_or("{}"),
                    )?;
                    if let Some(row) = extra["roots"].as_array().and_then(|rows| rows.first()) {
                        let (mut list, notice) = match result {
                            Ok(native) => (serde_json::from_str(native["content"][0]["text"].as_str().unwrap_or("{}"))?, None),
                            Err(_) if !*live.stop.borrow() => (json!({"roots":[],"totalMatches":0}),
                                Some("Application accessibility roots are unavailable. The explicitly shared screen remains available as a visual target.")),
                            Err(e) => return Err(e),
                        };
                        if let Some(rows) = list["roots"].as_array_mut() {
                            rows.insert(0, row.clone());
                        }
                        list["totalMatches"] =
                            (list["totalMatches"].as_u64().unwrap_or(0) + 1).into();
                        if let Some(notice) = notice {
                            list["detail"] = json!(notice);
                        }
                        Ok(output(list, None))
                    } else {
                        result
                    }
                }
                Ok(None) => result,
                Err(_) if !*live.stop.borrow() && result.is_ok() => result,
                Err(error) => Err(error),
            }
        } else {
            result
        };
        let mut result = result?;
        if name == "find_roots" {
            result = outputs::root_reply(result, &args)?;
        }
        live.outputs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .bound(name, &mut result);
        Ok(result)
    }
    async fn execute(&self, s: &Session, name: &str, args: &Value) -> Result<Value> {
        let mut data = s.data.lock().await;
        #[cfg(target_os = "linux")]
        {
            let generation = s.native.generation().await;
            if data.generation != generation {
                data.generation = generation;
                data.roots.clear();
                data.captures.clear();
            }
        }

        if name == "find_roots" {
            return data.find(&s.native, args).await;
        }
        if name == "observe_ui" {
            let root = data
                .roots
                .get(field(args, "root", 150)?)
                .ok_or_else(|| bad("Choose a root returned by find_roots in this Chat."))?
                .clone();
            let mode = ObservationMode::parse(args["mode"].as_str().unwrap_or("fused"))?;
            return data
                .observe(&s.native, &root, mode, self.epoch(root.pid))
                .await;
        }
        let id = field(args, "stateId", 150)?;
        data.captures
            .retain(|c| c.time.elapsed() < Duration::from_secs(1800));
        let cap = data
            .captures
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| bad("This observation has expired or belongs to another Chat."))?
            .clone();
        if name == "inspect_ui" {
            return cap.inspect(name, args);
        }
        if name == "expand_ui" {
            return data
                .expand(&s.native, &cap, args, self.epoch(cap.root.pid))
                .await;
        }
        if self.epoch(cap.root.pid) != cap.epoch {
            return Err(bad(
                "Another action changed this application. Observe its window again.",
            ));
        }
        match name {
            "search_ui" => {
                let initial = cap.search(args)?;
                if cap.search_has_actionable_match(&initial) {
                    return Ok(initial);
                }
                let Some(current) = data
                    .captures
                    .last_mut()
                    .filter(|current| current.id == cap.id && current.text_search_allowed)
                else {
                    return Ok(initial);
                };
                // Like the release, only the current look can request text recognition.
                // Semantic mode never opts into it, and a look can try only once.
                current.text_search_allowed = false;
                data.observe(&s.native, &cap.root, ObservationMode::SearchText, cap.epoch)
                    .await?;
                let Some(latest) = data.captures.last() else {
                    return Ok(initial);
                };
                let mut result = latest.search(args)?;
                if let Some(text) = result["content"][0]["text"].as_str() {
                    let note = if latest.text_search_allowed {
                        "The observation was refreshed to check for more text."
                    } else {
                        "Text recognition was run for this search after the outline had no matches."
                    };
                    result["content"][0]["text"] = format!("{text}\n{note}").into();
                }
                Ok(result)
            }
            "read_text" => {
                let node = cap.node(field(args, "ref", 128)?)?;
                let offset = args["offset"].as_u64().unwrap_or(0);
                let result = platform::read_text(
                    &s.native,
                    &json!({"lookId":cap.look,"elementRef":node.wire,"offset":offset,"limit":12288}),
                )
                .await
                .map_err(native_error)?;
                let text = result["text"]
                    .as_str()
                    .filter(|text| !text.is_empty())
                    .unwrap_or("(empty text slice)");
                Ok(json!({"content":[{"type":"text","text":text}],
                    "structuredContent":result,"isError":false}))
            }
            "wait_for" => {
                let condition = action::condition(&cap, args)?;
                let result = platform::wait_for(&s.native, &condition)
                    .await
                    .map_err(native_error)?;
                let headline = if result["found"] == true {
                    if condition["gone"] == true {
                        "Condition disappeared.".into()
                    } else {
                        "Condition appeared.".into()
                    }
                } else if result["complete"] == false {
                    "Could not confirm the condition: part of the window could not be read, or it is larger than the scan limit. Check the observation below.".into()
                } else {
                    format!(
                        "Timed out after {}ms waiting for condition.",
                        condition["timeoutMs"]
                    )
                };
                let mut observed = data
                    .observe(
                        &s.native,
                        &cap.root,
                        ObservationMode::Fused,
                        self.epoch(cap.root.pid),
                    )
                    .await?;
                let successor = data.captures.last().ok_or_else(|| {
                    bad("No observation state is available. Call observe_ui first.")
                })?;
                let view = observations::wait_view(&cap, successor);
                observed["content"] = json!([{"type":"text","text":format!("{headline}\n{view}")}]);
                Ok(observed)
            }
            "act_ui" => {
                let ops = action::steps(&cap, args)?;
                let condition = args
                    .get("expect")
                    .map(|v| action::condition(&cap, v))
                    .transpose()?;
                let mut stop = s.stop.subscribe();
                let _physical = tokio::select! {
                    biased;
                    _ = stop.changed() => return Ok(action::stopped(Vec::new(), false)),
                    guard = self.input.lock() => guard,
                };
                if self.epoch(cap.root.pid) != cap.epoch {
                    return Err(bad("The observation is stale. Observe the window again."));
                }
                self.changed(cap.root.pid);
                let action_count = ops.len();
                let mut results = Vec::new();
                let mut interrupted = false;
                let dispatch_deadline = Instant::now() + Duration::from_secs(90);
                for op in ops {
                    if *stop.borrow() {
                        return Ok(action::stopped(results, false));
                    }
                    let text_units = op["params"]["text"]
                        .as_str()
                        .map_or(0, |text| text.encode_utf16().count());
                    let remaining = dispatch_deadline.saturating_duration_since(Instant::now());
                    let timeout = remaining.min(Duration::from_millis(
                        (text_units as u64 * 25 + 4000).max(15000),
                    ));
                    let delivery = action::deliver(&s.native, op, &s.stop);
                    let result = tokio::select! {
                        biased;
                        _ = stop.changed() => return Ok(action::stopped(results, true)),
                        result = action::bounded_delivery(delivery, timeout) => result,
                    };
                    let result = match result {
                        Err(_) => return Ok(action::uncertain(
                            results,
                            action_count,
                            "Computer helper 'act' timed out; its external effects are uncertain.",
                        )),
                        Ok(Err(error)) if error["code"] == "interrupted_unknown" => {
                            return Ok(action::uncertain(
                                results,
                                action_count,
                                error["message"]
                                    .as_str()
                                    .unwrap_or("The action may have been delivered."),
                            ));
                        }
                        Ok(result) => result,
                    };
                    match result {
                        Ok(v) => {
                            let failed = v["outcome"] == "didnt";
                            results.push(v);
                            if failed {
                                interrupted = true;
                                break;
                            }
                        }
                        Err(e) => {
                            results.push(json!({"outcome":"didnt","error":e}));
                            interrupted = true;
                            break;
                        }
                    }
                }
                drop(_physical);
                let mut verification = None;
                let successor = async {
                    if let Some(condition) = &condition {
                        if !interrupted {
                            let result = platform::wait_for(&s.native, condition)
                                .await
                                .map_err(native_error)?;
                            let satisfied = result["found"] == true;
                            verification = Some(if satisfied {
                                if action::already_satisfied(&cap, condition) {
                                    "preexisting"
                                } else {
                                    "verified"
                                }
                            } else if result["complete"] == false {
                                "unverified"
                            } else {
                                "failed"
                            });
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    data.observe(
                        &s.native,
                        &cap.root,
                        ObservationMode::Fused,
                        self.epoch(cap.root.pid),
                    )
                    .await
                };
                let next = tokio::select! {
                    biased;
                    _ = stop.changed() => return Ok(action::stopped(results, false)),
                    result = successor => result,
                };
                let mut next = match next {
                    Ok(next) => next,
                    Err(error) => {
                        data.captures
                            .retain(|capture| capture.root.id != cap.root.id);
                        #[cfg(target_os = "linux")]
                        let backend =
                            (data.generation == s.native.generation().await).then_some(&s.native);
                        #[cfg(target_os = "macos")]
                        let backend = Some(&s.native);
                        return action::without_successor(
                            backend,
                            &cap.root,
                            results,
                            action_count,
                            condition.as_ref(),
                            error,
                            interrupted,
                        )
                        .await;
                    }
                };
                let unmet = matches!(verification, Some("failed" | "unverified"));
                let mut outcome = match verification {
                    Some("verified") => "worked",
                    Some("failed") => "did not work",
                    Some("unverified") => "uncertain",
                    _ if results.iter().any(|step| step["outcome"] == "didnt") => "did not work",
                    _ if results.iter().any(|step| step["outcome"] == "unknown") => "uncertain",
                    _ => "worked",
                };
                if let Some(successor) = data.captures.last_mut() {
                    let acted = args["actions"]
                        .as_array()
                        .and_then(|actions| actions.get(results.len().saturating_sub(1)))
                        .filter(|_| {
                            results
                                .last()
                                .is_some_and(|step| step["outcome"] != "didnt")
                        })
                        .and_then(|action| action["ref"].as_str());
                    successor.note_after_action(&mut next, acted);
                    observations::replace_with_diff(&mut next, &cap, successor);
                    if let Some(actions) = args["actions"]
                        .as_array()
                        .filter(|_| !interrupted && !unmet)
                    {
                        outcome = action::text_outcome(
                            outcome,
                            &actions[..results.len()],
                            &cap,
                            successor,
                        );
                    }
                }
                let attempts = results.len();
                let plural = if attempts == 1 { "" } else { "s" };
                let mut headline = format!(
                    "Attempted {attempts} checked UI action{plural} in {} — {}. Returned state {}.",
                    cap.root.app,
                    cap.root.title,
                    next["structuredContent"]["stateId"]
                        .as_str()
                        .unwrap_or_default(),
                );
                let lines = action::outcome_lines(
                    outcome,
                    &results,
                    interrupted.then(|| attempts.saturating_sub(1)),
                    action_count,
                    verification,
                    condition.as_ref(),
                );
                for line in lines {
                    headline.push('\n');
                    headline.push_str(&line);
                }
                if let Some(text) = next["content"][0]["text"].as_str() {
                    let rest = text.split_once("\n\n").map_or("", |(_, rest)| rest);
                    next["content"][0]["text"] = format!("{headline}\n\n{rest}").into();
                }
                next["structuredContent"]["steps"] = json!(results);
                next["structuredContent"]["postcondition"] = json!(verification);
                next["structuredContent"]["outcome"] = json!(outcome);
                next["isError"] = (interrupted || unmet || outcome == "did not work").into();
                Ok(next)
            }
            _ => Err(bad("Unknown Computer Control tool.")),
        }
    }
}
fn output(value: Value, image: Option<Value>) -> Value {
    let mut content = vec![json!({"type":"text","text":value.to_string()})];
    if let Some(image) = image {
        content.push(image);
    }
    json!({"content":content,"isError":false})
}
