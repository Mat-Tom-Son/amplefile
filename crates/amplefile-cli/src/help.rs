//! The public help is shared by Terminal, --help, and the JSON help envelope.
//! help.txt carries the Linux 0.4.1 help pages with the preview command name.
use crate::Cli;
use clap::CommandFactory;

const PAGES: &str = include_str!("help.txt");

fn page(name: &str) -> Option<&'static str> {
    PAGES
        .strip_prefix("@@ ")?
        .split("\n@@ ")
        .filter_map(|section| section.split_once('\n'))
        .find_map(|(topic, text)| (topic == name).then_some(text))
}

pub fn text(topic: &[String]) -> String {
    let topic = topic.join(" ").trim().to_lowercase();
    let (family, _) = topic.split_once(' ').unwrap_or((&topic, ""));
    if matches!(topic.as_str(), "requests checklist" | "automations restore") {
        let selected = topic
            .split_whitespace()
            .try_fold(Cli::command(), |command, part| {
                command.find_subcommand(part).cloned()
            });
        if let Some(mut selected) = selected {
            selected =
                selected.bin_name(format!("{} {topic}", amplefile_core::identity::CLI_COMMAND));
            return selected.render_long_help().to_string();
        }
    }
    let name = match topic.as_str() {
        "collaboration" => "collaborate",
        "request-id" => "receipts",
        "" => "root",
        "context" | "version" | "skill" | "search" | "collaborate" | "tasks" | "chats" => &topic,
        "tasks list" => "tasks",
        "chats list" => "chats",
        _ => match family {
            "chat" | "agent" | "jobs" | "worktrees" | "receipts" | "requests"
            | "connected-folders" | "files" | "history" | "automations" | "recently-deleted" => {
                family
            }
            _ => "root",
        },
    };
    page(name)
        .or_else(|| page("root"))
        .unwrap_or_default()
        .replace("{{preview_cli}}", amplefile_core::identity::CLI_COMMAND)
}

#[cfg(test)]
#[test]
fn automation_help_example_is_a_valid_proposal() -> std::io::Result<()> {
    let example = page("automations")
        .and_then(|help| {
            help.lines()
                .find(|line| line.starts_with(r#"{"kind":"amplefile.automation-proposal""#))
        })
        .ok_or_else(|| std::io::Error::other("Automation help is missing its proposal"))?;
    amplefile_engine::Automations::declaration(serde_json::from_str(example)?)?;
    Ok(())
}
