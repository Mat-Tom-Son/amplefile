//! A Role travels with the ordinary folder. Its portable identity is checked
//! on the same directory descriptor used for the update.
use crate::{
    ConnectedFolder,
    portable::*,
    registry::{MANIFEST, identity_from},
};
use rustix::fs::{self, AtFlags, FlockOperation};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    os::fd::OwnedFd,
    path::Path,
    time::SystemTime,
};

const FILE_LIMIT: usize = 32 * 1024;

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_for: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub produces: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepts: Option<Vec<String>>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub version: u8,
    #[serde(flatten)]
    pub fields: RoleFields,
    pub updated_at: String,
}
fn line(s: &str, max: usize, strict: bool) -> io::Result<String> {
    let s = s
        .split(|c: char| c.is_ascii_control() || c.is_whitespace() || c == '\u{feff}')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if strict && s.encode_utf16().count() > max {
        return Err(invalid(&format!(
            "Use at most {max} characters for this Role field."
        )));
    }
    let mut n = 0;
    Ok(s.chars()
        .take_while(|c| {
            n += c.len_utf16();
            n <= max
        })
        .collect::<String>()
        .trim_end()
        .to_owned())
}
fn clean_list(values: Vec<String>, strict: bool) -> io::Result<Option<Vec<String>>> {
    let mut out = vec![];
    for s in values {
        let s = line(&s, 140, strict)?;
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    if strict && out.len() > 8 {
        return Err(invalid("Each Role list can have at most eight entries."));
    }
    out.truncate(8);
    Ok((!out.is_empty()).then_some(out))
}
impl RoleFields {
    fn apply(&mut self, input: RoleFields, strict: bool) -> io::Result<()> {
        if let Some(s) = input.purpose {
            let s = line(&s, 280, strict)?;
            self.purpose = (!s.is_empty()).then_some(s);
        }
        for (dest, edit) in [
            (&mut self.ask_for, input.ask_for),
            (&mut self.produces, input.produces),
            (&mut self.accepts, input.accepts),
        ] {
            if let Some(items) = edit {
                *dest = clean_list(items, strict)?;
            }
        }
        Ok(())
    }
}
fn stored(dir: &OwnedFd) -> io::Result<(bool, Option<Role>)> {
    let conflict = |message| io::Error::new(io::ErrorKind::AlreadyExists, message);
    let unreadable = || {
        conflict(
            "This folder's Role file cannot be replaced safely (it is not a plain file AmpleFile can read). Move it aside in Finder to set a Role.",
        )
    };
    let malformed = || {
        conflict(
            "This folder's Role file (.amplefile/role.json) is malformed. Repair it or move it aside in Finder before setting a Role.",
        )
    };
    let Some(file) = optional(file_at(dir, "role.json")).map_err(|_| unreadable())? else {
        return Ok((false, None));
    };
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    if bytes.len() > FILE_LIMIT {
        return Err(unreadable());
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| malformed())?;
    let version = v["version"]
        .as_f64()
        .filter(|v| *v >= 1.0 && v.fract() == 0.0)
        .ok_or_else(malformed)?;
    if version > 1.0 {
        return Err(conflict(
            "This folder's Role was written by a newer version of AmpleFile, so this version will not change it. Update AmpleFile to edit it.",
        ));
    }
    if ["purpose", "askFor", "produces", "accepts"]
        .iter()
        .any(|k| v.get(*k).is_some_and(Value::is_null))
    {
        return Err(malformed());
    }
    let mut fields = RoleFields::default();
    fields.apply(
        serde_json::from_value(v.clone()).map_err(|_| malformed())?,
        false,
    )?;
    let date = v["updatedAt"]
        .as_str()
        .filter(|t| chrono::DateTime::parse_from_rfc3339(t).is_ok())
        .unwrap_or("1970-01-01T00:00:00.000Z")
        .to_owned();
    Ok((
        true,
        (fields != RoleFields::default()).then_some(Role {
            version: 1,
            fields,
            updated_at: date,
        }),
    ))
}
pub fn read_role(root: &Path) -> Option<Role> {
    read_role_checked(root).ok().flatten()
}
pub fn read_role_checked(root: &Path) -> io::Result<Option<Role>> {
    let dir = child_dir(&root_dir_no_link(root)?, ".amplefile")?;
    Ok(stored(&dir)?.1)
}
pub fn change_role(folder: &ConnectedFolder, edit: Option<RoleFields>) -> io::Result<Value> {
    let clear = edit.is_none();
    update_role(folder, clear, |mut fields| {
        if let Some(edit) = edit {
            fields.apply(edit, true)?;
            Ok(fields)
        } else {
            Ok(RoleFields::default())
        }
    })
}

/// Save only fields the editor changed, compared with the values it opened.
pub fn edit_role(
    folder: &ConnectedFolder,
    original: RoleFields,
    edit: RoleFields,
) -> io::Result<Value> {
    let mut edited = RoleFields::default();
    edited.apply(edit, true)?;
    update_role(folder, false, |mut current| {
        merge_role_field(
            &mut current.purpose,
            original.purpose,
            edited.purpose,
            "The purpose",
        )?;
        for (field, before, after, label) in [
            (
                &mut current.ask_for,
                original.ask_for,
                edited.ask_for,
                "Ask for",
            ),
            (
                &mut current.produces,
                original.produces,
                edited.produces,
                "Produces",
            ),
            (
                &mut current.accepts,
                original.accepts,
                edited.accepts,
                "Accepts",
            ),
        ] {
            merge_role_field(field, before, after, label)?;
        }
        Ok(current)
    })
}

fn merge_role_field<T: PartialEq>(
    current: &mut Option<T>,
    original: Option<T>,
    edited: Option<T>,
    label: &str,
) -> io::Result<()> {
    if edited != original {
        if *current != original {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{label} changed since you began editing. Copy any edits you want to keep, then cancel and reopen the Role to see the current value."
                ),
            ));
        }
        *current = edited;
    }
    Ok(())
}

fn update_role(
    folder: &ConnectedFolder,
    clear: bool,
    update: impl FnOnce(RoleFields) -> io::Result<RoleFields>,
) -> io::Result<Value> {
    let dir = child_dir(&root_dir_no_link(&folder.root)?, ".amplefile")?;
    fs::flock(&dir, FlockOperation::LockExclusive)?;
    if identity_from(json_at(&dir, MANIFEST, 1024 * 1024)?)?.id != folder.id {
        return Err(invalid("The Connected Folder identity changed."));
    }
    let (exists, previous) = stored(&dir)?;
    let old_fields = previous
        .as_ref()
        .map(|r| r.fields.clone())
        .unwrap_or_default();
    let fields = update(old_fields.clone())?;
    if old_fields == fields && !(exists && clear) {
        return Ok(json!({"role":previous,"previousRole":previous,"changed":false}));
    }
    let next = (fields != RoleFields::default()).then(|| Role {
        version: 1,
        fields,
        updated_at: chrono::DateTime::<chrono::Utc>::from(SystemTime::now())
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    });
    if let Some(role) = &next {
        atomic_json(&dir, "role.json", role, exists)?;
    } else if exists {
        fs::unlinkat(&dir, "role.json", AtFlags::empty())?;
        fs::fsync(&dir)?;
    }
    Ok(json!({"role":next,"previousRole":previous,"changed":true}))
}
