//! The window alone starts the portal chooser. Only a live turn that owns the
//! current lease can consume the selected monitor or its latest observation.
use crate::transport::{HelperRefusal, Transport};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
    io,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;
use uuid::Uuid;
fn fail(s: &str) -> io::Error {
    io::Error::other(s)
}
#[derive(Default)]
struct State {
    wire: Option<Arc<Transport>>,
    target: Option<String>,
    devices: u64,
    owner: Option<String>,
    last_owner: Option<String>,
    lease: Option<String>,
    root: Option<String>,
    observed: Option<Observation>,
    busy: bool,
}
type Point = (f64, f64);

#[derive(Clone)]
struct Observation {
    id: String,
    wire_id: String,
    input: bool,
    point: Option<Point>,
}

#[derive(Default)]
pub(crate) struct Sharing {
    state: Mutex<State>,
    order: Mutex<()>,
}
fn data(v: Value) -> Value {
    json!({"content":[{"type":"text","text":v.to_string()}],"isError":false})
}
impl Sharing {
    pub fn owner(&self) -> Option<Uuid> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .owner
            .as_deref()?
            .parse()
            .ok()
    }

    pub fn scope_task(&self) -> Option<Uuid> {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .last_owner
            .as_deref()?
            .parse()
            .ok()
    }

    pub fn summary(&self) -> Value {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if s.wire.as_ref().is_some_and(|p| !p.alive()) {
            *s = State::default();
        }
        let active = s.target.is_some();
        let requesting = !active && s.wire.is_some();
        let (state, detail) = match (active, requesting) {
            (true, _) => ("active", "Sharing the selected screen."),
            (_, true) => (
                "requesting",
                "Choose a screen in the desktop sharing dialog.",
            ),
            _ => ("idle", "Desktop sharing is off."),
        };
        json!({
            "state": state,
            "capture": active,
            "pointer": active && s.devices & 2 != 0,
            "keyboard": active && s.devices & 1 != 0,
            "controlInUse": s.owner.is_some(),
            "checkedAt": chrono::Utc::now().to_rfc3339(),
            "detail": detail
        })
    }
    pub fn start(&self) -> io::Result<Value> {
        if crate::x11::SessionKind::detect() != crate::x11::SessionKind::Wayland {
            return Err(fail("Desktop sharing requires a Wayland session."));
        }
        let wire = {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if s.wire.as_ref().is_some_and(|w| w.alive()) {
                return Err(fail(
                    "Stop the current screen share before choosing another screen.",
                ));
            }
            let w = Arc::new(Transport::launch()?);
            *s = State {
                wire: Some(w.clone()),
                ..Default::default()
            };
            w
        };
        let result = wire.call("start", json!({})).and_then(|v| {
            let target = v["targetId"]
                .as_str()
                .filter(|v| Uuid::parse_str(v).is_ok())
                .ok_or_else(|| fail("The sharing helper did not return a monitor."))?;
            let devices = v["devicesGranted"]
                .as_u64()
                .filter(|d| *d <= 7)
                .ok_or_else(|| fail("Invalid granted devices."))?;
            if v["state"] != "active" {
                return Err(fail("Desktop sharing did not start."));
            }
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if !s.wire.as_ref().is_some_and(|w| Arc::ptr_eq(w, &wire)) {
                return Err(fail("Screen sharing was stopped."));
            }
            s.target = Some(target.into());
            s.devices = devices;
            Ok(())
        });
        if let Err(e) = result {
            self.stop_matching(&wire)?;
            return Err(e);
        }
        Ok(self.summary())
    }
    fn stop_matching(&self, w: &Arc<Transport>) -> io::Result<()> {
        {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if s.wire.as_ref().is_some_and(|old| Arc::ptr_eq(old, w)) {
                *s = State::default();
            }
        }
        w.stop()
    }
    pub fn stop(&self) -> io::Result<Value> {
        let wire = {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::take(&mut *s).wire
        };
        if let Some(w) = wire {
            w.stop()?;
        }
        Ok(self.summary())
    }
    pub(super) fn revoke(&self, key: &str) -> Option<Arc<Transport>> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.last_owner.as_deref() != Some(key) {
            return None;
        }
        std::mem::take(&mut *state).wire
    }

    pub fn release(&self, key: &str) {
        let (wire, lease, must_stop) = {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if s.owner.as_deref() != Some(key) {
                return;
            }
            let Some(w) = s.wire.clone() else {
                return;
            };
            let must_stop = s.busy || s.lease.is_none();
            s.root = None;
            s.observed = None;
            s.busy = true;
            (w, s.lease.take(), must_stop)
        };
        if must_stop || wire.call("end", json!({"lease":lease})).is_err() {
            let _ = self.stop_matching(&wire);
            return;
        }
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if s.owner.as_deref() == Some(key) && s.wire.as_ref().is_some_and(|w| Arc::ptr_eq(w, &wire))
        {
            s.busy = false;
            s.owner = None;
        }
    }
    pub fn matching(&self, q: &Value) -> bool {
        q.get("app").is_none()
            && q.get("pid").is_none()
            && q.get("bundleId").is_none()
            && q["text"]
                .as_str()
                .is_none_or(|t| "shared screen".contains(&t.to_lowercase()))
    }
    pub fn route(
        &self,
        key: &str,
        tool: &str,
        q: &Value,
        stop: &watch::Sender<bool>,
    ) -> io::Result<Option<Value>> {
        let find = tool == "find_roots" && q["kind"] == "shared_screen";
        let observe = tool == "observe_ui"
            && q["root"]
                .as_str()
                .is_some_and(|v| v.starts_with("@rshare-"));
        let stored = q["stateId"]
            .as_str()
            .is_some_and(|v| v.starts_with("state-share-"));
        if !find && !observe && !stored {
            return Ok(None);
        }
        if find && !self.matching(q) {
            return Ok(Some(data(json!({"roots":[],"totalMatches":0}))));
        }
        let _ordered = self.order.lock().unwrap_or_else(|p| p.into_inner());
        if *stop.borrow() {
            return Err(fail("This turn has ended."));
        }
        let (w, target, mut lease, root, observed, actions) = {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if *stop.borrow() {
                return Err(fail("This turn has ended."));
            }
            let Some(target) = s.target.clone() else {
                if find {
                    return Ok(Some(data(json!({"roots":[],"totalMatches":0}))));
                }
                return Err(fail("Screen sharing has ended."));
            };
            if s.owner.as_deref().is_some_and(|v| v != key) {
                return Err(fail("Another Chat is using this shared desktop."));
            }
            if s.busy {
                return Err(fail("The shared desktop is still busy."));
            }
            if !find
                && (s.owner.as_deref() != Some(key)
                    || observe && q["root"].as_str() != s.root.as_deref()
                    || stored
                        && q["stateId"].as_str() != s.observed.as_ref().map(|o| o.id.as_str()))
            {
                return Err(fail(
                    "Shared-screen state is unavailable. Find the current shared screen and observe it again.",
                ));
            }
            if observe && q["mode"] == "semantic" {
                return Err(fail("A shared screen is visual-only. Use visual or fused observation; no accessibility identity has been established."));
            }
            if stored && tool != "act_ui" {
                return Err(fail(
                    "This shared screen has no semantic UI tree. Inspect its image and use pixel coordinates with act_ui.",
                ));
            }
            let actions = if stored {
                let prior = s
                    .observed
                    .as_ref()
                    .ok_or_else(|| fail("Observe the selected screen first."))?;
                if !prior.input {
                    return Err(fail("This shared screen is capture-only. Its input permission or coordinate mapping is unavailable."));
                }
                Some(shared_actions(q, prior.point)?)
            } else {
                None
            };
            let wire = s.wire.clone().ok_or_else(|| fail("Screen sharing has ended."))?;
            let root = s
                .root
                .get_or_insert_with(|| format!("@rshare-{}", Uuid::new_v4().simple()))
                .clone();
            s.owner = Some(key.into());
            s.last_owner = Some(key.into());
            s.busy = true;
            (
                wire,
                target,
                s.lease.clone(),
                root,
                s.observed.clone(),
                actions,
            )
        };
        let result = (|| {
            if lease.is_none() {
                let r = w.call("begin", json!({"turn":key}))?;
                if r["targetId"] != target {
                    return Err(fail("The selected monitor changed."));
                }
                lease = Some(
                    r["lease"]
                        .as_str()
                        .filter(|v| Uuid::parse_str(v).is_ok())
                        .ok_or_else(|| fail("Invalid shared-screen lease."))?
                        .into(),
                );
            }
            if *stop.borrow() {
                return Err(fail("The person stopped this turn."));
            }
            if find {
                let row = json!({"ref":root,"kind":"shared_screen","title":"Shared screen"});
                return Ok((Ok(data(json!({"roots":[row],"totalMatches":1}))), observed));
            }
            let (r, point) =
                if let (Some((actions, point)), Some(prior)) = (actions, observed.as_ref()) {
                    match w.call(
                        "act",
                        json!({"lease":lease,"observation":prior.wire_id,"actions":actions}),
                    ) {
                        Ok(reply) => (reply, point),
                        Err(error)
                            if error
                                .get_ref()
                                .is_some_and(|source| source.is::<HelperRefusal>()) =>
                        {
                            return Ok((Err(error), None));
                        }
                        Err(error) => return Err(error),
                    }
                } else {
                    (w.call("observe", json!({"lease":lease}))?, None)
                };
            let frame = &r["frame"];
            let width = frame["width"].as_u64().filter(|n| (1..=4096).contains(n));
            let height = frame["height"].as_u64().filter(|n| (1..=4096).contains(n));
            let image = &r["image"];
            let png = image["data"]
                .as_str()
                .filter(|s| s.len() <= 40 * 1024 * 1024)
                .ok_or_else(|| fail("Invalid shared-screen image."))?;
            let prefix = png.get(..32).and_then(|s| STANDARD.decode(s).ok());
            let valid = prefix.as_ref().is_some_and(|p| {
                p.len() == 24
                    && p.starts_with(b"\x89PNG\r\n\x1a\n")
                    && Some(u64::from(u32::from_be_bytes(p[16..20].try_into().unwrap()))) == width
                    && Some(u64::from(u32::from_be_bytes(p[20..24].try_into().unwrap()))) == height
            });
            if !valid
                || r["kind"] != "shared_screen"
                || r["targetId"] != target
                || image["mimeType"] != "image/png"
            {
                return Err(fail("The shared-screen response changed."));
            }
            let wire_id = r["observationId"]
                .as_str()
                .filter(|v| Uuid::parse_str(v).is_ok())
                .ok_or_else(|| fail("Invalid shared-screen observation."))?;
            let input = r["inputAvailable"].as_bool().unwrap_or(false);
            let id = format!("state-share-{}", Uuid::new_v4().simple());
            let detail = json!({
                "stateId": id,
                "root": root,
                "frame": frame,
                "kind": "shared_screen",
                "coordinateSpace": "shared-screen-image-pixels",
                "inputAvailable": input,
                "inputSent": r["inputSent"],
                "actionCount": r["actionCount"]
            });
            let introduction = if observe {
                "Shared-screen observation."
            } else {
                "Input sent; verify the result in this image."
            };
            let controls = if input {
                "Keyboard input affects the desktop's focused application."
            } else {
                "Capture only; input is unavailable."
            };
            let text = format!("{introduction} State {id}. Coordinates are relative to this {} × {} image. {controls}", frame["width"], frame["height"]);
            let shown = json!({
                "content": [
                    {"type": "text", "text": text},
                    {"type": "image", "mimeType": "image/png", "data": png}
                ],
                "structuredContent": detail,
                "isError": false
            });
            Ok((
                Ok(shown),
                Some(Observation {
                    id,
                    wire_id: wire_id.into(),
                    input,
                    point,
                }),
            ))
        })();
        let (answer, observation) = match result {
            Ok(v) => v,
            Err(e) => {
                self.stop_matching(&w)?;
                return Err(e);
            }
        };
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if *stop.borrow()
            || s.owner.as_deref() != Some(key)
            || !s.wire.as_ref().is_some_and(|v| Arc::ptr_eq(v, &w))
        {
            drop(s);
            self.stop_matching(&w)?;
            return Err(fail("The person stopped sharing."));
        }
        s.lease = lease;
        s.busy = false;
        s.observed = observation;
        answer.map(Some)
    }
}
fn shared_actions(q: &Value, mut point: Option<Point>) -> io::Result<(Vec<Value>, Option<Point>)> {
    if q.get("expect").is_some() {
        return Err(fail(
            "A visual-only screen cannot verify a semantic expect condition. Inspect the successor image to verify the outcome.",
        ));
    }
    let actions = q["actions"]
        .as_array()
        .filter(|v| (1..=20).contains(&v.len()))
        .ok_or_else(|| fail("Use 1 to 20 actions."))?;
    let coordinates = |v: &Value| {
        let pair = match v.as_array().map(Vec::as_slice) {
            Some([x, y]) => (x, y),
            _ => (&v["x"], &v["y"]),
        };
        pair.0
            .as_f64()
            .zip(pair.1.as_f64())
            .ok_or_else(|| fail("A shared-screen action needs image coordinates."))
    };
    let mut out = Vec::with_capacity(actions.len());
    for item in actions {
        if item.get("ref").is_some() || matches!(item["action"].as_str(), Some("press" | "setText"))
        {
            return Err(fail(
                "Shared-screen actions require pixel coordinates, not accessibility refs.",
            ));
        }
        let action = match item["action"].as_str() {
            Some(kind @ ("click" | "moveMouse")) => {
                let (x, y) = coordinates(item)?;
                point = Some((x, y));
                let mut action = json!({"action":kind,"x":x,"y":y});
                if kind == "click" {
                    if let Some(button) = item.get("button") {
                        if !matches!(button.as_str(), Some("left" | "middle" | "right")) {
                            return Err(fail("Unknown mouse button."));
                        }
                        action["button"] = button.clone();
                    }
                    if let Some(count) = item.get("clickCount") {
                        if !count.as_u64().is_some_and(|n| (1..=3).contains(&n)) {
                            return Err(fail("Invalid click count."));
                        }
                        action["count"] = count.clone();
                    }
                }
                action
            }
            Some("scroll") => {
                let (x, y) = point.ok_or_else(|| {
                    fail("Move or click at the intended location before scrolling a shared screen.")
                })?;
                let delta = |name| -> io::Result<f64> {
                    item.get(name).map_or(Ok(0.0), |v| {
                        v.as_f64().ok_or_else(|| fail("Invalid scroll distance."))
                    })
                };
                json!({"action":"scroll","x":x,"y":y,"scrollX":delta("scrollX")?,"scrollY":delta("scrollY")?})
            }
            Some("drag") => {
                let path = item["path"]
                    .as_array()
                    .filter(|path| (2..=128).contains(&path.len()))
                    .ok_or_else(|| fail("Supply a shared-screen drag path."))?;
                let path = path
                    .iter()
                    .map(|item| {
                        let (x, y) = coordinates(item)?;
                        point = Some((x, y));
                        Ok(json!({"x":x,"y":y}))
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                json!({"action":"drag","path":path})
            }
            Some("typeText") => {
                let text = item["text"]
                    .as_str()
                    .filter(|s| s.len() <= 32_768)
                    .ok_or_else(|| fail("Text exceeds the action limit."))?;
                json!({"action":"typeText","text":text})
            }
            Some("keypress") => {
                let keys = item["keys"]
                    .as_array()
                    .filter(|keys| {
                        (1..=12).contains(&keys.len()) && keys.iter().all(Value::is_string)
                    })
                    .ok_or_else(|| fail("Invalid key sequence."))?;
                json!({"action":"keypress","keys":keys})
            }
            _ => return Err(fail("Unsupported shared-screen action.")),
        };
        out.push(action);
    }
    if serde_json::to_vec(&out)?.len() > 64_000 {
        return Err(fail("Desktop input exceeds the operation limit."));
    }
    Ok((out, point))
}
