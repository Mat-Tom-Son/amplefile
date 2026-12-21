//! One immutable coordinate transform per captured window. No global screenshots.
use core_foundation::{
    base::TCFType,
    data::{CFData, CFDataRef},
    string::{CFString, CFStringRef},
};
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use serde_json::{json, Value};
use std::io;

#[link(name = "ScreenCaptureKit", kind = "framework")]
#[link(name = "Vision", kind = "framework")]
#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn af_copy_window(
        pid: i32,
        rect: CGRect,
        title: CFStringRef,
        ocr: bool,
        pinned: u32,
    ) -> CFDataRef;
    fn af_copy_menus(pid: i32) -> CFDataRef;
    fn af_capture_ready() -> bool;
    fn af_hit_window(pid: i32, window: u32, rect: CGRect, point: CGPoint) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

pub fn allowed() -> bool {
    // SAFETY: A preflight query has no inputs and never requests a grant.
    unsafe { CGPreflightScreenCaptureAccess() }
}
pub fn check(prompt: bool) -> bool {
    if prompt && !allowed() {
        // SAFETY: Called only from the explicit Settings permission request.
        unsafe { CGRequestScreenCaptureAccess() };
    }
    // SAFETY: The adapter verifies access to shareable content without recording.
    unsafe { af_capture_ready() }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub id: u32,
    pub bounds: Value,
}

pub fn menus(pid: i32) -> io::Result<Vec<Menu>> {
    // SAFETY: A successful Copy returns a retained data packet containing only geometry and IDs.
    let data = unsafe { af_copy_menus(pid) };
    if data.is_null() {
        return Err(io::Error::other("Cannot inspect open menus."));
    }
    // SAFETY: The returned retain belongs to us.
    let data = unsafe { CFData::wrap_under_create_rule(data) };
    let packet: Value = serde_json::from_slice(data.bytes())?;
    Ok(packet["menus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id = u32::try_from(row["window"].as_u64()?).ok()?;
            (id > 0).then(|| Menu {
                id,
                bounds: row["bounds"].clone(),
            })
        })
        .collect())
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pid: i32,
    id: u32,
    rect: CGRect,
    pixels: CGSize,
}

fn rectangle(bounds: &Value) -> Option<CGRect> {
    let size = CGSize::new(bounds["width"].as_f64()?, bounds["height"].as_f64()?);
    let origin = CGPoint::new(bounds["x"].as_f64()?, bounds["y"].as_f64()?);
    (size.width > 0. && size.height > 0.).then_some(CGRect::new(&origin, &size))
}

impl Frame {
    pub fn capture(
        pid: i32,
        bounds: &Value,
        title: &str,
        ocr: bool,
        pinned: Option<u32>,
    ) -> io::Result<(Self, Value)> {
        if !allowed() {
            return Err(io::Error::other(format!(
                "Enable Screen Recording for {} in System Settings → Privacy & Security, then check permissions in AmpleFile. Semantic observations still work.",
                amplefile_computer::mac_helper_name()
            )));
        }
        let rect =
            rectangle(bounds).ok_or_else(|| io::Error::other("No window geometry for capture."))?;
        let title = CFString::new(title);
        // SAFETY: The title is retained for the synchronous call. The adapter
        // returns a retained immutable CFData or null on encoding failure.
        let data = unsafe {
            af_copy_window(
                pid,
                rect,
                title.as_concrete_TypeRef(),
                ocr,
                pinned.unwrap_or_default(),
            )
        };
        if data.is_null() {
            return Err(io::Error::other("Could not encode the window image."));
        }
        // SAFETY: The non-null Copy result transfers its single retain.
        let data = unsafe { CFData::wrap_under_create_rule(data) };
        let packet: Value = serde_json::from_slice(data.bytes())?;
        if let Some(message) = packet["error"].as_str() {
            return Err(io::Error::other(message.to_owned()));
        }
        let id = packet["window"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| io::Error::other("Missing native window identity."))?;
        let pixels =
            rectangle(&json!({"x":0,"y":0,"width":packet["width"],"height":packet["height"]}))
                .ok_or_else(|| io::Error::other("Missing screenshot dimensions."))?
                .size;
        Ok((
            Self {
                pid,
                id,
                rect,
                pixels,
            },
            packet,
        ))
    }
    pub fn verify(&self, current: &Value) -> io::Result<()> {
        let same = rectangle(current).is_some_and(|r| {
            r.origin.x == self.rect.origin.x
                && r.origin.y == self.rect.origin.y
                && r.size.width == self.rect.size.width
                && r.size.height == self.rect.size.height
        });
        if !same {
            return Err(io::Error::other(
                "Window moved or resized. Observe it again before using image coordinates.",
            ));
        }
        Ok(())
    }
    pub fn point(&self, target: &Value) -> io::Result<CGPoint> {
        let axis = |k: &str, pixels: f64, size: f64, origin: f64| {
            target[k]
                .as_f64()
                .filter(|v| (0.0..pixels).contains(v))
                .map(|v| origin + v * size / pixels)
                .ok_or_else(|| io::Error::other("Point outside this observation."))
        };
        Ok(CGPoint::new(
            axis(
                "x",
                self.pixels.width,
                self.rect.size.width,
                self.rect.origin.x,
            )?,
            axis(
                "y",
                self.pixels.height,
                self.rect.size.height,
                self.rect.origin.y,
            )?,
        ))
    }
    pub fn to_pixels(&self, bounds: &Value) -> Option<Value> {
        let r = rectangle(bounds)?;
        let x = self.pixels.width / self.rect.size.width;
        let y = self.pixels.height / self.rect.size.height;
        Some(
            json!({"x":(r.origin.x-self.rect.origin.x)*x, "y":(r.origin.y-self.rect.origin.y)*y,
                    "w":r.size.width*x, "h":r.size.height*y}),
        )
    }
    pub fn hit(&self, point: CGPoint) -> bool {
        // SAFETY: Synchronous main-thread AppKit hit test, no borrowed pointers.
        unsafe { af_hit_window(self.pid, self.id, self.rect, point) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retina_negative_origins_round_trip_and_reject_stale_frames() {
        let mut b = json!({"x":-700,"y":-100,"width":500,"height":200});
        let f = Frame {
            pid: 1,
            id: 2,
            rect: rectangle(&b).unwrap(),
            pixels: CGSize::new(1000., 400.),
        };
        let p = json!({"x":450,"y":130});
        let mapped = f.point(&p).unwrap();
        assert_eq!((mapped.x, mapped.y), (-475., -35.));
        assert_eq!(
            f.to_pixels(&json!({"x":-475,"y":-35,"width":22,"height":15}))
                .unwrap(),
            json!({"x":450.0,"y":130.0,"w":44.0,"h":30.0})
        );
        assert!(f.point(&json!({"x":1000,"y":20})).is_err());
        assert!(f.point(&json!({"x":-0.1,"y":20})).is_err());
        assert!(f.verify(&b).is_ok());
        b["x"] = json!(-699);
        assert!(f.verify(&b).is_err());
    }
}
