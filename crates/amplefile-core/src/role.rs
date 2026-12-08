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
use std::{io, os::fd::OwnedFd, path::Path, time::SystemTime};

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
    let Some(v) = optional(json_at::<Value>(dir, "role.json", 32 * 1024))? else {
        return Ok((false, None));
    };
    if v["version"] != 1 {
        return Err(invalid("This Role has an unsupported version."));
    }
    if ["purpose", "askFor", "produces", "accepts"]
        .iter()
        .any(|k| v.get(*k).is_some_and(Value::is_null))
    {
        return Err(invalid("The folder's Role file contains an invalid field."));
    }
    let mut fields = RoleFields::default();
    fields.apply(serde_json::from_value(v.clone())?, false)?;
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
    let dir = child_dir(&root_dir_no_link(&folder.root)?, ".amplefile")?;
    fs::flock(&dir, FlockOperation::LockExclusive)?;
    if identity_from(json_at(&dir, MANIFEST, 1024 * 1024)?)?.id != folder.id {
        return Err(invalid("The Connected Folder identity changed."));
    }
    let (exists, previous) = stored(&dir)?;
    let mut fields = previous
        .as_ref()
        .map(|r| r.fields.clone())
        .unwrap_or_default();
    let clear = edit.is_none();
    if let Some(edit) = edit {
        fields.apply(edit, true)?;
    } else {
        fields = RoleFields::default();
    }
    if previous
        .as_ref()
        .map(|r| &r.fields)
        .cloned()
        .unwrap_or_default()
        == fields
        && !(exists && clear)
    {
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
