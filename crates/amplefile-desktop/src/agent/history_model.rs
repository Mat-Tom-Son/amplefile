use super::*;
use amplefile_core::ChatSummary;
use chrono::{DateTime, Datelike, Days, Local, NaiveDate};

pub(crate) struct HistoryRow {
    pub(crate) chat: ChatSummary,
    pub(crate) status: Option<&'static str>,
    pub(super) detail: String,
    pub(super) focus: gpui::FocusHandle,
}

pub(super) struct DayGroup {
    pub(super) title: &'static str,
    pub(super) rows: Vec<HistoryRow>,
}

pub(super) struct Background {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) count: usize,
    pub(super) status: &'static str,
}

#[derive(Default)]
pub(super) struct Projection {
    pub(super) groups: Vec<DayGroup>,
    pub(super) child_focus: HashMap<String, gpui::FocusHandle>,
    pub(super) background: Option<Background>,
    pub(super) show_draft: bool,
    pub(super) statuses: HashMap<String, &'static str>,
    day: Option<NaiveDate>,
}

impl FileManager {
    pub(crate) fn invalidate_agent_history(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        if std::mem::replace(&mut history.dirty, true) {
            return;
        }
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |view, cx| {
                view.refresh_agent_history(cx);
                cx.notify();
            });
        });
    }

    pub(crate) fn observe_agent_history_day(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        history.calendar = Some(cx.spawn(async move |view, cx| {
            loop {
                use chrono::TimeZone;
                let now = Local::now();
                let delay = now
                    .date_naive()
                    .succ_opt()
                    .and_then(|day| day.and_hms_opt(0, 0, 0))
                    .and_then(|midnight| Local.from_local_datetime(&midnight).earliest())
                    .and_then(|midnight| (midnight - now).to_std().ok())
                    .unwrap_or(std::time::Duration::from_secs(3600));
                cx.background_executor().timer(delay).await;
                if view
                    .update(cx, |view, cx| view.refresh_agent_history_day(cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub(crate) fn refresh_agent_history_day(&mut self, cx: &mut Context<Self>) {
        if self
            .chat
            .agent_history
            .as_ref()
            .is_some_and(|history| history.projection.day != Some(Local::now().date_naive()))
        {
            self.invalidate_agent_history(cx);
        }
    }

    fn refresh_agent_history(&mut self, cx: &mut Context<Self>) {
        let projection = self
            .chat
            .agent_history
            .as_ref()
            .map(|history| history.project(&self.chat, Local::now().date_naive(), cx));
        if let (Some(history), Some(projection)) = (&mut self.chat.agent_history, projection) {
            let before = history.edit_index();
            history.projection = projection;
            // Restored editing state can arrive before the asynchronous list.
            // Follow a relocated row, without snapping back on every refresh.
            if before != history.edit_index() {
                history.reveal_edit();
            }
            history.dirty = false;
        }
    }
}

impl History {
    fn project(
        &self,
        conversation: &ChatPanel,
        today: NaiveDate,
        cx: &mut Context<FileManager>,
    ) -> Projection {
        let previous: HashMap<_, _> = self
            .projection
            .groups
            .iter()
            .flat_map(|g| &g.rows)
            .map(|r| (r.chat.id.as_str(), &r.focus))
            .collect();
        let child_focus = conversation
            .branches
            .rows
            .iter()
            .filter(|child| child.folder == SCOPE)
            .map(|child| {
                let focus = self
                    .projection
                    .child_focus
                    .get(&child.chat)
                    .cloned()
                    .unwrap_or_else(|| cx.focus_handle().tab_stop(true));
                (child.chat.clone(), focus)
            })
            .collect();
        let query = self.last_query.trim().to_lowercase();
        let mut groups: Vec<DayGroup> = Vec::new();
        let mut statuses = HashMap::new();
        let mut active = 0;
        let mut newest = None;
        let mut question = false;
        let mut chats: Vec<_> = conversation
            .chats
            .iter()
            .map(|chat| (chat, DateTime::parse_from_rfc3339(&chat.updated_at).ok()))
            .collect();
        chats.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        for (chat, at) in chats {
            let activity = self.activity.get(&chat.id);
            let branch = conversation.branches.attention(SCOPE, &chat.id);
            let running = activity.is_some_and(|row| row.running) || branch.is_some();
            let status = if activity.is_some_and(|row| row.live_question)
                || branch == Some(crate::child_chats::Attention::Question)
            {
                Some("Question")
            } else if activity.is_some_and(|row| row.question) {
                Some("Needs Your Answer")
            } else if running {
                Some("Working")
            } else if chat.archived_at.is_some() {
                Some("Archived")
            } else if conversation.agent_state.drafts_present.contains(&chat.id) {
                Some("Draft")
            } else {
                None
            };
            if let Some(status) = status {
                statuses.insert(chat.id.clone(), status);
            }
            if chat.id != conversation.id
                && (running || matches!(status, Some("Question" | "Needs Your Answer")))
            {
                active += 1;
                newest.get_or_insert(chat);
                question |= matches!(status, Some("Question" | "Needs Your Answer"));
            }
            if !chat.title.to_lowercase().contains(&query) {
                continue;
            }
            let local = at.map(|at| at.with_timezone(&Local));
            let title = recency(local.as_ref().map(DateTime::date_naive), today);
            let date = local
                .as_ref()
                .map_or_else(String::new, |at| date_label(at, today));
            let detail = match status {
                Some(status) if date.is_empty() => status.to_owned(),
                Some(status) => format!("{date} · {status}"),
                None => date,
            };
            let row = HistoryRow {
                focus: previous
                    .get(chat.id.as_str())
                    .map(|focus| (*focus).clone())
                    .unwrap_or_else(|| cx.focus_handle().tab_stop(true)),
                chat: chat.clone(),
                status,
                detail,
            };
            if let Some(group) = groups.iter_mut().find(|group| group.title == title) {
                group.rows.push(row);
            } else {
                groups.push(DayGroup {
                    title,
                    rows: vec![row],
                });
            }
        }

        let background = newest.map(|chat| {
            let name = if active == 1 {
                chat.title.clone()
            } else {
                format!("{active} chats")
            };
            let status = if question { "Question" } else { "Working" };
            Background {
                id: chat.id.clone(),
                label: format!("{name} · {status}"),
                count: active,
                status,
            }
        });
        let show_draft = ("new chat".contains(&query) || "draft".contains(&query))
            && conversation
                .agent_state
                .has_unsaved_draft(&conversation.chats);
        Projection {
            groups,
            child_focus,
            background,
            show_draft,
            statuses,
            day: Some(today),
        }
    }
}

fn recency(day: Option<NaiveDate>, today: NaiveDate) -> &'static str {
    let monday = today.checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()));
    let last_monday = monday.and_then(|monday| monday.checked_sub_days(Days::new(7)));
    match day {
        Some(day) if day == today => "Today",
        Some(day) if day.checked_add_days(Days::new(1)) == Some(today) => "Yesterday",
        Some(day) if monday.is_some_and(|monday| day >= monday) => "Earlier This Week",
        Some(day) if last_monday.is_some_and(|monday| day >= monday) => "Last Week",
        _ => "Older",
    }
}

fn date_label(updated: &DateTime<Local>, today: NaiveDate) -> String {
    let days = today.signed_duration_since(updated.date_naive()).num_days();
    let pattern = if (0..=1).contains(&days) {
        "%-I:%M %p"
    } else if updated.year() == today.year() {
        "%b %-d"
    } else {
        "%b %-d, %Y"
    };
    updated.format(pattern).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_release_recency_boundaries() {
        let date = |year, month, day| {
            NaiveDate::from_ymd_opt(year, month, day).expect("Valid fixture date")
        };
        let today = date(2026, 12, 9);
        for (day, label) in [
            (date(2026, 12, 9), "Today"),
            (date(2026, 12, 8), "Yesterday"),
            (date(2026, 12, 7), "Earlier This Week"),
            (date(2026, 12, 6), "Last Week"),
            (date(2026, 11, 30), "Last Week"),
            (date(2026, 11, 29), "Older"),
            (date(2025, 12, 9), "Older"),
        ] {
            assert_eq!(recency(Some(day), today), label);
        }
        assert_eq!(recency(None, today), "Older");
        // Yesterday crosses the week boundary on a Monday.
        assert_eq!(
            recency(Some(date(2026, 12, 6)), date(2026, 12, 7)),
            "Yesterday"
        );
    }
}
