//! Placement receipts behind AmpleFile Agent status and Chat work rows.
use amplefile_engine::{Action, AttachmentReference, Field, RequestRecord, WorkPlacement};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(super) struct AgentPlacements {
    attachments: Field<Vec<AttachmentReference>>,
    actions: Field<Vec<Action>>,
    dispositions: Vec<Disposition>,
}

impl AgentPlacements {
    pub(super) fn from_record(record: &RequestRecord) -> Self {
        // Own the wire attachments and actions so the status can outlive its
        // request snapshot. Dispositions keep each attachment's extra fields.
        Self {
            attachments: rows_or_empty(&record.attachments),
            actions: rows_or_empty(&record.actions),
            dispositions: dispositions(record),
        }
    }
}

fn rows_or_empty<T: Clone>(field: &Field<Vec<T>>) -> Field<Vec<T>> {
    match field {
        Field::Missing => Vec::new().into(),
        other => other.clone(),
    }
}

#[derive(Serialize)]
struct Disposition {
    attachment: AttachmentReference,
    #[serde(flatten)]
    placement: Placement,
}

#[derive(Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Placement {
    Placed {
        connected_folder_id: Field<Value>,
        connected_folder_name: Field<Value>,
        copied: Field<Value>,
        checkpoint_id: Field<Value>,
    },
    Registered {
        connected_folder_id: Field<Value>,
        connected_folder_name: Field<Value>,
    },
    Unrecorded,
}

fn dispositions(record: &RequestRecord) -> Vec<Disposition> {
    record
        .attachments
        .iter()
        .map(|attachment| Disposition {
            attachment: attachment.clone(),
            placement: placement(attachment, &record.actions),
        })
        .collect()
}

fn placement(attachment: &AttachmentReference, actions: &Field<Vec<Action>>) -> Placement {
    if attachment.kind.as_deref() == Some("url") || attachment.target.is_missing() {
        return Placement::Unrecorded;
    }
    if let Some(placed) = actions.iter().find(|action| {
        command(action) == Some("files.add")
            && action
                .sources
                .as_ref()
                .and_then(Value::as_array)
                .is_some_and(|sources| {
                    sources
                        .iter()
                        .any(|source| matches_target(source, attachment))
                })
    }) {
        return Placement::Placed {
            connected_folder_id: placed.connected_folder_id.clone(),
            connected_folder_name: placed.connected_folder_name.clone(),
            copied: if placed.copied.is_missing() {
                Value::Array(Vec::new()).into()
            } else {
                placed.copied.clone()
            },
            checkpoint_id: placed.checkpoint_id.clone(),
        };
    }
    if let Some(registered) = actions.iter().find(|action| {
        command(action) == Some("connected-folders.register")
            && matches_target(
                action
                    .connected_folder_root
                    .as_ref()
                    .unwrap_or(&Value::Null),
                attachment,
            )
    }) {
        return Placement::Registered {
            connected_folder_id: registered.connected_folder_id.clone(),
            connected_folder_name: registered.connected_folder_name.clone(),
        };
    }
    Placement::Unrecorded
}

fn command(action: &Action) -> Option<&str> {
    action.command.as_ref().and_then(Value::as_str)
}

fn matches_target(target: &Value, attachment: &AttachmentReference) -> bool {
    match &attachment.target {
        Field::Present(path) => target == path.as_str(),
        Field::Missing | Field::Null => target.is_null(),
    }
}

pub(super) fn placement_rows(record: &RequestRecord) -> Vec<WorkPlacement> {
    let placements = dispositions(record);
    placements
        .iter()
        .filter_map(|item| {
            let name = item.attachment.name.as_ref()?.clone();
            let destination = |field: &Field<Value>| field.as_ref()?.as_str().map(str::to_owned);
            Some(match &item.placement {
                Placement::Placed {
                    connected_folder_name,
                    ..
                } => WorkPlacement::Copied {
                    name,
                    destination: destination(connected_folder_name)?,
                },
                Placement::Registered {
                    connected_folder_name,
                    ..
                } => WorkPlacement::Connected {
                    name: Some(name),
                    destination: destination(connected_folder_name)?,
                },
                Placement::Unrecorded => WorkPlacement::Unrecorded(name),
            })
        })
        .chain(record.actions.iter().filter_map(|action| {
            let destination = action.connected_folder_name.as_ref()?.as_str()?.to_owned();
            match command(action)? {
                "connected-folders.create" => Some(WorkPlacement::Created(destination)),
                "connected-folders.register"
                    if !placements.iter().any(|item| {
                        matches!(item.placement, Placement::Registered { .. })
                            && matches_target(
                                action
                                    .connected_folder_root
                                    .as_ref()
                                    .unwrap_or(&Value::Null),
                                &item.attachment,
                            )
                    }) =>
                {
                    Some(WorkPlacement::Connected {
                        name: None,
                        destination,
                    })
                }
                _ => None,
            }
        }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_status_retains_release_fields_and_distinguishes_missing_from_null() {
        let record: RequestRecord = serde_json::from_value(json!({
            "attachments": [
                {"name": "draft", "kind": "file", "target": "/draft", "futureField": [1, null]},
                {"name": "ref", "kind": "url", "target": "https://example.test/"}
            ],
            "actions": [
                {"command": "files.add", "sources": ["/draft"], "copied": null, "method": "copy"}
            ]
        }))
        .unwrap();
        let status = serde_json::to_value(AgentPlacements::from_record(&record)).unwrap();
        assert_eq!(
            status,
            json!({
                "attachments": [
                    {"name": "draft", "kind": "file", "target": "/draft", "futureField": [1, null]},
                    {"name": "ref", "kind": "url", "target": "https://example.test/"}
                ],
                "actions": [
                    {"command": "files.add", "sources": ["/draft"], "copied": null, "method": "copy"}
                ],
                "dispositions": [
                    {
                        "attachment": {"name": "draft", "kind": "file", "target": "/draft", "futureField": [1, null]},
                        "status": "placed", "connectedFolderId": null, "connectedFolderName": null,
                        "copied": null, "checkpointId": null
                    },
                    {"attachment": {"name": "ref", "kind": "url", "target": "https://example.test/"}, "status": "unrecorded"}
                ]
            })
        );
        let record: RequestRecord = serde_json::from_value(json!({"actions": null})).unwrap();
        assert_eq!(
            serde_json::to_value(AgentPlacements::from_record(&record)).unwrap(),
            json!({"actions": null, "attachments": [], "dispositions": []})
        );
    }
}
