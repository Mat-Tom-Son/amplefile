//! A Mac drive can change while the person is in another tab or window.
//! A verified rename may change a tab's path. It never edits the registry.
use super::*;
use crate::drives::mounts::{Inventory, destination};
use amplefile_platform::{MacMounts, MacVolumeBinding};
use std::sync::Arc;

impl SavedTab {
    // Before the first scan, Back can make the current location a Forward
    // entry. Keep its binding available until the inventory sees both stacks.
    pub(super) fn pending_volumes(&self, inventory_ready: bool) -> Vec<MacVolumeBinding> {
        let mut pending = self.history_volumes.clone();
        if !inventory_ready {
            pending.extend(self.volume.clone());
        }
        pending
    }
}

impl crate::navigation::NavigationState {
    pub(crate) fn history_volumes(&self, cx: &App) -> Vec<MacVolumeBinding> {
        let mut volumes = Vec::new();
        let depth = super::session::SAVED_NAVIGATION_DEPTH;
        for location in self
            .back
            .iter()
            .rev()
            .take(depth)
            .chain(self.forward.iter().rev().take(depth))
        {
            if let Location::Folder(path) = location
                && let Some(disk) = remembered(&self.restoring_volumes, path)
                    .or_else(|| Inventory::binding(path, cx))
                && !volumes.contains(&disk)
            {
                volumes.push(disk);
            }
        }
        volumes
    }
}

fn remembered(bindings: &[MacVolumeBinding], path: &Path) -> Option<MacVolumeBinding> {
    bindings
        .iter()
        .find(|disk| path.starts_with(disk.root()))
        .cloned()
}

// Keep history intact through an incomplete inventory. Carry its old identity
// across the gap so a later, conclusive replacement still removes the path.
struct History<'a> {
    previous: Option<&'a MacMounts>,
    current: &'a MacMounts,
    saved: Vec<MacVolumeBinding>,
    remaining: Vec<MacVolumeBinding>,
}

impl History<'_> {
    fn retain(&mut self, location: &Location, lazy: bool) -> bool {
        let Location::Folder(path) = location else {
            return true;
        };
        let previous = remembered(&self.saved, path)
            .or_else(|| self.previous.and_then(|old| old.binding(path)));
        let retain = match previous {
            Some(binding) => match self.current.at_original_root(&binding) {
                Some(false) => return false,
                Some(true) if !lazy => return true,
                Some(true) => self.current.binding(path),
                None => Some(binding),
            },
            None if lazy => self.current.binding(path),
            None => None,
        };
        if let Some(disk) = retain
            && !self.remaining.contains(&disk)
        {
            self.remaining.push(disk);
        }
        true
    }
}

