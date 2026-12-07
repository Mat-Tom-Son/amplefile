//! A real external Pi performs the file write. Only the loopback fixture
//! responds to model requests; its wire timestamps share the observer's clock.
use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
#[derive(Clone)]
pub struct Plan {
    pub label: String,
    pub word: String,
    pub file: String,
    pub release_hold: bool,
    pub hold: bool,
    pub tcp_pair: Option<(u16, u16)>,
    pub requests: usize,
    pub reuse_context: Vec<Value>,
    pub background_requests: usize,
    pub events: Vec<(String, f64)>,
    pub errors: Vec<String>,
}
pub struct Peer {
    pub plan: Arc<Mutex<Option<Plan>>>,
    pub clock: Instant,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    path: PathBuf,
    prior: Vec<u8>,
    ours: Vec<u8>,
}
impl Peer {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join("pi/models.json");
        ensure(
            path.canonicalize()? == path,
            "Use a regular fixture model file.",
        )?;
        let prior = fs::read(&path)?;
        let mut settings: Value = serde_json::from_slice(&prior)?;
        let provider = &mut settings["providers"]["linux-installed-fixture"];
        ensure(
            provider["apiKey"] == "synthetic-not-a-secret"
                && provider["baseUrl"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("http://127.0.0.1:")),
            "Expected disposable model credentials.",
        )?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        provider["baseUrl"] = json!(format!("http://{}/v1", listener.local_addr()?));
        let ours = serde_json::to_vec(&settings)?;
        fs::write(&path, &ours)?;
        let clock = Instant::now();
        let stop = Arc::new(AtomicBool::new(false));
        let plan = Arc::new(Mutex::new(None));
        let (stop2, plans) = (stop.clone(), plan.clone());
        let worker = thread::spawn(move || {
            while !stop2.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = plans.clone();
                        let q = stop2.clone();
                        thread::spawn(move || {
                            if let Err(e) = serve(stream, &state, clock, q)
                                && let Some(p) = state.lock().unwrap().as_mut()
                            {
                                p.errors.push(e.to_string());
                            }
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        sleep(Duration::from_millis(2))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            clock,
            plan,
            stop,
            worker: Some(worker),
            path,
            prior,
            ours,
        })
    }
    pub fn arm(&self, label: String, word: String, file: String, hold: bool) {
        *self.plan.lock().unwrap() = Some(Plan {
            label,
            word,
            file,
            hold,
            release_hold: false,
            tcp_pair: None,
            requests: 0,
            reuse_context: vec![],
            background_requests: 0,
            events: vec![],
            errors: vec![],
        });
    }
    pub fn finish_hold(&self) {
        self.plan.lock().unwrap().as_mut().unwrap().release_hold = true;
    }
    pub fn snapshot(&self) -> Plan {
        self.plan.lock().unwrap().clone().unwrap()
    }
    pub fn ms(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000.
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
        if fs::read(&self.path).ok() == Some(self.ours.clone()) {
            let _ = fs::write(&self.path, &self.prior);
        }
    }
}
fn serve(
    mut s: TcpStream,
    state: &Mutex<Option<Plan>>,
    clock: Instant,
    quit: Arc<AtomicBool>,
) -> Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(&s);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    ensure(
        first.starts_with("POST /v1/chat/completions "),
        "Unexpected model route.",
    )?;
    let mut size = None;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line == "\r\n" {
            break;
        }
        ensure(
            !line.is_empty() && line.len() < 8192,
            "Invalid model header.",
        )?;
        if let Some((key, v)) = line.split_once(':')
            && key.eq_ignore_ascii_case("content-length")
        {
            size = Some(v.trim().parse::<usize>()?);
        }
    }
    let n = size
        .filter(|v| *v < 8 * 1024 * 1024)
        .ok_or("Invalid fixture body.")?;
    let mut bytes = vec![0; n];
    reader.read_exact(&mut bytes)?;
    drop(reader);
    let b: Value = serde_json::from_slice(&bytes)?;
    // The release also makes unscoped suggestion/title inference calls. Return
    // a fixed response and account for them separately from the measured Chat.
    let relevant = {
        let mut st = state.lock().unwrap();
        if let Some(p) = st.as_mut() {
            let match_task = b["messages"].to_string().contains(&p.label)
                && b["tools"]
                    .as_array()
                    .is_some_and(|t| t.iter().any(|v| v["function"]["name"] == "write"));
            if !match_task {
                p.background_requests += 1;
            }
            match_task
        } else {
            false
        }
    };
    if !relevant {
        let chunk = json!({"id":"background","object":"chat.completion.chunk","created":1,"model":"fixture-model","choices":[{"index":0,"delta":{"role":"assistant","content":"[]"},"finish_reason":"stop"}]});
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n"
        )?;
        s.flush()?;
        return Ok(());
    }
    let (label, word, path, hold, index) = {
        let mut st = state.lock().unwrap();
        let p = st.as_mut().ok_or("Unarmed model fixture.")?;
        ensure(
            b["messages"].to_string().contains(&p.label),
            "Prompt did not carry the selected marker.",
        )?;
        p.tcp_pair = Some((s.peer_addr()?.port(), s.local_addr()?.port()));
        if p.label.starts_with("AFREUSE-") {
            let sys = b["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["role"] == "system" || v["role"] == "developer")
                .map(|v| v["content"].to_string())
                .collect::<Vec<_>>()
                .join("\n");
            let chat = b["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["role"] == "user")
                .map(|v| v["content"].to_string())
                .collect::<Vec<_>>()
                .join("\n");
            p.reuse_context.push(json!({"firstSystem":sys.contains("AFSYSTEM_SCOPE_FIRST"),"secondSystem":sys.contains("AFSYSTEM_SCOPE_REVISED"),"firstMessagePresent":chat.contains("AFREUSE-FIRST")}));
        }
        p.requests += 1;
        p.events.push((
            format!("modelRequest{}", p.requests),
            clock.elapsed().as_secs_f64() * 1000.,
        ));
        (
            p.label.clone(),
            p.word.clone(),
            p.file.clone(),
            p.hold,
            p.requests,
        )
    };
    let automated = label.starts_with("AFWATCH-");
    let phase = if automated {
        (index - 1) % 2 + 1
    } else {
        index
    };
    let path = if automated {
        path.replace("{run}", &index.div_ceil(2).to_string())
    } else {
        path
    };
    let mark = |label: &str| {
        if let Some(p) = state.lock().unwrap().as_mut() {
            p.events
                .push((label.into(), clock.elapsed().as_secs_f64() * 1000.))
        }
    };
    write!(
        s,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )?;
    let mut send = |delta: Value, reason: Value| -> io::Result<()> {
        writeln!(
            s,
            "data: {}\n",
            json!({"id":format!("fixture-{index}"),"object":"chat.completion.chunk","created":1,"model":"fixture-model","choices":[{"index":0,"delta":delta,"finish_reason":reason}]})
        )?;
        s.flush()
    };
    if hold {
        send(
            json!({"role":"assistant","content":"Still working"}),
            Value::Null,
        )?;
        mark("firstTextEmitted");
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until && !quit.load(Ordering::Acquire) {
            let release = {
                let g = state.lock().unwrap();
                let Some(p) = g.as_ref().filter(|p| p.label == label) else {
                    return Ok(());
                };
                p.release_hold
            };
            if release {
                send(
                    json!({"content":" — settled after the last window closed."}),
                    Value::Null,
                )?;
                send(json!({}), json!("stop"))?;
                mark("lastModelEvent");
                s.write_all(b"data: [DONE]\n\n")?;
                s.flush()?;
                return Ok(());
            }
            sleep(Duration::from_millis(25));
        }
        return Ok(());
    }
    sleep(Duration::from_millis(80));
    if phase == 1 {
        ensure(
            b["tools"]
                .as_array()
                .is_some_and(|v| v.iter().any(|t| t["function"]["name"] == "write")),
            "Pi did not offer its native file tool.",
        )?;
        let (tool, args) = if label.starts_with("AFMCP-") {
            ensure(
                path.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/.-_".contains(&b)),
                "Unexpected fixture path.",
            )?;
            (
                "bash",
                json!({"command":format!(r#""$AMPLEFILE_TOOL_SERVER" --harness-tools < '{path}/input.jsonl' > '{path}/answers.jsonl'"#)}),
            )
        } else {
            (
                "write",
                json!({"path":path,"content":format!("fixture {label}\n")}),
            )
        };
        send(
            json!({"role":"assistant","tool_calls":[{"index":0,"id":"call-write","type":"function","function":{"name":tool,"arguments":args.to_string()}}]}),
            Value::Null,
        )?;
        send(json!({}), json!("tool_calls"))?;
        mark("toolCallEmitted");
    } else {
        ensure(phase == 2, "Unexpected repeated model turn or file effect.")?;
        ensure(
            b["messages"]
                .as_array()
                .is_some_and(|a| a.iter().rev().take(2).any(|m| m["role"] == "tool")),
            "Pi did not return the file result.",
        )?;
        send(json!({"role":"assistant","content":word}), Value::Null)?;
        mark("firstTextEmitted");
        sleep(Duration::from_millis(480));
        send(json!({"content":" complete."}), Value::Null)?;
        send(json!({}), json!("stop"))?;
        mark("lastModelEvent");
    }
    s.write_all(b"data: [DONE]\n\n")?;
    s.flush()?;
    Ok(())
}
