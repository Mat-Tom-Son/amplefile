//! Read and atomically update the released, machine-local appearance format.
//! Only the closed customization fields pass from proposals into the window.
use crate::{portable::*, registry::valid_id};
use rustix::fs::{self, FlockOperation};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, os::fd::OwnedFd, path::Path};

const DEFAULT_ACCENTS: [u32; 12] = [
    0x60646c, 0xce2c31, 0xcc4e00, 0xab6400, 0x5c7c2e, 0x1a7f37, 0x0e7490, 0x0d74ce, 0x6550b9,
    0x953ea3, 0xc2298a, 0x815e46,
];

fn default_accent_index(id: &str) -> usize {
    let hash = id.encode_utf16().fold(0u32, |hash, ch| {
        hash.wrapping_mul(31).wrapping_add(u32::from(ch))
    });
    (hash as usize) % DEFAULT_ACCENTS.len()
}

pub fn folder_accent(id: &str, appearance: &Value) -> u32 {
    appearance["primary"]["referenceHex"]
        .as_str()
        .or_else(|| appearance["color"].as_str())
        .and_then(|hex| u32::from_str_radix(hex.strip_prefix('#')?, 16).ok())
        .unwrap_or_else(|| DEFAULT_ACCENTS[default_accent_index(id)])
}
fn hex(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim().to_ascii_lowercase();
    (s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(s)
}
pub fn accent(color: &str) -> crate::CoreResult<Value> {
    let h = hex(&json!(color)).ok_or_else(|| invalid("Use a six-digit hex color."))?;
    Ok(accent_from_hex(h))
}
fn accent_from_hex(h: String) -> Value {
    let linear = |i| {
        let byte = u8::from_str_radix(&h[i..i + 2], 16)
            .expect("Hex validation guarantees three pairs of ASCII hex digits");
        let n = f64::from(byte) / 255.;
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(1), linear(3), linear(5));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    let c = a.hypot(b);
    let hue = if c < 0.000001 {
        0.
    } else {
        b.atan2(a).to_degrees().rem_euclid(360.)
    };
    let rounded = |v: f64, precision: f64| {
        let n = (v * precision).round() / precision;
        if n.fract() == 0. {
            json!(n as i64)
        } else {
            json!(n)
        }
    };
    json!({"schema":2,"hue":rounded(hue,10000.),"chroma":rounded(c,1000000.),"referenceHex":h})
}
pub fn normalize_appearance(v: &Value, upgrade: bool) -> Value {
    let mut result = json!({});
    for (key, old) in [("primary", "color"), ("secondary", "color2")] {
        let a = &v[key];
        if a["schema"] == 2
            && a["hue"].is_number()
            && a["chroma"].is_number()
            && let Some(h) = hex(&a["referenceHex"])
        {
            result["schema"] = 2.into();
            result[key] = accent_from_hex(h);
        } else if let Some(h) = hex(&v[old]) {
            if upgrade {
                result["schema"] = 2.into();
                result[key] = accent_from_hex(h);
            } else {
                if old == "color" {
                    result["schema"] = 1.into();
                }
                result[old] = json!(h);
            }
        }
    }
    if let Some(icon) = v["iconName"]
        .as_str()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
    {
        result["iconName"] = json!(icon);
    }
    for (key, valid) in [
        (
            "bannerName",
            &[
                "none",
                "classic",
                "mist",
                "horizon",
                "aurora",
                "halftone",
                "blueprint",
                "pinstripe",
                "ribbon",
                "bold",
            ][..],
        ),
        ("bannerImagePosition", &["top", "center", "bottom"]),
        ("bannerPreset", &["tide", "ember", "fold", "dusk"]),
        ("bannerLayout", &["card", "compact", "band", "cover"]),
        ("bannerIconStyle", &["none", "plain", "square", "circle"]),
        ("bannerTitleFill", &["frosted", "solid", "accent", "none"]),
    ] {
        if let Some(s) = v[key].as_str() {
            if key == "bannerName" {
                let name = s.trim().to_ascii_lowercase();
                if valid.contains(&name.as_str()) {
                    result[key] = json!(name);
                }
            } else if valid.contains(&s) {
                result[key] = json!(s);
            }
        }
    }
    if let Some(image) = v.get("bannerImage") {
        if image.is_null() {
            result["bannerImage"] = Value::Null;
        } else if let Some(url) = image.as_str().filter(|s| {
            s.len() <= 700000
                && ["png", "jpeg", "webp", "gif", "bmp"].iter().any(|t| {
                    s.get(..format!("data:image/{t};base64,").len())
                        .is_some_and(|head| {
                            head.eq_ignore_ascii_case(&format!("data:image/{t};base64,"))
                        })
                })
        }) {
            result["bannerImage"] = json!(url);
        }
    }
    let fr = &v["bannerFraming"];
    if let (Some(x), Some(y), Some(z)) = (fr["x"].as_f64(), fr["y"].as_f64(), fr["zoom"].as_f64())
        && (0. ..=100.).contains(&x)
        && (0. ..=100.).contains(&y)
        && (1. ..=2.).contains(&z)
    {
        result["bannerFraming"] = json!({"x":fr["x"],"y":fr["y"],"zoom":fr["zoom"]});
    }
    if !result
        .as_object()
        .into_iter()
        .flatten()
        .any(|(k, v)| k != "schema" && !v.is_null())
    {
        return Value::Null;
    }
    result
}
fn loaded(dir: &OwnedFd) -> crate::CoreResult<Value> {
    let mut first = None;
    for name in ["appearance.json", "appearance.json.bak"] {
        match optional(json_at::<Value>(dir, name, 64 * 1024 * 1024)) {
            Ok(Some(state)) if state["version"].as_u64().is_some_and(|n| n > 2) => {
                return Err(invalid("This appearance file requires a newer AmpleFile.").into());
            }
            Ok(Some(state)) if state["customizations"].is_object() => return Ok(state),
            Ok(None) => {}
            Ok(Some(_)) => {
                first.get_or_insert_with(|| invalid("Invalid appearance file."));
            }
            Err(e) => {
                first.get_or_insert(e.into());
            }
        }
    }
    if let Some(e) = first {
        return Err(e.into());
    }
    Ok(json!({"version":2,"revision":0,"customizations":{}}))
}
/// Read the sidebar's registered customizations from one consistent state snapshot.
pub fn read_appearances(
    state: &Path,
) -> crate::CoreResult<std::collections::HashMap<String, Value>> {
    let dir = root_dir_no_link(state)?;
    fs::flock(&dir, FlockOperation::LockShared)?;
    let data = loaded(&dir)?;
    let registry = crate::Registry::load(state)?;
    Ok(registry
        .folders()
        .iter()
        .filter_map(|folder| {
            let value = normalize_appearance(&data["customizations"][&folder.id], false);
            (!value.is_null()).then(|| (folder.id.clone(), value))
        })
        .collect())
}
pub fn read_appearance(state: &Path, id: &str) -> crate::CoreResult<Value> {
    let dir = root_dir_no_link(state)?;
    Ok(normalize_appearance(
        &loaded(&dir)?["customizations"][id],
        false,
    ))
}

/// Registration holds the exclusive state lock through this best-effort
/// assignment so concurrent registrations see each other's starting colors.
pub(crate) fn give_starting_accent(
    state: &Path,
    lease: &OwnedFd,
    id: &str,
) -> crate::CoreResult<()> {
    let data = loaded(lease)?;
    let customizations = &data["customizations"];
    if !normalize_appearance(&customizations[id], false).is_null() {
        return Ok(());
    }
    let mut uses = [0usize; DEFAULT_ACCENTS.len()];
    for folder in crate::Registry::load(state)?.folders() {
        if folder.id == id {
            continue;
        }
        let appearance = normalize_appearance(&customizations[&folder.id], false);
        let color = folder_accent(&folder.id, &appearance);
        if let Some(index) = DEFAULT_ACCENTS.iter().position(|&accent| accent == color) {
            uses[index] += 1;
        }
    }
    let start = default_accent_index(id);
    let mut choice = start;
    for offset in 1..DEFAULT_ACCENTS.len() {
        let index = (start + offset) % DEFAULT_ACCENTS.len();
        if uses[index] < uses[choice] {
            choice = index;
        }
    }
    if choice != start {
        let primary = accent(&format!("#{:06x}", DEFAULT_ACCENTS[choice]))?;
        save_customization(lease, data, id, json!({"schema": 2, "primary": primary}))?;
    }
    Ok(())
}
/// The registry removal already holds the exclusive state lock. Clear the
/// preference from both copies before releasing that registration.
pub(crate) fn retire(lease: &OwnedFd, id: &str) -> crate::CoreResult<()> {
    let mut data = loaded(lease)?;
    let changed = data["customizations"]
        .as_object_mut()
        .ok_or_else(|| invalid("Invalid appearance file."))?
        .remove(id)
        .is_some();
    let backup = optional(json_at::<Value>(
        lease,
        "appearance.json.bak",
        64 * 1024 * 1024,
    ))
    .ok()
    .flatten()
    .is_some_and(|value| value["customizations"].get(id).is_some());
    if changed || backup {
        advance(&mut data)?;
        atomic_json(lease, "appearance.json.bak", &data, true)?;
        atomic_json(lease, "appearance.json", &data, true)?;
    }
    Ok(())
}

fn advance(state: &mut Value) -> crate::CoreResult<()> {
    let revision = state["revision"]
        .as_u64()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| invalid("Appearance revision overflow."))?;
    state["version"] = 2.into();
    state["revision"] = json!(revision);
    Ok(())
}

