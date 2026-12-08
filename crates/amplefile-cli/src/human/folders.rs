use super::{folder_label, get, rows};
use serde_json::Value;

pub(super) fn connected_folder(command: &str, data: &Value) -> String {
    let folder = &data["connectedFolder"];
    let label = folder_label(folder);
    let root = get(folder, "connectedFolderRoot");
    match command {
        "create" | "register" => format!("Connected Folder {label} — {root}"),
        "rename" => format!(
            "Renamed Connected Folder {label} (was \"{}\").",
            get(data, "priorName"),
        ),
        "unregister" => {
            let cleanup = if data["cleanupPending"] == true {
                "\nSome cleanup is still pending; AmpleFile finishes it on the next start."
            } else {
                ""
            };
            format!(
                "Unregistered {} Connected Folder {label}. The folder remains at {root} with its portable .amplefile identity; register it again to restore it.{cleanup}",
                get(data, "storage"),
            )
        }
        "delete" => {
            let cleanup = if data["cleanupPending"] == true {
                " Final cleanup completes at the next start."
            } else {
                ""
            };
            let recovery = &data["recentlyDeleted"];
            if recovery.is_object() {
                format!(
                    "Deleted {label}. Its folder is in Recently Deleted until {}; put it back with 'recently-deleted restore --entry {}'.{cleanup}",
                    get(recovery, "restoreBy"),
                    get(recovery, "entryId"),
                )
            } else {
                format!("Deleted the managed folder of {label}.{cleanup}")
            }
        }
        "appearance.apply" => {
            let prior = if data["priorAppearanceRef"].is_string() {
                format!("was {}", get(data, "priorAppearanceRef"))
            } else {
                "was the default appearance".into()
            };
            format!(
                "Applied appearance proposal \"{}\" to {label} ({prior}). Undo it with 'connected-folders appearance undo'.",
                get(data, "proposalName"),
            )
        }
        "appearance.reset" if data["changed"] == false => {
            format!("{label} already uses the default appearance.")
        }
        "appearance.reset" => format!(
            "Reset {label} to the default appearance (was {}). Undo it with 'connected-folders appearance undo'.",
            get(data, "priorAppearanceRef"),
        ),
        "appearance.undo" => {
            let restored = if data["restoredAppearanceRef"].is_string() {
                get(data, "restoredAppearanceRef")
            } else {
                "the default appearance".into()
            };
            format!(
                "Restored {label} to {restored}. Running 'connected-folders appearance undo' again swaps back."
            )
        }
        "role.show" => role(data, &label),
        "role.set" if data["changed"] == false => format!("{label} already has that Role."),
        "role.set" => format!(
            "Saved the Role of {label} in .amplefile/role.json. The receipt keeps the previous Role."
        ),
        "role.clear" if data["changed"] == false => format!("{label} has no Role to clear."),
        "role.clear" => {
            format!("Cleared the Role of {label}. The receipt keeps the previous Role.")
        }
        "worker.show" => worker(data, &label),
        "worker.model" => format!(
            "Saved {} as the default for new Chats in {label}.",
            model(&data["model"]),
        ),
        "worker.instructions" if get(data, "instructions").is_empty() => {
            format!("Cleared Worker Instructions for {label}.")
        }
        "worker.instructions" => format!("Saved Worker Instructions for {label}."),
        _ => format!("connected-folders.{command} completed."),
    }
}

fn role(data: &Value, folder: &str) -> String {
    let role = &data["role"];
    if !role.is_object() {
        return format!(
            "{folder} has no Role. Set one with 'connected-folders role set --purpose <text>'."
        );
    }
    let mut lines = vec![folder.to_owned()];
    if role["purpose"].is_string() {
        lines.push(format!("Purpose: {}", get(role, "purpose")));
    }
    for (key, label) in [
        ("askFor", "Ask For"),
        ("produces", "Produces"),
        ("accepts", "Accepts"),
    ] {
        let items = rows(role, key);
        if !items.is_empty() {
            lines.push(format!("{label}:"));
            lines.extend(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|item| format!("- {}", super::terminal_text(item, true))),
            );
        }
    }
    lines.join("\n")
}

fn model(data: &Value) -> String {
    format!("{}/{}", get(data, "provider"), get(data, "id"))
}

fn worker(data: &Value, folder: &str) -> String {
    let selected = if data["model"].is_object() {
        model(&data["model"])
    } else {
        "not selected".into()
    };
    let choices = rows(data, "availableModels")
        .iter()
        .map(|item| format!("- {} ({})", get(item, "name"), model(item)))
        .collect::<Vec<_>>();
    let choices = if choices.is_empty() {
        "(none connected)".into()
    } else {
        choices.join("\n")
    };
    let instructions = get(data, "instructions");
    let instructions = if instructions.is_empty() {
        "(none)"
    } else {
        &instructions
    };
    format!(
        "{folder}\nDefault model for new Chats: {selected}\nAvailable connected models:\n{choices}\nWorker Instructions:\n{instructions}"
    )
}
