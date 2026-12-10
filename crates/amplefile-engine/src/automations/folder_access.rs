//! Reserve folder removals and update the Automations that reference those folders.
use super::*;
use amplefile_core::RecoverPoison;

impl Automations {
    fn busy_folder(state: &State, folder: &str) -> bool {
        state.removing.contains(folder) || state.active.values().any(|a| a.folders.contains(folder))
    }
    pub(super) fn check_removing(state: &State, declaration: &Value) -> crate::EngineResult<()> {
        if referenced(declaration)
            .into_iter()
            .any(|id| state.removing.contains(id))
        {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                "A referenced Connected Folder is being removed.",
            ));
        }
        Ok(())
    }
    pub fn has_unsettled_work(&self, folder: &str) -> bool {
        Self::busy_folder(&lock(&self.inner.state), folder)
    }
    /// Fence an external destructive act through its effect. An Automation
    /// cannot reserve the affected folder in the middle of the operation.
    pub fn while_folder_idle<T>(
        &self,
        folder: &str,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::EngineResult<T> {
        self.while_folders_idle(&[folder.to_owned()], effect)
    }
    /// Reserve the registration through drain, removal, and suspension.
    /// The host takes its work fence only after the Automation runs settle.
    pub fn with_folder_removal<T>(
        &self,
        id: &str,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::EngineResult<T> {
        let _reservation;
        {
            let mut state = lock(&self.inner.state);
            if !state.removing.insert(id.to_owned()) {
                return Err(crate::EngineError::with_kind(
                    io::ErrorKind::WouldBlock,
                    "This Connected Folder is already being removed.",
                ));
            }
            _reservation = FolderRemoval { service: self, id };
            state.watch_epoch = state.watch_epoch.wrapping_add(1);
            for run in state.active.values().filter(|run| run.folders.contains(id)) {
                // The hop executor owns its turn and drains it after seeing Stop.
                run.cancel.store(true, Ordering::Release);
            }
            drop(
                self.inner
                    .drained
                    .wait_while(state, |state| {
                        state.active.values().any(|run| run.folders.contains(id))
                    })
                    .recover_poison(),
            );
        }
        let name = Registry::load(&self.inner.root)
            .ok()
            .and_then(|registry| registry.select(id).ok().map(|folder| folder.name.clone()));
        let outcome = effect()?;
        let mut st = lock(&self.inner.state);
        self.cancel_queued(
            &mut st,
            |run| run.folders.iter().any(|folder| folder == id),
            "Automation registration changed before this run could start.",
        );
        let mut next = st.file.clone();
        let mut missing = vec![];
        for r in next["automations"]
            .as_array_mut()
            .ok_or_else(|| invalid("Invalid Automation registry."))?
            .iter_mut()
            .filter(|r| r["health"] == "enabled" && referenced(&r["declaration"]).contains(id))
        {
            let automation = field(&r["declaration"], "id")?.to_owned();
            r["health"] = "suspended".into();
            r["suspension"] = json!({
                "at": stamp(now()),
                "missingConnectedFolderIds": [id],
                "reRegisteredConnectedFolderIds": []
            });
            if let Some(name) = &name {
                r["suspension"]["reason"] = format!("{name} is no longer available. Review the automation before turning it on again.").into();
            }
            self.append(json!({
                "scope": "automation",
                "outcome": "suspended",
                "automationId": automation,
                "digest": r["digest"]
            }))?;
            missing.push(automation);
        }
        if !missing.is_empty() {
            self.save(&next)?;
            st.file = next;
            for k in missing {
                st.watch.remove(&k);
                let trigger = &record(&st.file, &k)?["declaration"]["trigger"];
                if trigger["kind"] == "files-changed" && trigger["connectedFolder"] == id {
                    self.retire_folder_snapshot(&k, trigger);
                }
            }
        }
        Ok(outcome)
    }
    fn retire_folder_snapshot(&self, id: &str, trigger: &Value) {
        if let Err(error) = saved_snapshot::Saved::new(&self.inner.root, id, trigger)
            .and_then(|saved| saved.remove())
        {
            eprintln!(
                "AmpleFile could not remove the Automation folder snapshot for {id}: {error}"
            );
        }
    }

    pub fn note_folder_registered(&self, folder: &str) -> crate::EngineResult<()> {
        self.ensure_operational()?;
        let mut state = lock(&self.inner.state);
        let mut next = state.file.clone();
        let mut notes = Vec::new();
        for row in next["automations"].as_array_mut().into_iter().flatten() {
            if row["health"] != "suspended"
                || !row["suspension"]["missingConnectedFolderIds"]
                    .as_array()
                    .is_some_and(|missing| missing.iter().any(|value| value == folder))
            {
                continue;
            }
            let returned = &mut row["suspension"]["reRegisteredConnectedFolderIds"];
            let mut ids: BTreeSet<String> = returned
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            if ids.insert(folder.into()) {
                *returned = json!(ids);
                notes.push(json!({
                    "scope":"automation","outcome":"re-registered",
                    "automationId":row["declaration"]["id"],"digest":row["digest"],
                    "missingConnectedFolderIds":[folder],
                    "detail":"The missing Connected Folder was re-registered with preserved identity. The automation stays suspended; turning it on again is a fresh enablement."
                }));
            }
        }
        if !notes.is_empty() {
            self.save(&next)?;
            state.file = next;
            for note in notes {
                let _ = self.append(note);
            }
        }
        Ok(())
    }

    pub fn while_folders_idle<T>(
        &self,
        folder_ids: &[String],
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::EngineResult<T> {
        let state = lock(&self.inner.state);
        if let Some(message) = folder_ids
            .iter()
            .find_map(|folder| files_hop_blocker(&state, folder))
        {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                message,
            ));
        }
        let result = effect();
        drop(state);
        result.map_err(Into::into)
    }

    /// Supply a refusal for the first folder reserved for removal or an Automation.
    pub fn with_idle_folders<T>(
        &self,
        folder_ids: &[String],
        refusal: impl FnOnce(&str, bool) -> io::Error,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::EngineResult<T> {
        self.with_idle_check(
            folder_ids,
            |state, folder| refusal(folder, state.removing.contains(folder)),
            effect,
        )
    }

    fn with_idle_check<T>(
        &self,
        folder_ids: &[String],
        refusal: impl FnOnce(&State, &str) -> io::Error,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::EngineResult<T> {
        let state = lock(&self.inner.state);
        if let Some(folder) = folder_ids
            .iter()
            .find(|folder| Self::busy_folder(&state, folder))
        {
            return Err(refusal(&state, folder).into());
        }
        let result = effect();
        drop(state);
        result.map_err(Into::into)
    }
}

fn files_hop_blocker(state: &State, folder: &str) -> Option<String> {
    if state.removing.contains(folder) {
        return Some("Wait for the current capability change to finish.".into());
    }
    let (id, run, target) = state
        .active
        .iter()
        .filter_map(|(id, run)| {
            let target = record(&state.file, &run.automation)
                .ok()
                .filter(|row| row["digest"] == run.digest)
                .and_then(|row| declares_files_hop(&row["declaration"]["steps"], folder));
            (target != Some(false)).then_some((id, run, target))
        })
        .min_by_key(|(id, _, _)| *id)?;
    let label = format!("automation run {id} (automation {})", run.automation);
    Some(if target.is_some() {
        format!(
            "Wait for the running {label} to finish before restoring: it declares a files hop into this Connected Folder."
        )
    } else {
        format!(
            "Wait for the running {label} to finish before restoring: its files-hop targets could not be verified."
        )
    })
}

fn declares_files_hop(steps: &Value, folder: &str) -> Option<bool> {
    let mut targeted = false;
    for step in steps.as_array()? {
        match step["kind"].as_str()? {
            "files" => targeted |= step["toConnectedFolder"].as_str()? == folder,
            "chat" | "agent" => {}
            _ => return None,
        }
    }
    Some(targeted)
}

struct FolderRemoval<'a> {
    service: &'a Automations,
    id: &'a str,
}
impl Drop for FolderRemoval<'_> {
    fn drop(&mut self) {
        lock(&self.service.inner.state).removing.remove(self.id);
        self.service.drain_queue();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_and_agent_steps_do_not_imply_a_files_hop() {
        let steps = json!([
            {"kind":"chat","connectedFolder":"work"},
            {"kind":"agent","message":"Review"},
            {"kind":"files","fromConnectedFolder":"work","toConnectedFolder":"archive"}
        ]);
        assert_eq!(declares_files_hop(&steps, "work"), Some(false));
        assert_eq!(declares_files_hop(&steps, "archive"), Some(true));
    }
}
