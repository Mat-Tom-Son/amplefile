//! XDG FileChooser backend. Only the frontend portal may present requests.
//! Each dialog has a request path and a single reply channel. The caller
//! writes its chosen files; selecting destinations here changes no file.
use super::{PICKER_BUS, problem};
use async_channel::{Receiver, Sender};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use zbus::{
    Connection, fdo,
    message::Header,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};
pub type Filter = (String, Vec<(u32, String)>);
pub type Choice = (String, String, Vec<(String, String)>, String);
type Options = HashMap<String, OwnedValue>;
type Reply = (u32, Options);
const FRONT: &str = "org.freedesktop.portal.Desktop";
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Open,
    Save,
    SaveFiles,
}
#[derive(Clone)]
pub struct Request {
    pub id: String,
    pub title: String,
    pub accept_label: String,
    pub parent_window: String,
    pub modal: bool,
    pub mode: Mode,
    pub directory: bool,
    pub multiple: bool,
    pub folder: PathBuf,
    pub name: String,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub choices: Vec<Choice>,
    pub files: Vec<String>,
    reply: Sender<Outcome>,
}
#[derive(Default)]
pub struct Selection {
    pub folder: PathBuf,
    pub names: Vec<String>,
    pub paths: Vec<PathBuf>,
    pub save_name: String,
    pub filter: usize,
    pub choices: Vec<(String, String)>,
}
enum Outcome {
    Selected {
        paths: Vec<PathBuf>,
        filter: usize,
        choices: Vec<(String, String)>,
    },
    Cancelled,
    Failed,
}
pub enum Event {
    Open(Arc<Request>),
    Close(String),
}
fn option<T: TryFrom<OwnedValue>>(options: &Options, key: &str) -> Option<T> {
    options.get(key)?.try_clone().ok()?.try_into().ok()
}
fn bytes_path(bytes: Vec<u8>) -> Option<PathBuf> {
    let b = bytes.strip_suffix(&[0]).unwrap_or(&bytes);
    if b.len() > 4096 || b.contains(&0) {
        return None;
    }
    let p = PathBuf::from(std::ffi::OsString::from_vec(b.to_owned()));
    p.is_absolute().then_some(p)
}
fn leaf(s: &str) -> crate::PlatformResult<&str> {
    if s.is_empty() || matches!(s, "." | "..") || s.contains(['\0', '/']) || s.len() > 255 {
        return Err(problem("Enter a file name without a slash.").into());
    }
    Ok(s)
}
fn owned<T: Into<Value<'static>>>(v: T) -> crate::PlatformResult<OwnedValue> {
    OwnedValue::try_from(v.into())
        .map_err(problem)
        .map_err(Into::into)
}
fn mime_parents() -> &'static HashMap<String, Vec<String>> {
    static PARENTS: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
    PARENTS.get_or_init(|| {
        let mut roots: Vec<_> = env::split_paths(
            &env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
        )
        .collect();
        let local = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/share")));
        roots.extend(local);
        let mut parents = HashMap::<String, Vec<String>>::new();
        for root in roots {
            if let Ok(database) = fs::read_to_string(root.join("mime/subclasses")) {
                for line in database.lines() {
                    let mut words = line.split_whitespace();
                    if let (Some(kind), Some(parent)) = (words.next(), words.next()) {
                        parents.entry(kind.into()).or_default().push(parent.into());
                    }
                }
            }
        }
        parents
    })
}

fn matches_mime(kind: &str, pattern: &str) -> bool {
    if kind == pattern {
        return true;
    }
    if let Some(group) = pattern.strip_suffix("/*") {
        return kind
            .split_once('/')
            .is_some_and(|(prefix, _)| group == prefix);
    }
    let mut pending = vec![kind];
    let mut checked = HashSet::new();
    while let Some(subtype) = pending.pop() {
        if subtype == pattern {
            return true;
        }
        if checked.insert(subtype)
            && let Some(parents) = mime_parents().get(subtype)
        {
            pending.extend(parents.iter().map(String::as_str));
        }
    }
    false
}

impl Request {
    pub fn cancel(&self) {
        let _ = self.reply.try_send(Outcome::Cancelled);
    }
    pub fn fail(&self) {
        let _ = self.reply.try_send(Outcome::Failed);
    }
    pub fn matches(&self, name: &str, filter: usize) -> bool {
        let Some((_, rules)) = self.filters.get(filter) else {
            return true;
        };
        rules.is_empty()
            || rules.iter().any(|(kind, p)| match kind {
                0 => glob::Pattern::new(p).is_ok_and(|r| r.matches(name)),
                1 => {
                    let m = mime_guess::from_path(name).first_or_octet_stream();
                    matches_mime(m.essence_str(), p)
                }
                _ => false,
            })
    }
    pub fn save_target(&self, folder: &Path, name: &str) -> crate::PlatformResult<PathBuf> {
        let target = folder.join(leaf(name)?);
        if target.is_dir() {
            return Err(problem("A folder already has that name.").into());
        }
        if fs::symlink_metadata(&target).is_ok() && !target.is_file() {
            return Err(problem("Choose a regular file or a new name.").into());
        }
        Ok(target)
    }

