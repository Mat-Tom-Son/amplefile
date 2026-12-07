use super::*;
use amplefile_engine::limits::*;

fn mib(n: usize) -> String {
    format!("{} MiB", n / (1024 * 1024))
}
fn group(name: &'static str, entries: Vec<(&'static str, String)>) -> Div {
    let mut panel = col()
        .mt_2()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name));
    for (label, value) in entries {
        panel = panel.child(row().justify_between().child(label).child(note(value)));
    }
    panel
}
impl Settings {
    pub(super) fn limits(&self, cx: &Context<Self>) -> Div {
        let mut panel = col().mt_3().child(
            Button::new("show-automation-limits")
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
        let enabled = self.data["continuationsEnabled"].as_bool().unwrap_or(true);
        panel = panel
            .child(group(
                "Requests",
                vec![
                    (
                        "A question a Worker or the AmpleFile Agent asks",
                        mib(QUESTION_BYTES),
                    ),
                    ("An answer you give", mib(ANSWER_BYTES)),
                    ("A result summary", mib(SUMMARY_BYTES)),
                    ("Result Details", mib(RESULT_DATA_BYTES)),
                    ("Kept for", format!("{REQUEST_RETENTION_DAYS} days")),
                ],
            ))
            .child(
                row().justify_between().child("Follow-up turns").child(
                    Button::new("request-continuations")
                        .label(if enabled { "On" } else { "Off" })
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.act(ManagementAct::SetContinuations { enabled: !enabled }, cx)
                        })),
                ),
            )
            .child(group(
                "Background Jobs",
                vec![
                    (
                        "Background jobs running on this computer",
                        RUNNING_JOBS.to_string(),
                    ),
                    ("A job’s command", mib(COMMAND_BYTES)),
                    (
                        "Output kept for one job",
                        format!("{} MiB", 2 * OUTPUT_SEGMENT_BYTES / (1024 * 1024)),
                    ),
                    (
                        "Output a Worker reads at once",
                        format!("{JOB_READ_LINES} lines or {} KiB", JOB_READ_BYTES / 1024),
                    ),
                ],
            ))
            .child(group(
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
            ))
            .child(
                Button::new("limits-recently-deleted")
                    .label("Recently Deleted")
                    .on_click(cx.listener(|s, _, _, cx| s.load(Page::RecentlyDeleted, false, cx))),
            );
        panel
    }
}