impl FileTabs {
    pub(super) fn observe_mounts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut previous = Inventory::current(cx);
        if let Some(mounts) = &previous {
            self.refresh_mounts(None, mounts, window, cx);
        }
        cx.observe_global_in::<Inventory>(window, move |tabs, window, cx| {
            if let Some(mounts) = Inventory::current(cx) {
                tabs.refresh_mounts(previous.as_deref(), &mounts, window, cx);
                previous = Some(mounts);
            }
        })
        .detach();
    }

    fn refresh_mounts(
        &mut self,
        previous: Option<&MacMounts>,
        mounts: &Arc<MacMounts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut pending = Vec::new();
        let mut changed = false;
        for tab in &mut self.tabs {
            let path = tab.path(cx);
            let existing = previous.and_then(|old| old.binding(&path));
            let current = mounts.binding(&path);
            let mut history = History {
                previous,
                current: mounts,
                saved: Vec::new(),
                remaining: Vec::new(),
            };
            if let Some(manager) = &tab.view {
                manager.update(cx, |view, cx| {
                    let nav = &mut view.nav;
                    history.saved = std::mem::take(&mut nav.restoring_volumes);
                    let before = nav.back.len() + nav.forward.len();
                    nav.back.retain(|p| history.retain(p, false));
                    nav.forward.retain(|p| history.retain(p, false));
                    nav.restoring_volumes = history.remaining;
                    if before != nav.back.len() + nav.forward.len() {
                        changed = true;
                        cx.notify();
                    }
                    let original = nav.volume.clone().or(existing);
                    if original.is_none() || (original == current && !nav.unavailable) {
                        changed |= nav.volume != current;
                        nav.volume = current;
                    } else if nav.special.is_some() {
                        // A special view has a backing path but no folder listing.
                        if let Some(binding) = original {
                            match mounts.at_original_root(&binding) {
                                None => nav.volume = Some(binding),
                                Some(true) => nav.volume = current,
                                Some(false) => {
                                    nav.path = drives::mounts::home_for(binding.root());
                                    nav.volume = None;
                                    changed = true;
                                }
                            }
                        }
                    } else {
                        nav.volume = original;
                        nav.unavailable = true;
                        // The folder loader checks the binding again before
                        // opening the path and discards superseded loads.
                        view.load(window, cx);
                    }
                });
            } else {
                let saved = &mut tab.saved;
                let before = saved.back.len() + saved.forward.len();
                history.saved = std::mem::take(&mut saved.history_volumes);
                let mut keep_saved =
                    |p: &SavedPlace| p.read().is_some_and(|p| history.retain(&p, true));
                saved.back.retain(&mut keep_saved);
                saved.forward.retain(keep_saved);
                changed |= before != saved.back.len() + saved.forward.len();
                saved.history_volumes = history.remaining;
                let original = saved.volume.clone().or(existing);
                if let Some(binding) = original
                    && current.as_ref() != Some(&binding)
                {
                    saved.volume = Some(binding.clone());
                    pending.push((tab.id, path, binding));
                } else {
                    changed |= saved.volume != current;
                    saved.volume = current;
                }
            }
        }
        if changed {
            self.tabs_changed(cx);
            cx.notify();
        }
        if !pending.is_empty() {
            self.refresh_saved_mounts(pending, mounts.clone(), cx);
        }
    }

    fn refresh_saved_mounts(
        &self,
        pending: Vec<(u64, PathBuf, MacVolumeBinding)>,
        mounts: Arc<MacMounts>,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            let mut resolved = Vec::new();
            for (id, path, binding) in pending {
                if let Ok(change) = destination(&mounts, &binding, &path, &state) {
                    resolved.push((id, path, binding, change));
                }
            }
            (mounts, resolved)
        });
        cx.spawn(async move |this, cx| {
            let (mounts, resolved) = work.await;
            let _ = this.update(cx, |tabs, cx| {
                if !Inventory::current(cx).is_some_and(|now| Arc::ptr_eq(&now, &mounts)) {
                    return;
                }
                let mut changed = false;
                for (id, path, binding, change) in resolved {
                    let Some(index) = tabs.index_of(id) else {
                        continue;
                    };
                    let tab = &mut tabs.tabs[index];
                    let saved = &mut tab.saved;
                    if tab.view.is_some()
                        || saved.path() != path
                        || saved.volume.as_ref() != Some(&binding)
                    {
                        continue;
                    }
                    if let Some(change) = change {
                        saved.redirect(&change.destination, cx);
                        changed = true;
                    }
                    saved.volume = mounts.binding(&saved.path());
                }
                if changed {
                    tabs.tabs_changed(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk() -> MacVolumeBinding {
        serde_json::from_value(serde_json::json!({
            "root": "/Volumes/Notes",
            "volume": vec![81_u8; 32],
        }))
        .unwrap()
    }

    #[test]
    fn unidentified_drive_keeps_the_binding_for_both_navigation_stacks() {
        let pending = MacMounts::default();
        for lazy in [true, false] {
            let mut history = History {
                previous: None,
                current: &pending,
                saved: vec![disk()],
                remaining: Vec::new(),
            };
            for place in [
                Location::Special(SpecialPlace::Recents),
                Location::Folder("/Volumes/Notes/One".into()),
                Location::Folder("/Volumes/Notes/Two".into()),
                Location::Folder("/Volumes/Notes backup".into()),
                Location::Special(SpecialPlace::Trash),
            ] {
                assert!(history.retain(&place, lazy));
            }
            assert_eq!(history.remaining, vec![disk()]);
            assert!(remembered(&history.remaining, Path::new("/Volumes/Notes backup")).is_none());
        }
    }

    #[test]
    fn current_drive_is_still_bound_after_back_and_forward_before_first_inventory() {
        let path = Path::new("/Volumes/Notes/Two");
        let mut saved = SavedTab::at(path);
        saved.volume = Some(disk());
        saved.back.push(SavedPlace::from_place(&Location::Folder(
            "/Local/Shared".into(),
        )));
        let persisted = serde_json::to_vec(&saved).unwrap();
        let saved: SavedTab = serde_json::from_slice(&persisted).unwrap();
        let restoring = saved.pending_volumes(false);
        assert!(saved.pending_volumes(true).is_empty());
        let Some(Location::Folder(home)) = saved.back[0].read() else {
            panic!("missing Back location")
        };
        assert!(remembered(&restoring, &home).is_none());
        assert_eq!(remembered(&restoring, path), Some(disk()));
    }
}
