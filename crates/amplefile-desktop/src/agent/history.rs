use super::*;
use amplefile_core::ChatSummary;
use amplefile_engine::WorkerChatActivity;
use amplefile_host::{ManagementAct, Surface};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use gpui_component::input::{InputEvent, InputState};

const SEEN: &str = "native-window/agent-replies-seen.json";

pub(crate) struct History {
    pub(crate) query: Entity<InputState>,
    pub(super) last_query: String,
    pub(crate) open: bool,
    pub(crate) rename: Entity<InputState>,
    pub(crate) editing: Option<Edit>,
    pub(crate) busy: bool,
    list_epoch: u64,
    pub(crate) error: Option<String>,
    pub(super) activity: HashMap<String, WorkerChatActivity>,
    seen: SeenReplies,
    observation: Option<gpui::Task<()>>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(crate) enum Edit {
    Menu(String),
    Rename(String),
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SeenReplies {
    baseline: String,
    chats: HashMap<String, String>,
}

impl History {
    pub(crate) fn new(state: &Path, w: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let mut seen: SeenReplies = preferences::read(&state.join(SEEN))
            .ok()
            .flatten()
            .unwrap_or_default();
        if seen.baseline.is_empty() {
            seen.baseline = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let _ = preferences::write(&state.join(SEEN), &seen);
        }
        let query = cx.new(|cx| InputState::new(w, cx).placeholder("Search Chats"));
        let rename = cx.new(|cx| InputState::new(w, cx).placeholder("Chat Title"));
        cx.subscribe_in(&query, w, |this, input, event, _, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(history) = &mut this.agent_history
                && input.read(cx).value().as_ref() != history.last_query
            {
                history.last_query = input.read(cx).value().to_string();
                history.editing = None;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&rename, w, |this, _, event, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some(Edit::Rename(id)) =
                    this.agent_history.as_ref().and_then(|h| h.editing.as_ref())
            {
                let id = id.clone();
                this.submit_agent_rename(id, w, cx);
            }
        })
        .detach();
        Self {
            query,
            last_query: String::new(),
            open: false,
            rename,
            editing: None,
            busy: false,
            list_epoch: 0,
            error: None,
            activity: HashMap::new(),
            seen,
            observation: None,
        }
    }
}

pub(super) struct DayGroup<'a> {
    pub(super) title: String,
    pub(super) chats: Vec<&'a ChatSummary>,
}

pub(super) fn groups<'a>(
    chats: &'a [ChatSummary],
    query: &str,
    today: NaiveDate,
) -> Vec<DayGroup<'a>> {
    let query = query.trim().to_lowercase();
    let mut matching: Vec<_> = chats
        .iter()
        .filter(|chat| chat.title.to_lowercase().contains(&query))
        .map(|chat| (chat, DateTime::parse_from_rfc3339(&chat.updated_at).ok()))
        .collect();
    matching.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let monday = today.checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()));
    let last_monday = monday.and_then(|monday| monday.checked_sub_days(Days::new(7)));
    let mut groups = Vec::<DayGroup<'a>>::new();
    for (chat, at) in matching {
        let day = at.map(|at| at.with_timezone(&Local).date_naive());
        let title = match day {
            Some(day) if day == today => "Today",
            Some(day) if day.checked_add_days(Days::new(1)) == Some(today) => "Yesterday",
            Some(day) if monday.is_some_and(|monday| day >= monday) => "Earlier This Week",
            Some(day) if last_monday.is_some_and(|monday| day >= monday) => "Last Week",
            _ => "Older",
        };
        if let Some(group) = groups.iter_mut().find(|group| group.title == title) {
            group.chats.push(chat);
        } else {
            groups.push(DayGroup {
                title: title.into(),
                chats: vec![chat],
            });
        }
    }
    groups
}

