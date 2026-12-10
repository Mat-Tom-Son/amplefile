//! A proposal supplies inert colors, icons, framing and bounded image content.
//! Each Connected Folder has one in-memory undo slot for this interactive run.
use crate::Server;
use amplefile_core::{
    ConnectedFolder, accent, appearance_ref, normalize_appearance, update_appearance,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, imageops::FilterType};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::OpenOptions,
    io::{self, Cursor, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
#[derive(Serialize, Deserialize)]
pub enum AppearanceAct {
    Apply {
        proposal: Option<PathBuf>,
        color: Option<String>,
        icon: Option<String>,
        banner_image: Option<PathBuf>,
    },
    Import(PathBuf),
    Reset,
    Undo,
}
impl AppearanceAct {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Apply { .. } | Self::Import(_) => "connected-folders.appearance.apply",
            Self::Reset => "connected-folders.appearance.reset",
            Self::Undo => "connected-folders.appearance.undo",
        }
    }
}
pub(crate) struct Slot {
    displaced: Value,
    result: Value,
}
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s)
}
fn bounded(path: &Path, max: usize, too_large: &str) -> crate::HostResult<Vec<u8>> {
    if !path.is_absolute() {
        return Err(invalid("Choose an absolute path.").into());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| {
            if error.raw_os_error() == Some(libc::ELOOP) {
                invalid("Choose a regular file.")
            } else {
                error
            }
        })?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Choose a regular file.").into());
    }
    let mut bytes = vec![];
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid(too_large).into());
    }
    Ok(bytes)
}
fn banner(path: &Path) -> crate::HostResult<String> {
    let input = bounded(
        path,
        25 * 1024 * 1024,
        "The appearance input exceeds the size limit.",
    )?;
    let mut reader = ImageReader::new(Cursor::new(input)).with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif)
    ) {
        return Err(invalid("Choose a PNG, JPEG, WebP or GIF.").into());
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(192 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| invalid("The banner image could not be decoded."))?;
    let mut img = img.thumbnail(1600, 640);
    loop {
        let mut buffer = Cursor::new(Vec::new());
        let mime = if img.color().has_alpha() {
            img.write_to(&mut buffer, ImageFormat::Png)
                .map_err(io::Error::other)?;
            "png"
        } else {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buffer, 85)
                .encode_image(&img)
                .map_err(io::Error::other)?;
            "jpeg"
        };
        let url = format!(
            "data:image/{mime};base64,{}",
            STANDARD.encode(buffer.into_inner())
        );
        if url.len() <= 700000 {
            return Ok(url);
        }
        if img.width() < 4 || img.height() < 4 {
            return Err(invalid("The banner image could not be resized.").into());
        }
        img = img.resize(
            img.width() * 3 / 4,
            img.height() * 3 / 4,
            FilterType::Triangle,
        );
    }
}

