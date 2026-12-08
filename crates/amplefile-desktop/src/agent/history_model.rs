use super::*;
use amplefile_core::{ChatLifecycle, ChatSummary};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Utc};

pub(crate) struct HistoryRow {
    pub(crate) chat: ChatSummary,
    pub(crate) status: Option<&'static str>,
    pub(super) detail: String,
}

pub(super) struct DayGroup {
    pub(super) title: &'static str,
    pub(super) rows: Vec<HistoryRow>,
}

pub(super) struct Background {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) count: usize,
}

#[derive(Default)]
pub(super) struct Projection {
    pub(super) groups: Vec<DayGroup>,
    pub(super) background: Option<Background>,
    pub(super) show_draft: bool,
    pub(super) statuses: HashMap<String, &'static str>,
    day: Option<NaiveDate>,
    until: Option<DateTime<Utc>>,
}

impl FileManager {
    pub(crate) fn invalidate_agent_history(&mut self) {
        if let Some(history) = &mut self.agent_history {
            history.dirty = true;
        }
    }

    // Both GPUI and AccessKit consume the same snapshot for a given frame.
    pub(crate) fn prepare_agent_history(&mut self) {
        let Some(history) = &self.agent_history else {
            return;
        };
        let now = Utc::now();
        let today = now.with_timezone(&Local).date_naive();
        if !history.dirty
            && history.projection.day == Some(today)
            && history.projection.until.is_none_or(|until| now < until)
        {
            return;
        }

        let query = history.last_query.trim().to_lowercase();
        let mut groups: Vec<DayGroup> = Vec::new();
        let mut statuses = HashMap::new();
        let mut until = None;
        let mut active = 0;
        let mut newest = None;
        let mut question = false;
        let mut chats: Vec<_> = self
            .chat
            .chats
            .iter()
            .map(|chat| (chat, DateTime::parse_from_rfc3339(&chat.updated_at).ok()))
            .collect();
        chats.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        for (chat, at) in chats {
            let snoozed_until = chat
                .snoozed_until
                .as_deref()
                .and_then(|until| DateTime::parse_from_rfc3339(until).ok())
                .map(|until| until.with_timezone(&Utc))
                .filter(|until| *until > now);
            if let Some(expiry) = snoozed_until {
                until = Some(until.map_or(expiry, |previous: DateTime<Utc>| previous.min(expiry)));
            }

            let activity = history.activity.get(&chat.id);
            let branch = self.extras.branches.attention(SCOPE, &chat.id);
            let running = activity.is_some_and(|row| row.running) || branch.is_some();
            let status = if activity.is_some_and(|row| row.live_question)
                || branch == Some("Question · ")
            {
                Some("Question")
            } else if activity.is_some_and(|row| row.question) {
                Some("Needs Your Answer")
            } else if running {
                Some("Working")
            } else {
                match chat.lifecycle(now) {
                    ChatLifecycle::Archived => Some("Archived"),
                    ChatLifecycle::Snoozed => Some("Snoozed"),
                    ChatLifecycle::Active if self.agent_state.drafts_present.contains(&chat.id) => {
                        Some("Draft")
                    }
                    ChatLifecycle::Active => None,
                }
            };
            if let Some(status) = status {
                statuses.insert(chat.id.clone(), status);
            }
            if chat.id != self.chat.id && activity.is_some_and(|row| row.running) {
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
            }
        });
        let show_draft = "new chat".contains(&query) && self.agent_has_unsaved_draft();
        if let Some(history) = &mut self.agent_history {
            history.projection = Projection {
                groups,
                background,
                show_draft,
                statuses,
                day: Some(today),
                until,
            };
            history.dirty = false;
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