impl FileManager {
    pub(crate) fn agent_filtered_chats<'a>(&'a self, cx: &App) -> Vec<&'a ChatSummary> {
        let Some(history) = &self.agent_history else {
            return Vec::new();
        };
        groups(
            &self.chat.chats,
            &history.query.read(cx).value(),
            Local::now().date_naive(),
        )
        .into_iter()
        .flat_map(|group| group.chats)
        .collect()
    }

    pub(crate) fn agent_history_escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(history) = &mut self.agent_history {
            if history.busy {
                return;
            }
            if history.editing.take().is_some() {
                history.query.update(cx, |input, cx| input.focus(w, cx));
                cx.notify();
                return;
            }
            if !history.query.read(cx).value().trim().is_empty() {
                history.query.update(cx, |input, cx| {
                    input.set_value("", w, cx);
                    input.focus(w, cx);
                });
                return;
            }
        }
        self.toggle_agent_chats(w, cx);
    }

    pub(crate) fn toggle_agent_chats(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.busy {
            return;
        }
        history.open = !history.open;
        history.editing = None;
        if history.open {
            history.query.update(cx, |input, cx| {
                input.set_value("", w, cx);
                input.focus(w, cx);
            });
            self.refresh_chat_list(cx);
        } else {
            self.chat.input.update(cx, |input, cx| input.focus(w, cx));
            self.mark_agent_reply_seen();
        }
        cx.notify();
    }

    pub(crate) fn select_agent_chat(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.agent_send_pending() {
            return;
        }
        if let Some(history) = &mut self.agent_history {
            if history.busy {
                return;
            }
            history.open = false;
            history.editing = None;
        }
        self.open_chat(id, w, cx);
        self.mark_agent_reply_seen();
    }

    pub(crate) fn read_agent_chat_list(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.busy {
            return;
        }
        history.list_epoch += 1;
        let epoch = history.list_epoch;
        let root = self.state.join("management");
        let read = cx
            .background_executor()
            .spawn(async move { amplefile_core::list_chats(&root) });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                let Some(history) = &mut view.agent_history else {
                    return;
                };
                if history.list_epoch != epoch {
                    return;
                }
                match result {
                    Ok(chats) => {
                        if history.editing.is_none() {
                            history.error = None;
                        }
                        view.chat.chats = chats;
                    }
                    Err(error) => history.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn observe_agent_activity(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.observation.is_some() {
            return;
        }
        let state = self.state.clone();
        history.observation = Some(cx.spawn(async move |view, cx| {
            let setup = cx
                .background_executor()
                .spawn(async move {
                    let host = HostClient::connect(&state)?;
                    let watch =
                        crate::folder_watch::Subscription::open(state.join("requests"), false)?;
                    Ok::<_, std::io::Error>((host, watch))
                })
                .await;
            let Ok((host, watch)) = setup else { return };
            loop {
                let client = host.clone();
                let rows = cx
                    .background_executor()
                    .spawn(async move { client.worker_chat_activity() })
                    .await;
                if view
                    .update(cx, |view, cx| {
                        if let (Some(history), Ok(rows)) = (&mut view.agent_history, rows) {
                            history.activity = rows
                                .into_iter()
                                .filter(|row| row.folder == SCOPE)
                                .map(|row| (row.chat.clone(), row))
                                .collect();
                            let missing = history.activity.keys().any(|id| {
                                !view.chat.chats.iter().any(|chat| &chat.id == id)
                                    && history
                                        .activity
                                        .get(id)
                                        .is_some_and(|activity| activity.working)
                            });
                            view.mark_agent_reply_seen();
                            if missing {
                                view.read_agent_chat_list(cx);
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
                if watch.changed_children().await.is_err() {
                    return;
                }
            }
        }));
    }

    fn mark_agent_reply_seen(&mut self) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.open || self.chat.child.is_some() {
            return;
        }
        if let Some(at) = history
            .activity
            .get(&self.chat.id)
            .and_then(|activity| activity.replied_at.as_ref())
        {
            let seen = history.seen.chats.entry(self.chat.id.clone()).or_default();
            if at > seen {
                seen.clone_from(at);
                let _ = preferences::write(&self.state.join(SEEN), &history.seen);
            }
        }
    }

    pub(crate) fn agent_chat_status(&self, id: &str) -> Option<&'static str> {
        let history = self.agent_history.as_ref()?;
        let activity = history.activity.get(id);
        let branch = self.extras.branches.attention(SCOPE, id);
        if activity.is_some_and(|row| row.question) || branch == Some("Question · ") {
            Some("Question")
        } else if activity.is_some_and(|row| row.working)
            || branch.is_some()
            || self.chat.id == id && self.chat.running().is_some()
        {
            Some("Working")
        } else if activity
            .and_then(|row| row.replied_at.as_ref())
            .is_some_and(|at| at > history.seen.chats.get(id).unwrap_or(&history.seen.baseline))
        {
            Some("New Reply")
        } else {
            None
        }
    }

    pub(crate) fn toggle_agent_chat_actions(&mut self, id: String, cx: &mut Context<Self>) {
        if self.agent_chat_status(&id) == Some("Working") {
            return;
        }
        if let Some(history) = &mut self.agent_history
            && history.open
            && !history.busy
        {
            history.editing = match &history.editing {
                Some(Edit::Menu(open)) if open == &id => None,
                _ => Some(Edit::Menu(id)),
            };
            cx.notify();
        }
    }

    pub(crate) fn delete_agent_chat(&mut self, id: String, w: &Window, cx: &mut Context<Self>) {
        self.edit_agent_chat(ManagementAct::DeleteAgentChat { chat: id }, w, cx);
    }

    pub(crate) fn begin_agent_rename(
        &mut self,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if let Some(chat) = self.chat.chats.iter().find(|chat| chat.id == id) {
            history.editing = Some(Edit::Rename(id));
            history.rename.update(cx, |input, cx| {
                input.set_value(chat.title.clone(), w, cx);
                input.focus(w, cx);
            });
            cx.notify();
        }
    }

    pub(crate) fn submit_agent_rename(
        &mut self,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = &self.agent_history else {
            return;
        };
        let title = history.rename.read(cx).value().to_string();
        self.edit_agent_chat(ManagementAct::RenameAgentChat { chat: id, title }, w, cx);
    }

    fn edit_agent_chat(&mut self, act: ManagementAct, w: &Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.busy || self.agent_state.sending {
            return;
        }
        history.busy = true;
        history.list_epoch += 1;
        history.error = None;
        let deleting = match &act {
            ManagementAct::DeleteAgentChat { chat } => Some(chat.clone()),
            _ => None,
        };
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.management(Uuid::new_v4(), act, Surface::Popover)?;
            amplefile_core::list_chats(&state.join("management"))
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, w, cx| {
                let Some(history) = &mut view.agent_history else {
                    return;
                };
                history.busy = false;
                match result {
                    Ok(chats) => {
                        history.editing = None;
                        history.query.update(cx, |input, cx| input.focus(w, cx));
                        view.chat.chats = chats;
                        if let Some(deleted) = deleting {
                            view.drafts.remove(&(SCOPE.into(), deleted.clone()));
                            view.agent_state.drafts_present.remove(&deleted);
                            if view.chat.id == deleted {
                                view.chat.clear_conversation(w, cx);
                                view.chat.id.clear();
                                view.new_agent_chat(w, cx);
                                view.toggle_agent_chats(w, cx);
                            }
                        }
                    }
                    Err(error) => history.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{LocalResult, TimeZone};

    #[test]
    fn search_uses_release_recency_groups_in_local_time_and_keeps_recency_order() {
        let Some(today) = NaiveDate::from_ymd_opt(2026, 12, 9) else {
            return;
        };
        let chats: Vec<_> = [
            (2, "Old plan"),
            (8, "Trip"),
            (9, "New Plan"),
            (7, "Week plan"),
            (1, "Linked plan"),
        ]
        .into_iter()
        .map(|(day, title)| {
            let LocalResult::Single(date) = Local.with_ymd_and_hms(2026, 12, day, 12, 0, 0) else {
                panic!("Expected an unambiguous local noon");
            };
            ChatSummary {
                id: day.to_string(),
                title: title.into(),
                created_at: date.to_rfc3339(),
                updated_at: date.to_rfc3339(),
                archived_at: None,
                snoozed_until: None,
            }
        })
        .collect();
        let actual: Vec<_> = groups(&chats, "  PLAN ", today)
            .into_iter()
            .map(|group| {
                (
                    group.title,
                    group
                        .chats
                        .into_iter()
                        .map(|chat| chat.id.as_str())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("Today".into(), vec!["9"]),
                ("Earlier This Week".into(), vec!["7"]),
                ("Last Week".into(), vec!["2", "1"])
            ]
        );
        assert!(groups(&chats, "missing", today).is_empty());
    }
}