/// The caller computes both the next value and its receipt while holding the
/// same lock as the subsequent save, so a stale undo cannot replace an edit.
pub fn update_appearance<T>(
    state: &Path,
    id: &str,
    edit: impl FnOnce(&Value) -> io::Result<(Value, T)>,
) -> crate::CoreResult<T> {
    if !valid_id(id) {
        return Err(invalid("Invalid Connected Folder identity.").into());
    }
    let dir = root_dir_no_link(state)?;
    fs::flock(&dir, FlockOperation::LockExclusive)?;
    if !crate::Registry::load(state)?
        .folders()
        .iter()
        .any(|folder| folder.id == id)
    {
        return Err(invalid("The Connected Folder registration changed.").into());
    }
    let state = loaded(&dir)?;
    let current = normalize_appearance(&state["customizations"][id], false);
    let (next, out) = edit(&current)?;
    if next == current {
        return Ok(out);
    }
    save_customization(&dir, state, id, next)?;
    Ok(out)
}

fn save_customization(
    dir: &OwnedFd,
    mut state: Value,
    id: &str,
    next: Value,
) -> crate::CoreResult<()> {
    atomic_json(dir, "appearance.json.bak", &state, true)?;
    advance(&mut state)?;
    let map = state["customizations"]
        .as_object_mut()
        .ok_or_else(|| invalid("Invalid appearance file."))?;
    if next.is_null() {
        map.remove(id);
    } else {
        map.insert(id.to_owned(), next);
    }
    atomic_json(dir, "appearance.json", &state, true)
}
pub fn appearance_ref(v: &Value) -> Option<String> {
    if v.is_null() {
        return None;
    }
    fn ordered(v: &Value, keys: &[&str]) -> String {
        let mut fields = vec![];
        for &k in keys {
            if let Some(item) = v.get(k) {
                let value = match k {
                    "primary" | "secondary" => {
                        ordered(item, &["schema", "hue", "chroma", "referenceHex"])
                    }
                    "bannerFraming" => ordered(item, &["x", "y", "zoom"]),
                    _ => item.to_string(),
                };
                fields.push(format!("{}:{value}", json!(k)));
            }
        }
        format!("{{{}}}", fields.join(","))
    }
    let bytes = ordered(
        v,
        &[
            "schema",
            "primary",
            "color",
            "secondary",
            "color2",
            "iconName",
            "bannerName",
            "bannerImage",
            "bannerImagePosition",
            "bannerPreset",
            "bannerFraming",
            "bannerLayout",
            "bannerIconStyle",
            "bannerTitleFill",
        ],
    );
    Some(format!(
        "sha256:{:.16}",
        format!("{:x}", Sha256::digest(bytes))
    ))
}
