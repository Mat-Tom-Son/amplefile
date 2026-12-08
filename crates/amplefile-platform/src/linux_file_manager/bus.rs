use super::{FILE_REVEAL_BUS, OpenTarget};
use crate::MAX_OPEN_WINDOWS;
use percent_encoding::percent_decode_str;
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, fdo::DBusProxy},
    fdo,
};
struct FileManager {
    open: Arc<dyn Fn(Vec<OpenTarget>) + Send + Sync>,
    seen: Mutex<VecDeque<Instant>>,
}
fn path(uri: &str) -> Option<PathBuf> {
    if uri.len() > 4096
        || uri
            .get(..7)
            .is_none_or(|v| !v.eq_ignore_ascii_case("file://"))
        || uri
            .chars()
            .any(|c| c.is_control() || matches!(c, '?' | '#'))
    {
        return None;
    }
    let after = &uri[7..];
    let (host, tail) = after.split_once('/')?;
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let b = tail.as_bytes();
    if b.iter().enumerate().any(|(n, &v)| {
        v == b'%'
            && (n + 2 >= b.len() || !b[n + 1].is_ascii_hexdigit() || !b[n + 2].is_ascii_hexdigit())
    }) {
        return None;
    }
    let decoded = percent_decode_str(tail).decode_utf8().ok()?;
    if decoded.contains('\0') || decoded.len() + 1 > 4096 {
        return None;
    }
    Some(PathBuf::from(format!("/{decoded}")))
}
impl FileManager {
    fn dispatch(&self, uris: Vec<String>, reveal: bool) -> fdo::Result<()> {
        let mut recent = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        recent.retain(|t| now.duration_since(*t) < Duration::from_secs(10));
        if recent.len() >= 10 {
            return Err(fdo::Error::LimitsExceeded(
                "Too many File Manager requests. Try again in a few seconds.".into(),
            ));
        }
        recent.push_back(now);
        drop(recent);
        let mut folders = HashSet::new();
        let targets: Vec<_> = uris
            .iter()
            .take(64)
            .filter_map(|uri| path(uri))
            .filter_map(|path| OpenTarget::resolve(&path, reveal))
            .filter(|target| folders.insert(target.folder.clone()))
            .take(MAX_OPEN_WINDOWS)
            .collect();
        if !targets.is_empty() {
            (self.open)(targets);
        }
        Ok(())
    }
}
#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl FileManager {
    fn show_folders(&self, uris: Vec<String>, startup_id: &str) -> fdo::Result<()> {
        let _ = startup_id;
        self.dispatch(uris, false)
    }
    fn show_items(&self, uris: Vec<String>, startup_id: &str) -> fdo::Result<()> {
        let _ = startup_id;
        self.dispatch(uris, true)
    }
    fn show_item_properties(&self, uris: Vec<String>, startup_id: &str) -> fdo::Result<()> {
        let _ = startup_id;
        self.dispatch(uris, true)
    }
}
pub(super) fn start(open: Arc<dyn Fn(Vec<OpenTarget>) + Send + Sync>) -> zbus::Result<Connection> {
    let conn = Connection::session()?;
    conn.object_server().at(
        "/org/freedesktop/FileManager1",
        FileManager {
            open,
            seen: Mutex::default(),
        },
    )?;
    conn.request_name(FILE_REVEAL_BUS)?;
    Ok(conn)
}
pub(super) fn owns_name(c: &Connection) -> bool {
    DBusProxy::new(c)
        .and_then(|p| Ok(p.get_name_owner(FILE_REVEAL_BUS.try_into()?)?))
        .ok()
        .is_some_and(|n| c.unique_name().is_some_and(|v| v.as_str() == n.as_str()))
}
pub(super) fn reload() -> zbus::Result<()> {
    Ok(DBusProxy::new(&Connection::session()?)?.reload_config()?)
}
