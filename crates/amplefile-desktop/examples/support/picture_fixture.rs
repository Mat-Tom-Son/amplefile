use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};
use uuid::Uuid;
pub(crate) const PINK: [u8; 3] = [229, 14, 153];
pub(crate) const GREEN: [u8; 3] = [17, 230, 91];
pub(crate) const UNVERIFIED: [u8; 3] = [2, 81, 241];
pub(crate) const TITLE: &str = "Generated pictures";
pub(crate) const CHAT: &str = "chat-picture-fixture";
pub(crate) fn seed(state: &Path, folder: &Path) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let store = state.join("generated-images");
    fs::create_dir_all(&store)?;
    let mut refs = vec![];
    let mut expected = Vec::new();
    let pink = PINK;
    let green = GREEN;
    let unverified = UNVERIFIED;
    for (valid, label) in [
        (true, "Verified fixture.png"),
        (false, "Unavailable fixture.png"),
    ] {
        let pic = image::RgbImage::from_fn(96, 36, |x, _| {
            image::Rgb(if !valid {
                unverified
            } else if x < 48 {
                pink
            } else {
                green
            })
        });
        let mut out = io::Cursor::new(vec![]);
        image::DynamicImage::ImageRgb8(pic).write_to(&mut out, image::ImageFormat::Png)?;
        let bytes = out.into_inner();
        let id = Uuid::new_v4().simple().to_string();
        let digest = if valid {
            format!("{:x}", Sha256::digest(&bytes))
        } else {
            "0".repeat(64)
        };
        let desc = json!({"id":id,"name":label,"mimeType":"image/png","width":96,"height":36});
        fs::write(store.join(format!("{id}.json")),json!({"id":id,"name":label,"mimeType":"image/png","createdAt":"2026-01-01T12:00:00Z","size":bytes.len(),"sha256":digest}).to_string())?;
        if valid {
            expected = bytes.clone();
        }
        fs::write(store.join(format!("{id}.png")), bytes)?;
        refs.push(json!({"type":"tool","name":"Generate Image","image":desc}));
    }
    let history = folder.join(".amplefile/conversations");
    fs::create_dir_all(&history)?;
    fs::write(
        history.join(format!("{CHAT}.jsonl")),
        format!(
            "{}\n{}\n",
            json!({"role":"system","kind":"conversation_title","id":"picture-title","content":TITLE,"createdAt":"2026-01-01T12:00:00Z"}),
            json!({"role":"assistant","id":"picture-reply","content":"Your pictures.","createdAt":"2026-01-01T12:00:00Z","workTrail":refs})
        ),
    )?;
    Ok(expected)
}
