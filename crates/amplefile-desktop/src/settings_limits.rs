use super::*;
use crate::semantics;
use accesskit::Role;
use amplefile_engine::limits::*;

fn mib(n: usize) -> String {
    format!("{} MiB", n / (1024 * 1024))
}
fn group(name: &'static str, entries: Vec<(&'static str, String)>) -> impl IntoElement {
    let mut panel = col()
        .mt_2()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name));
    for (i, (label, value)) in entries.into_iter().enumerate() {
        panel = panel.child(semantics::text(
            (name, i),
            format!("{label}, {value}"),
            row().justify_between().child(label).child(note(value)),
        ));
    }
    Description::new(name, Role::Group, name).wrap(panel)
}
fn groups() -> [(&'static str, Vec<(&'static str, String)>); 4] {
    [
        (
            "Requests",
            vec![
                ("Model spending for one request", "No limit".into()),
                (
                    "A question a Worker or the AmpleFile Agent asks",
                    mib(QUESTION_BYTES),
                ),
                ("An answer you give", mib(ANSWER_BYTES)),
                ("A result summary", mib(SUMMARY_BYTES)),
                ("Result Details", mib(RESULT_DATA_BYTES)),
                ("Kept for", format!("{REQUEST_RETENTION_DAYS} days")),
            ],
        ),
        (
            "Background Jobs",
            vec![
                (
                    "How long a job runs",
                    "No limit unless the job sets one".into(),
                ),
                (
                    "Background jobs running on this computer",
                    RUNNING_JOBS.to_string(),
                ),
                (
                    "Kept for",
                    format!("{REQUEST_RETENTION_DAYS} days after a job ends"),
                ),
                ("A job's command", mib(COMMAND_BYTES)),
                (
                    "Output kept for one job",
                    format!(
                        "{} GiB, the newest part",
                        2 * OUTPUT_SEGMENT_BYTES / (1024 * 1024 * 1024)
                    ),
                ),
                (
                    "Output a Worker reads at once",
                    format!("{JOB_READ_LINES} lines or {} KiB", JOB_READ_BYTES / 1024),
                ),
            ],
        ),
        (
            "Automations",
            vec![
                ("Automation runs at once", RUNNING_AUTOMATIONS.to_string()),
                ("Message a step sends", mib(DECLARED_MESSAGE_BYTES)),
                (
                    "Message after filled-in details",
                    mib(RESOLVED_MESSAGE_BYTES),
                ),
                (
                    "One filled-in detail",
                    format!(
                        "{}, up to {PLACEHOLDER_ITEMS} items",
                        mib(PLACEHOLDER_BYTES)
                    ),
                ),
            ],
        ),
        (
            "Recently Deleted",
            vec![("Kept for", "30 days unless you change it".into())],
        ),
    ]
}

impl Settings {
    pub(super) fn limits(&self, cx: &Context<Self>) -> Div {
        let open = self.limits_open;
        let mut panel = col().mt_3().items_start().child(
            Button::new("show-automation-limits")
                .accessible_as(Role::Button, "Limits")
                .accessible_properties(move |node| node.set_expanded(open))
                .small()
                .compact()
                .ghost()
                .label(if self.limits_open {
                    "▾ Limits"
                } else {
                    "▸ Limits"
                })
                .on_click(cx.listener(|s, _, _, cx| {
                    s.limits_open = !s.limits_open;
                    cx.notify()
                })),
        );
        if !self.limits_open {
            return panel;
        }
        let mut groups = groups();
        let enabled = self.data["continuationsEnabled"].as_bool().unwrap_or(true);
        panel = panel
            .child(group(groups[0].0, std::mem::take(&mut groups[0].1)))
            .child(settings_heading("Continuations"))
            .child(
                row()
                    .justify_between()
                    .child("Continue requests when handed-out work or background jobs finish")
                    .child(
                        Button::new("request-continuations")
                            .accessible_as(Role::Switch, "Continuations")
                            .accessible_properties(move |node| node.set_toggled(enabled.into()))
                            .label(if enabled { "On" } else { "Off" })
                            .disabled(self.busy)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.act(ManagementAct::SetContinuations { enabled: !enabled }, cx)
                            })),
                    ),
            )
            .child(group(groups[1].0, std::mem::take(&mut groups[1].1)))
            .child(group(groups[2].0, std::mem::take(&mut groups[2].1)))
            .child(group(groups[3].0, std::mem::take(&mut groups[3].1)))
            .child(
                Button::new("limits-recently-deleted")
                    .label("Open Recently Deleted")
                    .accessible()
                    .on_click(cx.listener(|s, _, _, cx| s.load(Page::RecentlyDeleted, false, cx))),
            );
        panel
    }
}
