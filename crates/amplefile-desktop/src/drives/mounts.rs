//! Mounted folder identity is separate from the path-specific eject target.
//! Publish only inventory changes. Capacity updates cannot trigger navigation.
use super::{App, home_folder};
use amplefile_platform::{MacMounts, MacVolumeBinding, MacVolumeMatch};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) struct Inventory(Arc<MacMounts>);
impl gpui::Global for Inventory {}

impl Inventory {
    pub(super) fn publish(mounts: MacMounts, cx: &mut App) {
        if cx.try_global::<Self>().is_none_or(|old| *old.0 != mounts) {
            cx.set_global(Self(Arc::new(mounts)));
        }
    }

    pub(crate) fn current(cx: &App) -> Option<Arc<MacMounts>> {
        cx.try_global::<Self>().map(|snapshot| snapshot.0.clone())
    }

    pub(crate) fn binding(path: &Path, cx: &App) -> Option<MacVolumeBinding> {
        cx.try_global::<Self>()?.0.binding(path)
    }
}

pub(crate) fn home_for(unavailable: &Path) -> PathBuf {
    let home = home_folder();
    if home.starts_with(unavailable) || !home.is_absolute() {
        PathBuf::from("/")
    } else {
        home
    }
}

pub(crate) struct Move {
    pub(crate) destination: PathBuf,
    pub(crate) notice: Option<String>,
}

/// Runs on a background executor before reading a folder or repairing any
/// portable metadata. A new disk with the same name cannot inherit this tab.
pub(crate) fn destination(
    mounts: &MacMounts,
    binding: &MacVolumeBinding,
    path: &Path,
    state: &Path,
) -> io::Result<Option<Move>> {
    let name = binding
        .root()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let fallback = || home_for(binding.root());
    let changed = match mounts.resolve(binding, path) {
        MacVolumeMatch::Here => return Ok(None),
        MacVolumeMatch::Unavailable(kind) => return Err(io::Error::from(kind)),
        MacVolumeMatch::Unknown => {
            return Err(io::Error::other(format!(
                "Couldn’t identify the drive “{name}”. Check the connection and try again."
            )));
        }
        MacVolumeMatch::Moved(next) => {
            // A rename can move a tab. It never moves a Connected Folder's
            // registration or authorizes work at an unrelated location.
            let registry = amplefile_core::Registry::load(state)?;
            if registry.context(path).is_some() || registry.context(&next).is_some() {
                Move {
                    destination: fallback(),
                    notice: Some(format!(
                        "“{name}” changed location. Open the Connected Folder at its new location."
                    )),
                }
            } else {
                Move {
                    destination: next,
                    notice: None,
                }
            }
        }
        MacVolumeMatch::Gone => Move {
            destination: fallback(),
            notice: Some(format!("“{name}” is no longer available.")),
        },
    };
    Ok(Some(changed))
}
