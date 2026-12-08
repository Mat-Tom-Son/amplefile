//! The window alone starts the portal chooser. Only a live turn that owns the
//! current lease can consume the selected monitor or its latest observation.
use crate::transport::Transport;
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
    lease: Option<String>,
    root: Option<String>,
    observed: Option<(String, String, bool)>,
    busy: bool,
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

    pub fn summary(&self) -> Value {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if s.wire.as_ref().is_some_and(|p| !p.alive()) {
            *s = State::default();
        }
        let active = s.target.is_some();
        let requesting = !active && s.wire.is_some();
        json!({"state":if active{"active"}else if requesting{"requesting"}else{"idle"},"capture":active,"pointer":active&&s.devices&2!=0,"keyboard":active&&s.devices&1!=0,"controlInUse":s.owner.is_some(),"checkedAt":chrono::Utc::now().to_rfc3339(),"detail":if active{"Sharing the selected screen."}else if requesting{"Choose a screen in the desktop sharing dialog."}else{"Desktop sharing is off."}})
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
    pub fn release(&self, key: &str, cancel: bool) {
        let (wire, lease, must_stop) = {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if s.owner.as_deref() != Some(key) {
                return;
            }
            let Some(w) = s.wire.clone() else {
                return;
            };
            let must_stop = cancel || s.busy || s.lease.is_none();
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
        let (w, target, mut lease, root, observed) = {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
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
                    || stored && q["stateId"].as_str() != s.observed.as_ref().map(|o| o.0.as_str()))
            {
                return Err(fail(
                    "This shared-screen reference has expired or belongs to another Chat.",
                ));
            }
            if observe && q["mode"] == "semantic" {
                return Err(fail("The shared screen has a visual image. Choose a window for its accessibility outline."));
            }
            if stored && tool != "act_ui" {
                return Err(fail(
                    "The shared screen supports visual observation and coordinate input.",
                ));
            }
            let root = s
                .root
                .get_or_insert_with(|| format!("@rshare-{}", Uuid::new_v4().simple()))
                .clone();
            s.owner = Some(key.into());
            s.busy = true;
            (
                s.wire.clone().unwrap(),
                target,
                s.lease.clone(),
                root,
                s.observed.clone(),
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
                return Ok((data(json!({"roots":[row],"totalMatches":1})), observed));
            }
            let r = if observe {
                w.call("observe", json!({"lease":lease}))?
            } else {
                let (_, prior, input) = observed
                    .as_ref()
                    .ok_or_else(|| fail("Observe the selected screen first."))?;
                if !input {
                    return Err(fail("Only capture was granted for this screen."));
                }
                let actions = shared_actions(q)?;
                w.call(
                    "act",
                    json!({"lease":lease,"observation":prior,"actions":actions}),
                )?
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
            let mut shown = data(
                json!({"stateId":id,"root":root,"frame":frame,"kind":"shared_screen","inputAvailable":input,"inputSent":r["inputSent"],"actionCount":r["actionCount"]}),
            );
            shown["content"]
                .as_array_mut()
                .unwrap()
                .push(json!({"type":"image","mimeType":"image/png","data":png}));
            Ok((shown, Some((id, wire_id.into(), input))))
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
        Ok(Some(answer))
    }
}
fn shared_actions(q: &Value) -> io::Result<Vec<Value>> {
    if q.get("expect").is_some() {
        return Err(fail(
            "Use the successor image to check shared-screen input.",
        ));
    }
    let actions = q["actions"]
        .as_array()
        .filter(|v| (1..=20).contains(&v.len()))
        .ok_or_else(|| fail("Supply 1 to 20 shared-screen actions."))?;
    let mut out = Vec::new();
    let mut point = None;
    for item in actions {
        let mut action = item.clone();
        if action.get("ref").is_some() {
            return Err(fail("A shared-screen action needs image coordinates."));
        }
        match action["action"].as_str() {
            Some("click" | "moveMouse") => {
                point = Some((action["x"].clone(), action["y"].clone()));
                if let Some(count) = action.as_object_mut().and_then(|v| v.remove("clickCount")) {
                    action["count"] = count;
                }
            }
            Some("scroll") => {
                if action.get("x").is_none() {
                    let (x, y) = point
                        .as_ref()
                        .ok_or_else(|| fail("Choose a point before scrolling."))?;
                    action["x"] = x.clone();
                    action["y"] = y.clone();
                }
            }
            Some("drag") => {
                point = action["path"]
                    .as_array()
                    .and_then(|v| v.last())
                    .map(|v| (v["x"].clone(), v["y"].clone()));
            }
            Some("typeText" | "keypress") => {}
            _ => return Err(fail("This shared-screen action is unavailable.")),
        }
        out.push(action);
    }
    Ok(out)
}
