//! Archives are decoded into an exclusive directory on the destination volume.
//! Only a complete, rechecked selection can enter the shared placement path.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    sync::{Arc, Mutex},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const RESERVE: u64 = 256 * 1024 * 1024;
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FileOperationStatus {
    pub stage: String,
    pub items_done: u64,
    pub bytes_done: u64,
    pub total_items: Option<u64>,
    pub total_bytes: Option<u64>,
    pub current: Option<String>,
    pub stopping: bool,
}
#[derive(Clone, Default)]
pub struct FileOperation(Arc<Mutex<FileOperationStatus>>);
impl FileOperation {
    pub fn status(&self) -> FileOperationStatus {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    pub fn stop(&self) -> bool {
        let mut s = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.stage == "finishing" {
            return false;
        }
        s.stopping = true;
        true
    }
    pub(crate) fn update(&self, f: impl FnOnce(&mut FileOperationStatus)) -> crate::CoreResult<()> {
        let mut s = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.stopping {
            return Err(crate::CoreError::with_kind(
                io::ErrorKind::Interrupted,
                "File operation stopped.",
            ));
        }
        f(&mut s);
        Ok(())
    }
    pub(super) fn finish_completed_items(&self, done: usize) {
        let mut status = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        status.stage = "finishing".into();
        status.items_done = done as u64;
        status.stopping = false;
    }
    pub fn begin_removing_item(&self, done: usize, total: usize, name: &str) -> bool {
        self.update(|s| {
            s.stage = "removing".into();
            s.items_done = done as u64;
            s.total_items = Some(total as u64);
            s.current = Some(name.into());
        })
        .is_ok()
    }
    pub(crate) fn current(&self, name: &str) -> crate::CoreResult<()> {
        self.update(|s| s.current = Some(name.into()))
    }
    fn item(&self) -> crate::CoreResult<()> {
        self.update(|s| s.items_done += 1)
    }
    pub(crate) fn bytes(&self, num: u64) -> crate::CoreResult<()> {
        self.update(|s| s.bytes_done = s.bytes_done.saturating_add(num))
    }
}
fn reserve(dir: &OwnedFd, size: u64) -> crate::CoreResult<()> {
    let v = fs::fstatvfs(dir)?;
    let free = (v.f_bavail as u128) * (v.f_frsize as u128);
    if free < (RESERVE as u128) + (size as u128) {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::StorageFull,
            "There is not enough free space to finish this archive.",
        ));
    }
    Ok(())
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveReview {
    pub token: String,
    pub name: String,
    pub conflicts: Vec<TransferConflict>,
}
impl ArchiveReview {
    /// A Skip decision can finish immediately after the read-only review.
    pub fn skipped(
        &self,
        path: &Path,
        token: &str,
        policy: &ConflictPolicy,
    ) -> crate::CoreResult<Option<Value>> {
        if self.token != token {
            return Err(invalid("The archive or its destination changed. Review it again.").into());
        }
        if self.conflicts.is_empty()
            || policy.items.get(path_text(path)?).copied().or(policy.apply)
                != Some(ConflictChoice::Skip)
        {
            return Ok(None);
        }
        let skipped = path
            .parent()
            .ok_or_else(|| invalid("Choose an archive."))?
            .join(&self.name);
        Ok(Some(json!({
            "path": null,
            "mode": "extract",
            "written": [],
            "restorePoints": [],
            "merged": [],
            "replaced": [],
            "skipped": [
                {
                    "path": skipped,
                    "reason": "chosen"
                }
            ],
            "cancelled": false,
            "partial": false
        })))
    }
}
struct Witness {
    written: PathBuf,
    whole: bool,
    owner: Option<String>,
    path: PathBuf,
    pin: Pin,
    parent: (u64, u64),
}
impl Witness {
    fn new(ep: &Endpoint, written: &Path, whole: bool) -> crate::CoreResult<Self> {
        ep.check()?;
        Ok(Self {
            written: written.to_owned(),
            whole,
            owner: ep.scope.as_ref().map(|s| s.id.clone()),
            path: ep.path.clone(),
            pin: Pin::get(&ep.dir, &ep.name)?,
            parent: dir_pin(&ep.dir)?,
        })
    }
    fn check(&self, state: &Path, r: &Registry) -> crate::CoreResult<()> {
        let ep = Endpoint::new(state, r, &self.written, self.whole)?;
        ep.check()?;
        if ep.path != self.path || ep.scope.as_ref().map(|s| &s.id) != self.owner.as_ref() {
            return Err(
                invalid("The selected location changed during the archive operation.").into(),
            );
        }
        check_dir(&ep.dir, self.parent)?;
        self.pin.same_entry(&ep.dir, &ep.name)
    }
}
mod work;
pub(super) use work::archive_stage;
pub use work::recover_archive_work;