fn imported_proposal(path: &Path) -> crate::HostResult<(Value, String)> {
    let bytes = bounded(path, 850_000, "Appearance proposal is too large.")?;
    let proposal: Value = serde_json::from_slice(&bytes)?;
    if !proposal.is_object() {
        return Err(invalid("This is not an AmpleFile appearance proposal.").into());
    }
    if proposal["kind"] != "amplefile.connected-folder-appearance" || proposal["version"] != 1 {
        return Err(invalid("This appearance proposal uses an unsupported format.").into());
    }
    let label: String = proposal["name"]
        .as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    if label.is_empty() {
        return Err(invalid("An appearance proposal name is required.").into());
    }
    let mut next = normalize_appearance(&proposal["customization"], true);
    if next.is_null() {
        return Err(invalid("The appearance proposal is empty.").into());
    }
    if let Some(customization) = next.as_object_mut()
        && customization
            .get("iconName")
            .and_then(Value::as_str)
            .is_some_and(|name| amplefile_core::folder_icons::resolve(name).is_none())
    {
        customization.remove("iconName");
        if !customization
            .iter()
            .any(|(key, value)| key != "schema" && !value.is_null())
        {
            return Err(invalid("The proposal does not contain a supported appearance.").into());
        }
    }
    Ok((next, label))
}
impl Server {
    pub(crate) fn appearance(
        &self,
        folder: &ConnectedFolder,
        act: AppearanceAct,
    ) -> crate::HostResult<Value> {
        let mut slots = self
            .appearance_slots
            .lock()
            .map_err(|_| io::Error::other("Appearance undo unavailable."))?;
        let mut change = None;
        let result = update_appearance(&self.root, &folder.id, |current| {
            let (next, result) = match act {
                AppearanceAct::Import(path) => {
                    // The picker pins the receiving folder. A preset's optional
                    // target describes where it was exported from.
                    let (next, label) = imported_proposal(&path)?;
                    let result = json!({
                        "applied": true,
                        "proposalName": label,
                        "appearanceRef": appearance_ref(&next),
                        "priorAppearanceRef": appearance_ref(current),
                    });
                    (next, result)
                }
                AppearanceAct::Apply {
                    proposal,
                    color,
                    icon,
                    banner_image,
                } => {
                    let (next, label) = if let Some(path) = proposal {
                        if color.is_some() || icon.is_some() || banner_image.is_some() {
                            return Err(invalid(
                                "Choose one proposal or individual appearance parts.",
                            ));
                        }
                        let v: Value = serde_json::from_slice(&bounded(
                            &path,
                            1_048_576,
                            "The appearance input exceeds the size limit.",
                        )?)?;
                        if v["kind"] != "amplefile.connected-folder-appearance" || v["version"] != 1
                        {
                            return Err(invalid("Unsupported appearance proposal."));
                        }
                        if v["target"]["connectedFolderId"]
                            .as_str()
                            .is_some_and(|id| !id.is_empty() && id != folder.id)
                        {
                            return Err(invalid("The proposal targets another Connected Folder."));
                        }
                        let label = v["name"]
                            .as_str()
                            .unwrap_or_default()
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        let label: String = label.chars().take(80).collect();
                        let next = normalize_appearance(&v["customization"], true);
                        if label.is_empty() || next.is_null() {
                            return Err(invalid("A proposal requires a name and a customization."));
                        }
                        (next, label)
                    } else {
                        let mut next = current.as_object().cloned().unwrap_or_default();
                        let mut names = vec![];
                        if let Some(path) = banner_image {
                            next.insert("bannerImage".into(), json!(banner(&path)?));
                            for key in ["bannerPreset", "bannerFraming", "bannerImagePosition"] {
                                next.remove(key);
                            }
                            names.push("banner image");
                        }
                        if let Some(icon) = icon {
                            let icon = icon.trim().to_ascii_lowercase();
                            if icon.is_empty()
                                || icon.len() > 64
                                || !icon.as_bytes()[0].is_ascii_alphanumeric()
                                || !icon.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                            {
                                return Err(invalid("Choose an AmpleFile icon name."));
                            }
                            next.insert("iconName".into(), json!(icon));
                            names.push("icon");
                        }
                        if let Some(color) = color {
                            next.insert("primary".into(), accent(&color)?);
                            next.remove("color");
                            names.push("color");
                        }
                        if names.is_empty() {
                            return Err(invalid("Choose at least one appearance part."));
                        }
                        let label = if names.len() == 3 {
                            format!("{}, {}, and {}", names[0], names[1], names[2])
                        } else {
                            names.join(" and ")
                        };
                        (normalize_appearance(&Value::Object(next), false), label)
                    };
                    let result = json!({
                        "applied": true,
                        "proposalName": label,
                        "appearanceRef": appearance_ref(&next),
                        "priorAppearanceRef": appearance_ref(current)
                    });
                    (next, result)
                }
                AppearanceAct::Reset if current.is_null() => {
                    return Ok((
                        Value::Null,
                        json!({"reset":true,"changed":false,"priorAppearanceRef":null}),
                    ));
                }
                AppearanceAct::Reset => (
                    Value::Null,
                    json!({"reset":true,"changed":true,"priorAppearanceRef":appearance_ref(current)}),
                ),
                AppearanceAct::Undo => {
                    let slot = slots.get(&folder.id).ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::NotFound,
                            "No appearance change to undo in this session.",
                        )
                    })?;
                    if slot.result != *current {
                        return Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "The appearance changed after this action.",
                        ));
                    }
                    let next = slot.displaced.clone();
                    let result = json!({
                        "restored": true,
                        "restoredAppearanceRef": appearance_ref(&next),
                        "displacedAppearanceRef": appearance_ref(current)
                    });
                    (next, result)
                }
            };
            change = Some(Slot {
                displaced: current.clone(),
                result: next.clone(),
            });
            Ok((next, result))
        })?;
        if let Some(slot) = change {
            slots.insert(folder.id.clone(), slot);
        }
        Ok(result)
    }
}
