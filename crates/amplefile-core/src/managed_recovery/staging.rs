//! A cleanup record precedes copying and names only a pinned staging directory.
//! A live copy holds that directory's lock. The registry can skip live copies
//! while it reclaims abandoned stages in either transfer direction.
use super::*;

const RECORDS: &str = "native-managed-staging";

#[derive(Serialize, Deserialize)]
pub(super) enum Area {
    Incoming,
    Managed(PathBuf),
}

#[derive(Serialize, Deserialize)]
struct Cleanup {
    area: Area,
    parent: Pin,
    stage: Pin,
}

pub(super) struct Prepare {
    stage: Stage,
    incoming: bool,
}

pub(super) fn incoming(lease: &OwnedFd) -> io::Result<OwnedFd> {
    ensure_dir_at(&ensure_dir_at(lease, "recently-deleted")?, "incoming")
}

impl Prepare {
    pub(super) fn new(lease: &OwnedFd, area: Area, parent: OwnedFd) -> io::Result<Self> {
        let records = ensure_dir_at(lease, RECORDS)?;
        let incoming = matches!(area, Area::Incoming);
        let mut stage = Stage::new(&parent)?;
        fs::flock(&stage.dir, FlockOperation::LockExclusive)?;
        fs::fsync(&parent)?;
        let note = Cleanup {
            area,
            parent: pin(&parent)?,
            stage: pin(&stage.dir)?,
        };
        atomic_json(&records, &stage.name, &note, false)?;
        stage.track_cleanup(records);
        Ok(Self { stage, incoming })
    }

    pub(super) fn copy(
        mut self,
        from: &OwnedFd,
        source: &str,
        dest: &str,
    ) -> io::Result<(Stage, CrossCopy)> {
        let source_c = CString::new(source)?;
        let dest_c = CString::new(dest)?;
        let (original_stamp, copy_stamp) =
            prepare_verified_copy(from, &source_c, &self.stage.dir, &dest_c)?;
        let copy = CrossCopy {
            stage_name: self.stage.name.clone(),
            stage: pin(&self.stage.dir)?,
            root: pin(&child_dir(&self.stage.dir, dest)?)?,
            original_stamp,
            copy_stamp,
            incoming: self.incoming,
            release_started: Cell::new(false),
        };
        fs::fsync(&self.stage.dir)?;
        if let Err(error) = step(Step::CopyPrepared) {
            // The test interrupt models loss of the process without Drop.
            self.stage.preserve = true;
            return Err(error);
        }
        Ok((self.stage, copy))
    }
}

pub(super) fn forget(lease: &OwnedFd, name: &str) {
    if let Ok(records) = child_dir(lease, RECORDS) {
        let _ = remove_if_present(&records, name, AtFlags::empty());
        let _ = fs::fsync(&records);
    }
}

pub(super) fn collect(state: &Path, lease: &OwnedFd) {
    if let Err(error) = collect_records(state, lease) {
        eprintln!("AmpleFile could not check abandoned managed folder staging: {error}");
    }
}

fn collect_records(state: &Path, lease: &OwnedFd) -> io::Result<()> {
    let Some(records) = optional(child_dir(lease, RECORDS))? else {
        return Ok(());
    };
    let active = optional(json_at::<Change>(lease, INTENT, 128 * 1024))
        .ok()
        .flatten()
        .and_then(|change| change.cross.map(|copy| copy.stage_name));
    let deferred = deferred(lease)?
        .into_iter()
        .filter_map(|(_, change)| change.cross.map(|copy| copy.stage_name))
        .collect::<std::collections::HashSet<_>>();
    for item in fs::Dir::read_from(&records)? {
        let item = item?;
        let Ok(name) = item.file_name().to_str() else {
            continue;
        };
        if active.as_deref() == Some(name)
            || deferred.contains(name)
            || !name
                .strip_prefix(".amplefile-copy-")
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
        {
            continue;
        }
        if let Err(error) = collect_one(state, lease, &records, name) {
            eprintln!("AmpleFile preserved unverified managed folder staging {name}: {error}");
        }
    }
    Ok(())
}

fn collect_one(state: &Path, lease: &OwnedFd, records: &OwnedFd, name: &str) -> io::Result<()> {
    let note = json_at::<Cleanup>(records, name, 128 * 1024)?;
    let parent = match note.area {
        Area::Incoming => incoming(lease)?,
        Area::Managed(base)
            if base.starts_with(std::fs::canonicalize(managed_base(state)?)?)
                && std::fs::canonicalize(&base).is_ok_and(|resolved| resolved == base) =>
        {
            root_dir_no_link(&base)?
        }
        Area::Managed(_) => return Err(invalid("The managed-content directory is elsewhere.")),
    };
    if pin(&parent)? != note.parent {
        return Err(invalid("The staging parent changed."));
    }
    if let Some(stage) = optional(child_dir(&parent, name))? {
        match fs::flock(&stage, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(rustix::io::Errno::WOULDBLOCK) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        if pin(&stage)? != note.stage || !at_pin(&parent, name, &note.stage)? {
            return Err(invalid("The managed folder stage changed."));
        }
        clear_stage(&stage)?;
        if !at_pin(&parent, name, &note.stage)? {
            return Err(invalid("The managed folder stage changed during cleanup."));
        }
        fs::unlinkat(&parent, name, AtFlags::REMOVEDIR)?;
        fs::fsync(&parent)?;
    }
    forget(lease, name);
    Ok(())
}