struct Destination {
    name: String,
    pin: Option<Pin>,
    tree: Option<Vec<u8>>,
}
impl Destination {
    fn read(dir: &OwnedFd, n: &str) -> crate::CoreResult<Self> {
        let key = name(n)?;
        let pin = child_pin(dir, &key)?;
        let tree = if pin.is_some_and(|v| v.kind() == "folder") {
            Some(fingerprint(dir, &key)?)
        } else {
            None
        };
        Ok(Self {
            name: n.into(),
            pin,
            tree,
        })
    }
    fn verify(&self, dir: &OwnedFd) -> crate::CoreResult<()> {
        let now = Self::read(dir, &self.name)?;
        if self.pin != now.pin || self.tree != now.tree {
            return Err(
                invalid("The existing archive destination changed. Review it again.").into(),
            );
        }
        Ok(())
    }
}
pub struct PreparedArchive {
    stage: Stage,
    base: PathBuf,
    proposed: PathBuf,
    inputs: Vec<Witness>,
    held: Option<Destination>,
    stamp: Vec<u8>,
    policy: ConflictPolicy,
    mode: &'static str,
    skipped: Vec<Value>,
    op: FileOperation,
    links: Vec<PathBuf>,
}
impl PreparedArchive {
    fn review(&self, state: &Path) -> crate::CoreResult<TransferReview> {
        let reg = Registry::load(state)?;
        for w in &self.inputs {
            w.check(state, &reg)?
        }
        let parent = crate::portable::root_dir_no_link(&self.base)?;
        if dir_pin(&parent)? != dir_pin(&self.stage.parent)?
            || dir_pin(&child_dir(&parent, &self.stage.name)?)? != dir_pin(&self.stage.dir)?
        {
            return Err(invalid("The archive destination changed.").into());
        }
        if let Some(held) = &self.held {
            held.verify(&parent)?
        }
        review_transfer(
            state,
            std::slice::from_ref(&self.proposed),
            &self.base,
            true,
        )
    }
    pub fn settled_folders(&self, state: &Path) -> crate::CoreResult<Vec<String>> {
        let reg = Registry::load(state)?;
        let review = self.review(state)?;
        let (plan, _) = plan_transfer(state, &reg, &review, &self.policy)?;
        Ok(plan
            .units
            .iter()
            .filter(|u| u.existing.is_some())
            .filter_map(|u| reg.context(u.target.parent()?).map(|f| f.id.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    }
    pub fn publish(
        mut self,
        state: &Path,
        receipt: &str,
        dispose: impl FnMut(&Path, u64, u64) -> io::Result<String>,
    ) -> crate::CoreResult<Value> {
        let mut review = self.review(state)?;
        let staged = crate::portable::root_dir_no_link(
            self.proposed
                .parent()
                .ok_or_else(|| invalid("Missing archive staging folder."))?,
        )?;
        let base = self
            .proposed
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(|| invalid("Invalid archive staging filename."))?;
        if fingerprint(&staged, &name(base)?)? != self.stamp {
            return Err(invalid("The generated archive content changed before placement.").into());
        }
        if !self.links.is_empty() {
            let reg = Registry::load(state)?;
            let (plan, _) = plan_transfer(state, &reg, &review, &self.policy)?;
            if !plan.merged.is_empty() {
                for link in &self.links {
                    if let Some(unit) = plan.units.iter().find(|u| link.starts_with(&u.source))
                        && (unit.source == *link || !safe_link(&unit.source, link)?)
                    {
                        std::fs::remove_file(link)?;
                        self.skipped.push(
                            json!({"path":link.strip_prefix(&self.proposed).ok(),"reason":"link"}),
                        );
                    }
                }
                review = self.review(state)?;
            }
        }
        self.op.update(|s| s.stage = "finishing".into())?;
        let mut applied = execute(
            state,
            &review,
            &self.policy,
            receipt,
            Some(self.mode),
            None,
            dispose,
        )?;
        let display = if applied.merged.is_empty() {
            applied.written.first().cloned()
        } else {
            Some(self.base.join(base))
        };
        for skip in &mut applied.skipped {
            if let Some(p) = skip["path"].as_str().map(PathBuf::from)
                && let Ok(rel) = p.strip_prefix(&self.proposed)
            {
                skip["path"] = json!(
                    self.proposed
                        .file_name()
                        .map(PathBuf::from)
                        .unwrap_or_default()
                        .join(rel)
                );
            }
        }
        applied.skipped.extend(self.skipped);
        let mut result = json!(applied);
        result["moves"] = json!([]);
        result["copies"] = json!([]);
        result["path"] = json!(display);
        result["cancelled"] = json!(false);
        Ok(result)
    }
}
fn create_output(dir: &OwnedFd, name: &str) -> crate::CoreResult<File> {
    Ok(File::from(fs::openat(
        dir,
        name,
        OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?))
}
fn stream(
    input: &mut impl Read,
    output: &mut impl Write,
    op: &FileOperation,
    dir: &OwnedFd,
    max: u64,
) -> crate::CoreResult<u64> {
    let mut total = 0u64;
    let mut next = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        op.update(|_| {})?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        };
        total = total
            .checked_add(n as u64)
            .ok_or_else(|| invalid("Archive entry too large."))?;
        if total > max {
            return Err(invalid("An archive entry exceeded its recorded size.").into());
        }
        if total >= next {
            reserve(dir, n as u64)?;
            next = total + 4 * 1024 * 1024
        }
        output.write_all(&buf[..n])?;
        op.bytes(n as u64)?;
    }
    Ok(total)
}
type VisitArchiveEntry<'a> = dyn FnMut(&OwnedFd, &CStr, &str, Pin) -> io::Result<()> + 'a;

fn walk_archive(
    dir: &OwnedFd,
    key: &CStr,
    entry: &str,
    pin: Pin,
    op: &FileOperation,
    visit: &mut VisitArchiveEntry<'_>,
) -> crate::CoreResult<()> {
    if !matches!(pin.kind(), "folder" | "file" | "link") {
        return Ok(());
    }
    op.current(entry)?;
    if extract::parts(entry)?.as_deref() != Some(Path::new(entry)) {
        return Err(invalid("The selected item has a path that cannot be extracted.").into());
    }
    visit(dir, key, entry, pin)?;
    if pin.kind() == "folder" {
        let child = directory(dir, key)?;
        if Pin::from(&fs::fstat(&child)?) != pin {
            return Err(invalid("A selected folder changed during compression.").into());
        }
        for item in fs::Dir::read_from(&child)? {
            op.update(|_| {})?;
            let item = item?;
            let key = item.file_name();
            let leaf = key.to_str().map_err(io::Error::other)?;
            if !matches!(leaf, "." | ".." | ".DS_Store")
                && !path_reserved(Path::new(leaf))
                && !leaf
                    .strip_prefix(".amplefile-copy-")
                    .is_some_and(|v| uuid::Uuid::parse_str(v).is_ok())
            {
                walk_archive(
                    &child,
                    key,
                    &format!("{entry}/{leaf}"),
                    Pin::get(&child, key)?,
                    op,
                    visit,
                )?;
            }
        }
    }
    pin.same_entry(dir, key)
}

fn write_zip_entry(
    zip: &mut ZipWriter<io::BufWriter<File>>,
    parent: &OwnedFd,
    key: &CStr,
    entry: &str,
    pin: Pin,
    op: &FileOperation,
) -> crate::CoreResult<()> {
    use chrono::{Datelike, Timelike};
    #[allow(clippy::useless_conversion)] // RawMode is u16 on Darwin and u32 on Linux.
    let mut opt = SimpleFileOptions::default()
        .unix_permissions(u32::from(pin.mode & 0o777))
        .large_file(pin.len >= u32::MAX as i64 - 0x100000);
    if let Some(dt) =
        DateTime::from_timestamp(pin.mtime, 0).map(|dt| dt.with_timezone(&chrono::Local))
        && let Ok(t) = zip::DateTime::from_date_and_time(
            dt.year().min(2107) as u16,
            dt.month() as u8,
            dt.day() as u8,
            dt.hour() as u8,
            dt.minute() as u8,
            dt.second() as u8,
        )
    {
        opt = opt.last_modified_time(t);
    }
    match pin.kind() {
        "folder" => {
            zip.add_directory(entry, opt)?;
        }
        "link" => {
            let dest = fs::readlinkat(parent, key, Vec::new())?;
            zip.add_symlink(entry, dest.to_str().map_err(io::Error::other)?, opt)?;
        }
        _ => {
            let mut input = file_at(parent, key.to_str().map_err(io::Error::other)?)?;
            if Pin::from(&fs::fstat(&input)?) != pin {
                return Err(invalid("A source changed before compression.").into());
            }
            zip.start_file(
                entry,
                opt.compression_method(zip::CompressionMethod::Deflated),
            )?;
            let count = stream(&mut input, zip, op, parent, pin.len as u64)?;
            if count != pin.len as u64 {
                return Err(invalid("A source changed during compression.").into());
            }
        }
    }
    op.item()
}

pub fn prepare_compress(
    state: &Path,
    paths: &[PathBuf],
    op: FileOperation,
) -> crate::CoreResult<PreparedArchive> {
    let first = paths
        .first()
        .and_then(|p| p.parent())
        .ok_or_else(|| invalid("Select items to compress."))?;
    if paths.iter().any(|p| p.parent() != Some(first)) {
        return Err(invalid("Select items from one folder.").into());
    }
    let reg = Registry::load(state)?;
    let mut seen = BTreeSet::new();
    let mut inputs = Vec::new();
    op.update(|s| s.stage = "preparing".into())?;
    for p in paths {
        let ep = Endpoint::new(state, &reg, p, true)?;
        ep.check()?;
        if !seen.insert(ep.path.clone()) {
            return Err(invalid("Select each item once.").into());
        }
        inputs.push(Witness::new(&ep, p, true)?);
    }
    let base = first.canonicalize()?;
    let dir = crate::portable::root_dir_no_link(&base)?;
    let walk = |visit: &mut VisitArchiveEntry<'_>| {
        for input in &inputs {
            check_dir(&dir, input.parent)?;
            let leaf = input
                .path
                .file_name()
                .ok_or_else(|| invalid("Invalid archive source filename."))?;
            let entry = path_text(Path::new(leaf))?;
            walk_archive(&dir, &name(entry)?, entry, input.pin, &op, visit)?;
        }
        Ok::<_, io::Error>(())
    };
    // Count for progress and verify that the write sees the same selection without
    // retaining one witness per member in addition to the ZIP writer's directory.
    let (mut items, mut bytes) = (0, 0u64);
    let mut planned = Sha256::new();
    let mut witness = Vec::new();
    let mut include = |hash: &mut Sha256, entry: &str, pin: Pin| -> io::Result<()> {
        witness.clear();
        serde_json::to_writer(&mut witness, &(entry, pin))?;
        hash.update(&witness);
        Ok(())
    };
    walk(&mut |_, _, entry, pin| {
        include(&mut planned, entry, pin)?;
        items += 1;
        if pin.kind() == "file" {
            bytes = bytes
                .checked_add(pin.len as u64)
                .ok_or_else(|| invalid("Archive size is too large."))?;
        }
        Ok(())
    })?;
    reserve(&dir, 0)?;
    op.update(|s| {
        s.stage = "compressing".into();
        s.total_items = Some(items);
        s.total_bytes = Some(bytes);
    })?;
    let stage = archive_stage(state, &base, &dir)?;
    let filename = if paths.len() == 1 {
        format!(
            "{}.zip",
            path_text(
                paths[0]
                    .file_name()
                    .map(Path::new)
                    .ok_or_else(|| invalid("Invalid archive source filename."))?
            )?
        )
    } else {
        "Archive.zip".into()
    };
    let proposed = base.join(&stage.name).join(&filename);
    let mut zip = ZipWriter::new(io::BufWriter::with_capacity(
        256 * 1024,
        create_output(&stage.dir, &filename)?,
    ));
    let mut written = Sha256::new();
    walk(&mut |parent, key, entry, pin| {
        include(&mut written, entry, pin)?;
        write_zip_entry(&mut zip, parent, key, entry, pin, &op).map_err(Into::into)
    })?;
    if written.finalize() != planned.finalize() {
        return Err(invalid("The selected items changed during compression.").into());
    }
    let mut buffered = zip.finish()?;
    buffered.flush()?;
    let file = buffered.get_mut();
    extract::zip_directory_bounds(file)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o644))?;
    file.sync_all()?;
    let stamp = fingerprint(&stage.dir, &name(&filename)?)?;
    Ok(PreparedArchive {
        stage,
        base,
        proposed,
        inputs,
        held: None,
        stamp,
        policy: ConflictPolicy::default(),
        mode: "compress",
        skipped: vec![],
        links: vec![],
        op,
    })
}
mod extract;
pub(super) use extract::package;
use extract::safe_link;
pub use extract::{prepare_extract, review_extract};
