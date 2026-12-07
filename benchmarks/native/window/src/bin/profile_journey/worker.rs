//! Exercise a released Chat against an isolated loopback model. Only the
//! synthetic provider written by the installed smoke fixture can be redirected.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};

fn serve(mut stream: TcpStream, nonce: &str) -> Result<bool> {
    stream.set_read_timeout(Some(Duration::from_secs(8)))?;
    let mut input = BufReader::new(&stream);
    let mut first = String::new();
    input.read_line(&mut first)?;
    ensure(
        first.starts_with("POST /v1/chat/completions "),
        "Unexpected model route.",
    )?;
    let mut length = None;
    loop {
        let mut line = String::new();
        input.read_line(&mut line)?;
        if line == "\r\n" {
            break;
        }
        ensure(
            !line.is_empty() && line.len() < 8192,
            "Invalid fixture HTTP header.",
        )?;
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    let n = length
        .filter(|n| *n > 0 && *n < 4 * 1024 * 1024)
        .ok_or("Invalid fixture model body size.")?;
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    drop(input);
    let body: Value = serde_json::from_slice(&bytes)?;
    let messages = body["messages"].to_string();
    let current = messages.contains(&format!("NATIVE_CONTINUE_{nonce}"));
    let past = messages.contains(&format!("Linux fixture completed {nonce}"));
    let answer = if current && past {
        format!("Native continuation read the prior result {nonce}.")
    } else {
        "The prior released reply was missing.".into()
    };
    let mut wire = String::new();
    for (delta, finish) in [
        (json!({"role":"assistant","content":answer}), Value::Null),
        (json!({}), json!("stop")),
    ] {
        let event = json!({"id":"chatcmpl-fixture","object":"chat.completion.chunk","created":1735689600,"model":"fixture-model","choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
        wire.push_str(&format!("data: {event}\n\n"));
    }
    wire.push_str("data: [DONE]\n\n");
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        wire.len(),
        wire
    )?;
    Ok(current && past)
}
pub struct Provider {
    path: PathBuf,
    prior: Vec<u8>,
    saved: Vec<u8>,
    stop: Arc<AtomicBool>,
    pub seen: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Provider {
    pub fn start(root: &Path, nonce: &str) -> Result<Self> {
        let path = root.join("pi/models.json");
        ensure(path.canonicalize()? == path, "Unsafe fixture model file.")?;
        let prior = fs::read(&path)?;
        let mut v: Value = serde_json::from_slice(&prior)?;
        let p = &mut v["providers"]["linux-installed-fixture"];
        ensure(
            p["apiKey"] == "synthetic-not-a-secret"
                && p["baseUrl"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("http://127.0.0.1:")),
            "Expected disposable Pi configuration.",
        )?;
        let server = TcpListener::bind(("127.0.0.1", 0))?;
        server.set_nonblocking(true)?;
        p["baseUrl"] = json!(format!("http://{}/v1", server.local_addr()?));
        let saved = serde_json::to_vec(&v)?;
        fs::write(&path, &saved)?;
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(AtomicBool::new(false));
        let (quit, observed, nonce) = (stop.clone(), seen.clone(), nonce.to_owned());
        let worker = thread::spawn(move || {
            while !quit.load(Ordering::Acquire) {
                match server.accept() {
                    Ok((s, _)) => match serve(s, &nonce) {
                        Ok(true) => observed.store(true, Ordering::Release),
                        Ok(false) => {}
                        Err(e) => eprintln!("Fixture model: {e}"),
                    },
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        sleep(Duration::from_millis(20))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            path,
            prior,
            saved,
            stop,
            seen,
            worker: Some(worker),
        })
    }
}
impl Drop for Provider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
        if fs::read(&self.path).ok().as_ref() == Some(&self.saved) {
            let _ = fs::write(&self.path, &self.prior);
        }
    }
}
pub fn check(app: &mut App, seed: &Value) -> Result<Vec<&'static str>> {
    let owner = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let nonce = string(seed, "nonce")?;
    let marker = app.root.join("rust-chat-journey.json");
    let saved = if app.release {
        serde_json::from_slice(&fs::read(&marker)?)?
    } else {
        ensure(!marker.exists(), "The native Chat phase already ran.")?;
        let sent = app.cli(&[
            "chat",
            "send",
            "--connected-folder",
            owner,
            "--conversation",
            chat,
            "--message",
            &format!("NATIVE_CONTINUE_{nonce}"),
        ])?;
        let turn = string(&sent["data"], "taskId")?;
        let wait = app.cli(&[
            "chat",
            "wait",
            "--connected-folder",
            owner,
            "--task",
            turn,
            "--timeout",
            "60",
        ])?;
        ensure(
            wait["data"]["task"]["state"] == "succeeded",
            "Native continuation failed.",
        )?;
        let info = json!({"request":wait["data"]["request"]["id"],"task":turn,"receipt":sent["receiptId"]});
        fs::write(&marker, serde_json::to_vec(&info)?)?;
        info
    };
    let request = app.cli(&["requests", "show", "--request", string(&saved, "request")?])?;
    ensure(
        request["data"]["request"]["state"] == "done",
        "Native request is unavailable after reopening.",
    )?;
    let receipt = app.cli(&["receipts", "show", "--id", string(&saved, "receipt")?])?;
    ensure(
        receipt["data"]["state"] == "ok",
        "Accepted native turn receipt unavailable.",
    )?;
    let record = app.cli(&[
        "chat",
        "result",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--messages",
        "10",
    ])?;
    let messages = record["data"]["messages"]
        .as_array()
        .ok_or("Missing messages")?;
    let phrase = format!("Native continuation read the prior result {nonce}.");
    ensure(
        messages
            .iter()
            .filter(|m| m["role"] == "assistant" && m["content"] == phrase)
            .count()
            == 1,
        "Expected one exact native answer in released Chat.",
    )?;
    let status = app.cli(&[
        "chat",
        "status",
        "--connected-folder",
        owner,
        "--task",
        string(&saved, "task")?,
    ])?;
    ensure(
        status["data"]["task"]["state"] == "succeeded",
        "Native accepted turn is absent from the shared turn journal.",
    )?;
    Ok(vec![
        "same released Chat",
        "native settled request",
        "native accepted receipt",
        "native conversation reply exactly once",
        "native durable task status",
    ])
}
