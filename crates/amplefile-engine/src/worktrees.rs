//! A managed copy is a detached Git worktree registered as another ordinary
//! Connected Folder. Archiving revokes registration and retains the checkout.
use crate::{Engine, Uuid, invalid, lock, store};
use amplefile_core::{ConnectedFolder, Registry};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
};
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorktreeAction {
    Create,
    List,
    Archive,
    Restore,
}
fn git(dir: &Path, args: &[&str]) -> crate::EngineResult<String> {
    let result = Command::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()?;
    if !result.status.success() {
        let msg = String::from_utf8_lossy(&result.stderr);
        return Err(crate::EngineError::failure(
            msg.trim().chars().take(2048).collect::<String>(),
        ));
    }
    Ok(String::from_utf8(result.stdout)
        .map_err(|_| invalid("Git returned an unrepresentable path."))?
        .trim_end_matches(['\n', '\r'])
        .into())
}
pub(crate) struct Worktrees {
    dir: PathBuf,
    copies: PathBuf,
    lock: std::sync::Mutex<()>,
}
impl Worktrees {
    pub fn new(state: &Path) -> Self {
        let mut copies = state.as_os_str().to_owned();
        copies.push("-working-copies");
        Self {
            dir: state.join("worktrees"),
            copies: copies.into(),
            lock: Default::default(),
        }
    }
    fn records(&self) -> crate::EngineResult<BTreeMap<String, Value>> {
        let mut out = BTreeMap::new();
        let f = match File::open(self.dir.join("records.jsonl")) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.into()),
        };
        for line in BufReader::new(f).lines() {
            let Ok(v) = serde_json::from_str::<Value>(&line?) else {
                continue;
            };
            let Some(id) = v["id"].as_str().filter(|s| {
                s.strip_prefix("worktree-")
                    .is_some_and(|v| Uuid::parse_str(v).is_ok())
            }) else {
                continue;
            };
            if v["path"].as_str().map(Path::new) == Some(self.copies.join(id).as_path()) {
                out.insert(id.into(), v);
            }
        }
        Ok(out)
    }
    fn save(&self, record: &Value) -> crate::EngineResult<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        let mut f = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(self.dir.join("records.jsonl"))?;
        serde_json::to_writer(&f, record)?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        File::open(&self.dir)?.sync_all().map_err(Into::into)
    }
    fn owned(&self, owner: &str, id: &str) -> crate::EngineResult<Value> {
        self.records()?
            .remove(id)
            .filter(|v| v["sourceConnectedFolderId"] == owner)
            .ok_or_else(|| invalid("The working copy does not belong to this Connected Folder."))
            .map_err(Into::into)
    }
    pub fn registration(
        &self,
        owner: Option<&str>,
        id: &str,
    ) -> crate::EngineResult<Option<String>> {
        let _lock = lock(&self.lock);
        let r = self.owned(
            owner.ok_or_else(|| invalid("Choose a Connected Folder."))?,
            id,
        )?;
        Ok(r["connectedFolderId"].as_str().map(str::to_owned))
    }
    fn check_copy(&self, v: &Value, source: &ConnectedFolder) -> crate::EngineResult<PathBuf> {
        let copy = PathBuf::from(
            v["path"]
                .as_str()
                .ok_or_else(|| invalid("Missing working copy path."))?,
        );
        let root = PathBuf::from(git(&copy, &["rev-parse", "--show-toplevel"])?).canonicalize()?;
        let common = |p: &Path| {
            p.join(git(p, &["rev-parse", "--git-common-dir"])?)
                .canonicalize()
        };
        if copy != root
            || root.parent() != Some(self.copies.as_path())
            || common(&copy)? != common(&source.root)?
        {
            return Err(
                invalid("The working copy's Git repository or folder identity changed.").into(),
            );
        }
        let manifest = amplefile_core::read_identity(&copy)?;
        if manifest.as_ref().map(|m| m.id.as_str()) != v["connectedFolderId"].as_str() {
            return Err(invalid("The working copy's portable identity changed.").into());
        }
        Ok(copy)
    }
    pub fn operate(
        &self,
        e: &Engine,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        input: (WorktreeAction, Option<String>, Option<String>),
    ) -> crate::EngineResult<Value> {
        let (action, id, revision) = input;
        let owner =
            owner.ok_or_else(|| invalid("A working copy needs a source Connected Folder."))?;
        let _guard = lock(&self.lock);
        lock(&e.inner.graph).own(task, Some(owner))?;
        let state = &e.inner.store.base;
        let reg = Registry::load(state)?;
        let source = reg.select(owner)?;
        if e.inner.store.folder_id(&source.root)?.as_deref() != Some(owner) {
            return Err(invalid("The source Connected Folder registration changed.").into());
        }
        if action == WorktreeAction::List {
            return Ok(json!({
                "worktrees": self.records()?.into_values().filter(|v|v["sourceConnectedFolderId"]==owner).collect::<Vec<_>>()
            }));
        }
        if action == WorktreeAction::Create {
            let top = PathBuf::from(git(&source.root, &["rev-parse", "--show-toplevel"])?)
                .canonicalize()?;
            if top != source.root {
                return Err(invalid("The Connected Folder must be a Git repository root.").into());
            }
            let revision = revision.as_deref().unwrap_or("HEAD");
            if revision.is_empty() || revision.len() > 4096 || revision.contains('\0') {
                return Err(invalid("Invalid Git revision.").into());
            }
            let commit = git(
                &source.root,
                &[
                    "rev-parse",
                    "--verify",
                    "--end-of-options",
                    &format!("{revision}^{{commit}}"),
                ],
            )?;
            if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("Choose a committed Git revision.").into());
            }
            let id = format!("worktree-{receipt}");
            if let Some(prev) = self.records()?.remove(&id) {
                if prev["sourceConnectedFolderId"] != owner || prev["commit"] != commit {
                    return Err(invalid("This receipt belongs to another working copy.").into());
                }
                return Ok(json!({"worktree":prev}));
            }
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.copies)?;
            if self.copies.canonicalize()? != self.copies {
                return Err(invalid("The managed working copies directory moved.").into());
            }
            let path = self.copies.join(&id);
            let mut v = json!({
                "id": id,
                "sourceConnectedFolderId": owner,
                "source": source.root,
                "path": path,
                "commit": commit,
                "state": "creating"
            });
            self.save(&v)?;
            let result = (|| -> io::Result<String> {
                git(
                    &source.root,
                    &[
                        "worktree",
                        "add",
                        "--detach",
                        "--no-checkout",
                        "--",
                        path.to_str()
                            .ok_or_else(|| invalid("The working copy path must be UTF-8."))?,
                        &commit,
                    ],
                )?;
                let sparse = path.join(git(
                    &path,
                    &["rev-parse", "--git-path", "info/sparse-checkout"],
                )?);
                let common = source
                    .root
                    .join(git(&source.root, &["rev-parse", "--git-common-dir"])?)
                    .canonicalize()?;
                let parent = sparse
                    .parent()
                    .ok_or_else(|| invalid("Invalid sparse checkout path."))?;
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)?;
                if !parent.canonicalize()?.starts_with(common) {
                    return Err(invalid("Git's sparse checkout metadata moved."));
                }
                store::atomic(&sparse, b"/*\n!/.amplefile/\n")?;
                git(
                    &path,
                    &[
                        "-c",
                        "core.sparseCheckout=true",
                        "-c",
                        "core.sparseCheckoutCone=false",
                        "read-tree",
                        "-mu",
                        &commit,
                    ],
                )?;
                if path.join(".amplefile").symlink_metadata().is_ok() {
                    return Err(invalid(
                        "The working copy already contains a portable identity.",
                    ));
                }
                Ok(Registry::connect(state, &path)?.id)
            })();
            match result {
                Ok(pin) => {
                    v["connectedFolderId"] = pin.into();
                    v["state"] = "active".into();
                    self.save(&v)?;
                    Ok(json!({"worktree":v}))
                }
                Err(err) => {
                    v["state"] = "failed".into();
                    v["error"] = err.to_string().into();
                    self.save(&v)?;
                    Err(err.into())
                }
            }
        } else {
            let id = id.ok_or_else(|| invalid("Name the working copy id."))?;
            let mut v = self.owned(owner, &id)?;
            let path = self.check_copy(&v, source)?;
            let pin = v["connectedFolderId"]
                .as_str()
                .ok_or_else(|| invalid("The working copy has no portable identity."))?
                .to_owned();
            if action == WorktreeAction::Archive {
                if v["state"] != "archived" {
                    let _writer = lock(&e.inner.turn_writer);
                    if e.has_unsettled_work(&pin) {
                        return Err(crate::EngineError::with_kind(
                            io::ErrorKind::WouldBlock,
                            "This working copy is busy.",
                        ));
                    }
                    let reg = Registry::load(state)?;
                    let copy = reg.select(&pin)?;
                    if copy.root != path {
                        return Err(invalid("The working copy registration moved.").into());
                    }
                    let prev = v.clone();
                    v["state"] = "archiving".into();
                    self.save(&v)?;
                    if let Err(err) = amplefile_core::disconnect_linked_folder(state, copy) {
                        self.save(&prev)?;
                        return Err(err.into());
                    }
                    v["state"] = "archived".into();
                    self.save(&v)?;
                }
            } else {
                let restored = Registry::connect(state, &path)?;
                if restored.id != pin {
                    return Err(invalid("The working copy identity changed during restore.").into());
                }
                v["state"] = "active".into();
                self.save(&v)?;
            }
            Ok(json!({"worktree":v}))
        }
    }
}