    fn paths(&self, s: &Selection) -> crate::PlatformResult<Vec<PathBuf>> {
        if matches!(self.mode, Mode::Open) && !self.directory && !s.paths.is_empty() {
            if (!self.multiple && s.paths.len() > 1) || s.paths.len() > 4096 {
                return Err(problem("Choose one item.").into());
            }
            let mut selected = Vec::with_capacity(s.paths.len());
            for p in &s.paths {
                if !p.is_absolute() || !p.is_file() {
                    return Err(
                        problem("The selection has changed. Choose an existing item.").into(),
                    );
                }
                selected.push(p.clone());
            }
            return Ok(selected);
        }
        let folder = &s.folder;
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(problem("Choose an existing folder.").into());
        }
        if matches!(self.mode, Mode::Save) {
            return Ok(vec![self.save_target(folder, &s.save_name)?]);
        }
        if (!self.multiple && s.names.len() > 1) || s.names.len() > 4096 {
            return Err(problem("Choose one item.").into());
        }
        let mut selected = vec![];
        for n in &s.names {
            let p = folder.join(leaf(n)?);
            if if self.directory {
                !p.is_dir()
            } else {
                !p.is_file()
            } {
                return Err(problem("The selection has changed. Choose an existing item.").into());
            }
            selected.push(p);
        }
        if selected.is_empty() && self.directory {
            selected.push(folder.clone());
        }
        if selected.is_empty() {
            return Err(problem("The selection has changed. Choose an existing item.").into());
        }
        if !matches!(self.mode, Mode::SaveFiles) {
            return Ok(selected);
        }
        let mut result = vec![];
        let mut used = HashSet::new();
        for name in &self.files {
            let n = Path::new(leaf(name)?);
            let stem = n.file_stem().unwrap_or_default().to_string_lossy();
            let suffix = n
                .extension()
                .map(|v| format!(".{}", v.to_string_lossy()))
                .unwrap_or_default();
            let mut dest = selected[0].join(n);
            let mut i = 0;
            while fs::symlink_metadata(&dest).is_ok() || used.contains(&dest) {
                i += 1;
                if i > 10000 {
                    return Err(problem("Choose a different destination folder.").into());
                }
                dest = selected[0].join(format!("{stem} ({i}){suffix}"));
            }
            used.insert(dest.clone());
            result.push(dest);
        }
        Ok(result)
    }
    pub fn accept(&self, s: Selection) -> crate::PlatformResult<()> {
        let paths = self.paths(&s)?;
        self.reply
            .try_send(Outcome::Selected {
                paths,
                filter: s.filter,
                choices: s.choices,
            })
            .map_err(|_| problem("The file request has ended."))
            .map_err(Into::into)
    }
}
struct Backend {
    events: Sender<Event>,
}
struct Pending {
    sender: String,
    reply: Sender<Outcome>,
}
#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Pending {
    fn close(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        if header.sender().map(|s| s.as_str()) != Some(self.sender.as_str()) {
            return Err(fdo::Error::AccessDenied(
                "This request belongs to the desktop portal.".into(),
            ));
        }
        let _ = self.reply.try_send(Outcome::Cancelled);
        Ok(())
    }
}
impl Backend {
    #[allow(clippy::too_many_arguments)]
    async fn choose(
        &self,
        mode: Mode,
        conn: &Connection,
        header: Header<'_>,
        id: OwnedObjectPath,
        parent: &str,
        title: &str,
        options: Options,
    ) -> fdo::Result<Reply> {
        use futures_lite::StreamExt;
        let dbus = fdo::DBusProxy::new(conn).await?;
        let sender = header
            .sender()
            .ok_or_else(|| fdo::Error::AccessDenied("Missing sender.".into()))?
            .to_owned();
        let mut owners = dbus
            .receive_name_owner_changed_with_args(&[(0, FRONT)])
            .await?;
        if dbus
            .get_name_owner(
                FRONT
                    .try_into()
                    .expect("FRONT is the static well-known XDG Desktop Portal bus name"),
            )
            .await?
            .as_str()
            != sender.as_str()
        {
            return Err(fdo::Error::AccessDenied("Use the desktop portal.".into()));
        }
        if !id.starts_with("/org/freedesktop/portal/desktop/request/") || id.len() > 1024 {
            return Err(fdo::Error::InvalidArgs("Invalid request path.".into()));
        }
        let (tx, rx) = async_channel::bounded(1);
        if !conn
            .object_server()
            .at(
                id.clone(),
                Pending {
                    sender: sender.to_string(),
                    reply: tx.clone(),
                },
            )
            .await?
        {
            return Err(fdo::Error::InvalidArgs("Duplicate file request.".into()));
        }
        let current = (mode == Mode::Save)
            .then(|| option::<Vec<u8>>(&options, "current_file").and_then(bytes_path))
            .flatten();
        let folder = current
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_owned))
            .or_else(|| option(&options, "current_folder").and_then(bytes_path))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| "/".into())
            });
        let name = option(&options, "current_name")
            .or_else(|| current.as_ref()?.file_name()?.to_str().map(str::to_owned))
            .unwrap_or_default();
        let mut filters = option::<Vec<Filter>>(&options, "filters").unwrap_or_default();
        filters.truncate(128);
        let filter = option::<Filter>(&options, "current_filter").map_or(0, |current| {
            filters
                .iter()
                .position(|filter| filter == &current)
                .unwrap_or_else(|| {
                    let index = filters.len();
                    filters.push(current);
                    index
                })
        });
        let mut choices = option::<Vec<Choice>>(&options, "choices").unwrap_or_default();
        choices.truncate(128);
        let files = option::<Vec<Vec<u8>>>(&options, "files")
            .unwrap_or_default()
            .into_iter()
            .take(4096)
            .map(|b| String::from_utf8_lossy(b.strip_suffix(&[0]).unwrap_or(&b)).into_owned())
            .collect();
        let directory = mode == Mode::SaveFiles
            || (mode == Mode::Open && option(&options, "directory").unwrap_or(false));
        let multiple = matches!(mode, Mode::Open) && option(&options, "multiple").unwrap_or(false);
        let accept_label = option::<String>(&options, "accept_label")
            .map(|s| s.replace('_', ""))
            .unwrap_or_else(|| {
                match mode {
                    Mode::Open if directory => "Select Folder",
                    Mode::Open => "Open",
                    Mode::Save | Mode::SaveFiles => "Save",
                }
                .into()
            });
        let r = Request {
            id: id.to_string(),
            title: if title.is_empty() {
                "AmpleFile".into()
            } else {
                format!(
                    "{} — AmpleFile",
                    title.chars().take(180).collect::<String>()
                )
            },
            accept_label,
            parent_window: parent.chars().take(256).collect(),
            mode,
            modal: option(&options, "modal").unwrap_or(true),
            directory,
            multiple,
            folder,
            name,
            filters,
            filter,
            choices,
            files,
            reply: tx,
        };
        let r = Arc::new(r);
        let result = if self.events.try_send(Event::Open(r.clone())).is_ok() {
            futures_lite::future::race(
                async { rx.recv().await.unwrap_or(Outcome::Failed) },
                async {
                    let _ = owners.next().await;
                    Outcome::Cancelled
                },
            )
            .await
        } else {
            Outcome::Failed
        };
        let _ = conn.object_server().remove::<Pending, _>(id.clone()).await;
        let _ = self.events.try_send(Event::Close(id.to_string()));
        let (paths, filter, choices) = match result {
            Outcome::Selected {
                paths,
                filter,
                choices,
            } => (paths, filter, choices),
            Outcome::Cancelled => return Ok((1, Options::new())),
            Outcome::Failed => return Ok((2, Options::new())),
        };
        let mut out = Options::new();
        let uris = paths
            .iter()
            .map(|p| {
                url::Url::from_file_path(p)
                    .map(String::from)
                    .map_err(|_| fdo::Error::Failed("Invalid selected path.".into()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        out.insert(
            "uris".into(),
            owned(uris).map_err(|e| fdo::Error::Failed(e.to_string()))?,
        );
        if let Some(f) = r.filters.get(filter) {
            out.insert(
                "current_filter".into(),
                owned(f.clone()).map_err(|e| fdo::Error::Failed(e.to_string()))?,
            );
        }
        if !r.choices.is_empty() {
            out.insert(
                "choices".into(),
                owned(choices).map_err(|e| fdo::Error::Failed(e.to_string()))?,
            );
        }
        Ok((0, out))
    }
}
#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Backend {
    #[zbus(property)]
    fn version(&self) -> u32 {
        4
    }
    #[allow(clippy::too_many_arguments)]
    async fn open_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        parent_window: &str,
        title: &str,
        options: Options,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<Reply> {
        self.choose(
            Mode::Open,
            conn,
            header,
            handle,
            parent_window,
            title,
            options,
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    async fn save_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        parent_window: &str,
        title: &str,
        options: Options,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<Reply> {
        self.choose(
            Mode::Save,
            conn,
            header,
            handle,
            parent_window,
            title,
            options,
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    async fn save_files(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        parent_window: &str,
        title: &str,
        options: Options,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<Reply> {
        self.choose(
            Mode::SaveFiles,
            conn,
            header,
            handle,
            parent_window,
            title,
            options,
        )
        .await
    }
}
pub fn start() -> crate::PlatformResult<(zbus::blocking::Connection, Receiver<Event>)> {
    let (events, rx) = async_channel::bounded(64);
    let c = zbus::blocking::connection::Builder::session()
        .map_err(problem)?
        .name(PICKER_BUS)
        .map_err(problem)?
        .serve_at("/org/freedesktop/portal/desktop", Backend { events })
        .map_err(problem)?
        .build()
        .map_err(problem)?;
    Ok((c, rx))
}
