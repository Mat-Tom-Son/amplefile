use super::{
    pins::{check_dir, names},
    *,
};
use std::ffi::CString;
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Side {
    pub name: String,
    identity: (u64, u64),
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    version: u8,
    receipt: String,
    source: PathBuf,
    target: PathBuf,
    source_owner: Option<String>,
    target_owner: Option<String>,
    source_parent: (u64, u64),
    target_parent: (u64, u64),
    stage: Side,
    original_stamp: Vec<u8>,
    #[serde(default)]
    verified_copy: Option<Vec<u8>>,
    #[serde(default)]
    source_stage: Option<Side>,
}
pub(super) struct Note {
    store: OwnedFd,
    id: String,
    record: Record,
}
fn side(stage: &Stage) -> crate::CoreResult<Side> {
    Ok(Side {
        name: stage.name.clone(),
        identity: dir_pin(&stage.dir)?,
    })
}
impl Note {
    pub(super) fn begin(
        state: &Path,
        unit: &Unit,
        source: &Endpoint,
        target: &Endpoint,
        stage: &Stage,
        receipt: &str,
    ) -> crate::CoreResult<Self> {
        fs::flock(&stage.dir, FlockOperation::LockExclusive)?;
        let store = ensure_dir_at(&root_dir(state)?, "native-transfer-recovery")?;
        let id = format!("{}.json", uuid::Uuid::new_v4());
        let record = Record {
            version: 1,
            receipt: receipt.into(),
            source: unit.source.clone(),
            target: unit.target.clone(),
            source_parent: unit.source_parent,
            target_parent: unit.target_parent,
            source_owner: unit.source_owner.clone(),
            target_owner: target.scope.as_ref().map(|s| s.id.clone()),
            stage: side(stage)?,
            original_stamp: fingerprint(&source.dir, &source.name)?,
            verified_copy: None,
            source_stage: None,
        };
        atomic_json(&store, &id, &record, false)?;
        fs::fsync(&target.dir)?;
        Ok(Self { store, id, record })
    }
    pub(super) fn cross(&mut self, stage: &Stage, stamp: &[u8]) -> crate::CoreResult<()> {
        self.record.verified_copy = Some(stamp.to_owned());
        self.record.source_stage = Some(side(stage)?);
        atomic_json(&self.store, &self.id, &self.record, true)
    }
    pub(super) fn copied(&mut self, stamp: &[u8]) -> crate::CoreResult<()> {
        self.record.verified_copy = Some(stamp.to_owned());
        atomic_json(&self.store, &self.id, &self.record, true)
    }
    pub(super) fn finish(&self) -> crate::CoreResult<()> {
        remove_note(&self.store, &self.id)
    }
}
fn remove_note(dir: &OwnedFd, id: &str) -> crate::CoreResult<()> {
    if let Err(e) = fs::unlinkat(dir, id, AtFlags::empty())
        && e != rustix::io::Errno::NOENT
    {
        return Err(e.into());
    }
    fs::fsync(dir)?;
    Ok(())
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedTransfer {
    pub receipt: String,
    pub status: &'static str,
    pub path: Option<PathBuf>,
    pub error: Option<String>,
}
fn validated(dir: &OwnedFd, side: &Side) -> crate::CoreResult<Option<OwnedFd>> {
    if !side
        .name
        .strip_prefix(".amplefile-copy-")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    {
        return Err(invalid("Unrecognized transfer staging directory.").into());
    }
    let Some(fd) = optional(child_dir(dir, &side.name))? else {
        return Ok(None);
    };
    check_dir(&fd, side.identity)?;
    Ok(Some(fd))
}
fn empty_directory(dir: &OwnedFd, side: &Side, fd: &OwnedFd) -> crate::CoreResult<()> {
    if !names(fd)?.is_empty() {
        return Err(invalid("A staging directory has additional material.").into());
    }
    if validated(dir, side)?.is_none() {
        return Ok(());
    }
    fs::unlinkat(dir, side.name.as_str(), AtFlags::REMOVEDIR)?;
    fs::fsync(dir)?;
    Ok(())
}
fn recover(
    state: &Path,
    reg: &Registry,
    r: &Record,
) -> crate::CoreResult<(&'static str, Option<PathBuf>)> {
    if r.version != 1 || r.original_stamp.len() != 32 {
        return Err(invalid("Unrecognized transfer recovery record.").into());
    }
    let src = Endpoint::new(state, reg, &r.source, true)?;
    let dest = Endpoint::new(state, reg, &r.target, false)?;
    let check = || {
        src.check()?;
        dest.check()?;
        check_dir(&src.dir, r.source_parent)?;
        check_dir(&dest.dir, r.target_parent)?;
        if src.scope.as_ref().map(|s| &s.id) != r.source_owner.as_ref()
            || dest.scope.as_ref().map(|s| &s.id) != r.target_owner.as_ref()
        {
            return Err(invalid(
                "A Connected Folder changed ownership during transfer recovery.",
            ));
        }
        Ok(())
    };
    check()?;
    let Some(stage) = validated(&dest.dir, &r.stage)? else {
        return Ok(("closed", None));
    };
    match fs::flock(&stage, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {}
        Err(rustix::io::Errno::WOULDBLOCK) => return Ok(("active", None)),
        Err(e) => return Err(e.into()),
    }
    let original_intact = child_pin(&src.dir, &src.name)?.is_some()
        && fingerprint(&src.dir, &src.name)? == r.original_stamp;
    let hidden = r
        .source_stage
        .as_ref()
        .map(|s| validated(&src.dir, s))
        .transpose()?
        .flatten();
    let staged = child_pin(&stage, c"item")?.is_some();
    let staged_stamp = r.verified_copy.as_ref().unwrap_or(&r.original_stamp);
    if staged && fingerprint(&stage, c"item")? != *staged_stamp {
        return Err(invalid("The staged material changed and was preserved.").into());
    }
    let hidden_intact = if let Some(side) = &hidden {
        child_pin(side, &src.name)?.is_some() && fingerprint(side, &src.name)? == r.original_stamp
    } else {
        false
    };
    let mut written = None;
    if !original_intact && (hidden_intact || staged) {
        // A later occupant is preserved; the returning material receives a free name.
        let preferred = src.name.to_str().map_err(io::Error::other)?;
        let free = fresh_name(&src.dir, &HashSet::new(), preferred)?;
        let free_c = name(&free)?;
        let (parent, item, stamp) = if hidden_intact {
            (
                hidden
                    .as_ref()
                    .ok_or_else(|| invalid("The reserved source folder is missing."))?,
                src.name.as_c_str(),
                &r.original_stamp,
            )
        } else {
            (&stage, c"item", staged_stamp)
        };
        let before = || {
            check()?;
            if fingerprint(parent, item)? != *stamp {
                return Err(invalid("The staged copy changed."));
            }
            Ok(())
        };
        let restored = move_checked(state, parent, item, &src.dir, &free_c, before, check)?;
        if !restored.original_removed {
            return Err(invalid("The complete staged material was retained for recovery.").into());
        }
        written = Some(
            src.path
                .parent()
                .ok_or_else(|| invalid("Invalid transfer source parent."))?
                .join(free),
        );
    }
    if original_intact || hidden_intact {
        // A second cross-volume copy can be discarded only while both copies
        // continue to verify. The original path may have received a new file.
        if staged && r.verified_copy.is_some() {
            let fresh = match written.as_ref().and_then(|p| p.file_name()) {
                Some(name) => name,
                None => OsStr::new(src.name.to_str().map_err(io::Error::other)?),
            };
            let n = CString::new(fresh.as_bytes()).map_err(io::Error::other)?;
            transfer::discard_duplicate(&stage, c"item", &src.dir, &n, check, |_| Ok(()))?;
        }
    }
    if let (Some(meta), Some(fd)) = (&r.source_stage, &hidden) {
        empty_directory(&src.dir, meta, fd)?
    }
    empty_directory(&dest.dir, &r.stage, &stage)?;
    Ok((
        if written.is_some() {
            "restored"
        } else {
            "closed"
        },
        written,
    ))
}
/// Reconcile unfinished staging without dispatching the original copy or move.
/// Unrecognized material remains present under its recorded staging name.
pub fn recover_pending_transfers(state: &Path) -> crate::CoreResult<Vec<InterruptedTransfer>> {
    let root = root_dir(state)?;
    fs::flock(&root, FlockOperation::LockShared)?;
    let Some(store) = optional(child_dir(&root, "native-transfer-recovery"))? else {
        return Ok(vec![]);
    };
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let reg = Registry::load(state)?;
    let mut out = Vec::new();
    for id in names(&store)? {
        if !id
            .strip_suffix(".json")
            .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok())
        {
            continue;
        }
        let record = match json_at::<Record>(&store, &id, 256 * 1024) {
            Ok(r) => r,
            Err(e) => {
                out.push(InterruptedTransfer {
                    receipt: String::new(),
                    status: "held",
                    path: None,
                    error: Some(e.to_string()),
                });
                continue;
            }
        };
        match recover(state, &reg, &record) {
            Ok(("active", _)) => {}
            Ok((status, path)) => {
                remove_note(&store, &id)?;
                out.push(InterruptedTransfer {
                    receipt: record.receipt,
                    status,
                    path,
                    error: None,
                });
            }
            Err(e) => out.push(InterruptedTransfer {
                receipt: record.receipt,
                status: "held",
                path: record.target.parent().map(|p| p.join(record.stage.name)),
                error: Some(e.to_string()),
            }),
        }
    }
    Ok(out)
}
