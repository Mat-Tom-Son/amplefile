//! Both update paths ask about the same live work immediately before restart.
use amplefile_host::HostClient;
use std::{collections::BTreeSet, io, path::Path};

// Compare the identities too. Two Worker Chats can have identical folder
// names, and two runs of the same Automation have the same title.
#[derive(Default, Clone)]
pub(super) struct Review(Option<RunningWork>);

#[derive(Default, Clone)]
struct RunningWork {
    chats: std::collections::BTreeMap<(String, String), Option<String>>,
    #[cfg(target_os = "macos")]
    live_tasks: BTreeSet<uuid::Uuid>,
    automations: std::collections::BTreeMap<String, String>,
    #[cfg(target_os = "macos")]
    queued: std::collections::BTreeMap<String, String>,
}

impl Review {
    pub(super) fn read(state: &Path) -> Self {
        Self(RunningWork::read(state).ok())
    }

    pub(super) fn warning(&self) -> Option<String> {
        match &self.0 {
            Some(work) => work.warning(),
            None => Some("AmpleFile couldn’t check what’s running. Restarting stops active Worker Chats, AmpleFile Agent tasks and Automations. Queued messages are dropped.".into()),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn begin_update_shutdown(self, state: &Path) -> amplefile_host::HostResult<bool> {
        let work = self.0.unwrap_or_default();
        HostClient::begin_update_shutdown(
            state,
            work.live_tasks,
            amplefile_engine::RestartRuns {
                active: work.automations,
                queued: work.queued,
            },
        )
    }

    #[cfg(target_os = "macos")]
    pub(super) fn covers(&self, current: &Self) -> bool {
        match (&self.0, &current.0) {
            (Some(previous), Some(now)) => {
                now.chats.keys().all(|id| previous.chats.contains_key(id))
                    && now.live_tasks.is_subset(&previous.live_tasks)
                    && now.queued.keys().all(|id| previous.queued.contains_key(id))
                    && now
                        .automations
                        .keys()
                        .all(|id| previous.automations.contains_key(id))
            }
            (None, None) => true,
            (None, Some(now)) => now.warning().is_none(),
            (Some(_), None) => false,
        }
    }
}

impl RunningWork {
    fn read(state: &Path) -> io::Result<Self> {
        let host = HostClient::connect(state)?;
        let activity = host.worker_chat_activity()?;
        let registry = amplefile_core::Registry::load(state)?;
        #[cfg(target_os = "macos")]
        let live_tasks = activity
            .iter()
            .flat_map(|chat| chat.live_tasks.iter().copied())
            .collect();
        let chats = activity
            .into_iter()
            .filter(|chat| chat.running)
            .map(|chat| {
                let name = registry
                    .folders()
                    .iter()
                    .find(|folder| folder.id == chat.folder)
                    .map(|folder| folder.name.clone());
                ((chat.folder, chat.chat), name)
            })
            .collect();
        #[cfg(target_os = "macos")]
        let amplefile_engine::RestartRuns {
            active: automations,
            queued,
        } = host.restart_runs()?;
        #[cfg(not(target_os = "macos"))]
        let automations = host.automation_settings(None, None, false)?["automations"]
            .as_array()
            .ok_or_else(|| io::Error::other("Automation status unavailable."))?
            .iter()
            .filter_map(|a| {
                Some((
                    a["activeRunId"].as_str()?.to_owned(),
                    a["title"]
                        .as_str()
                        .unwrap_or("Untitled Automation")
                        .to_owned(),
                ))
            })
            .collect();
        Ok(Self {
            chats,
            #[cfg(target_os = "macos")]
            live_tasks,
            #[cfg(target_os = "macos")]
            queued,
            automations,
        })
    }

    fn warning(&self) -> Option<String> {
        let mut parts = Vec::new();
        let mut folders = BTreeSet::new();
        let mut workers = 0;
        let mut agent = false;
        for ((folder, _), name) in &self.chats {
            if folder == crate::agent::SCOPE {
                agent = true;
            } else {
                workers += 1;
                if let Some(name) = name {
                    folders.insert(name.as_str());
                }
            }
        }
        if workers > 0 {
            let mut chats = if workers == 1 {
                "1 Worker Chat is working".to_owned()
            } else {
                format!("{workers} Worker Chats are working")
            };
            if !folders.is_empty() {
                chats.push_str(&format!(
                    " ({})",
                    folders.into_iter().collect::<Vec<_>>().join(", ")
                ));
            }
            parts.push(chats);
        }
        if agent {
            parts.push("The AmpleFile Agent is working".into());
        }
        if !self.automations.is_empty() {
            parts.push(format!(
                "{} running ({})",
                if self.automations.len() == 1 {
                    "An Automation is"
                } else {
                    "Automations are"
                },
                self.automations
                    .values()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        #[cfg(target_os = "macos")]
        if !self.queued.is_empty() {
            let titles = self.queued.values().cloned().collect::<Vec<_>>().join(", ");
            parts.push(format!("Automations are queued ({titles})"));
        }
        (!parts.is_empty()).then(|| {
            format!(
                "{}. Restarting stops this work. Queued messages are dropped.",
                parts.join(". ")
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_restart_has_no_warning() {
        assert_eq!(RunningWork::default().warning(), None);
    }

    fn worker(id: &str, name: &str) -> ((String, String), Option<String>) {
        ((name.into(), id.into()), Some(name.into()))
    }

    fn agent() -> ((String, String), Option<String>) {
        ((crate::agent::SCOPE.into(), "chat".into()), None)
    }

    #[test]
    fn the_warning_counts_chats_but_names_each_folder_once() {
        let work = RunningWork {
            chats: [
                worker("one", "Archive"),
                worker("two", "Inbox"),
                worker("three", "Archive"),
                agent(),
            ]
            .into(),
            automations: [
                ("1".into(), "Weekly Tidy-Up".into()),
                ("2".into(), "Print Labels".into()),
            ]
            .into(),
            #[cfg(target_os = "macos")]
            live_tasks: BTreeSet::new(),
            #[cfg(target_os = "macos")]
            queued: Default::default(),
        };
        assert_eq!(
            work.warning().as_deref(),
            Some(
                "3 Worker Chats are working (Archive, Inbox). The AmpleFile Agent is working. Automations are running (Weekly Tidy-Up, Print Labels). Restarting stops this work. Queued messages are dropped."
            )
        );
    }

    #[test]
    fn each_type_of_work_warrants_an_independent_warning() {
        for (work, prefix) in [
            (
                RunningWork {
                    chats: [(("folder".into(), "chat".into()), None)].into(),
                    ..Default::default()
                },
                "1 Worker Chat is working.",
            ),
            (
                RunningWork {
                    chats: [agent()].into(),
                    ..Default::default()
                },
                "The AmpleFile Agent is working.",
            ),
            (
                RunningWork {
                    automations: [("1".into(), "Sort Receipts".into())].into(),
                    ..Default::default()
                },
                "An Automation is running (Sort Receipts).",
            ),
        ] {
            assert!(work.warning().unwrap().starts_with(prefix));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn restart_rechecks_newly_active_work_even_with_an_identical_description() {
        let idle = Review(Some(RunningWork::default()));
        let unknown = Review(None);
        let active = |chat: &str, run: &str| {
            Review(Some(RunningWork {
                chats: [worker(chat, "Inbox"), agent()].into(),
                live_tasks: [uuid::Uuid::from_u128(1)].into(),
                queued: Default::default(),
                automations: [(run.into(), "Weekly".into())].into(),
            }))
        };
        let original = active("1", "a");
        assert!(original.covers(&original));
        assert!(original.covers(&idle));
        assert!(!idle.covers(&original));
        assert!(!original.covers(&active("2", "a")));
        assert!(!original.covers(&active("1", "b")));
        let mut another = original.clone();
        another.0.as_mut().unwrap().live_tasks = [uuid::Uuid::from_u128(2)].into();
        assert_eq!(original.warning(), another.warning());
        assert!(!original.covers(&another));
        let mut queued = idle.clone();
        queued
            .0
            .as_mut()
            .unwrap()
            .queued
            .insert("a".into(), "Weekly".into());
        assert!(queued.warning().unwrap().contains("Weekly"));
        assert!(!queued.covers(&original));
        assert!(!unknown.covers(&queued));
        assert!(!idle.covers(&queued));
        assert!(unknown.covers(&unknown));
        assert!(unknown.covers(&idle));
        assert!(!unknown.covers(&original));
        assert!(!original.covers(&unknown));
        assert!(unknown.warning().is_some());
    }
}
