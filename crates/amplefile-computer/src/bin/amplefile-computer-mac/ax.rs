//! Apple accessibility objects stay on the helper thread. Every effect
//! rechecks the owning process, top-level window, role and parent ancestry.
#[path = "input.rs"]
mod input;
use super::visual::{self, Frame};
use core_foundation::{
    array::{CFArray, CFArrayRef},
    base::{CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use core_graphics::geometry::{CGPoint, CGSize};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    io, ptr,
    time::{Duration, Instant},
};
use uuid::Uuid;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, timeout: f32) -> i32;
    fn AXUIElementGetPid(element: CFTypeRef, pid: *mut i32) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementCopyAttributeValue(e: CFTypeRef, key: CFStringRef, value: *mut CFTypeRef) -> i32;
    fn AXUIElementCopyAttributeValues(
        e: CFTypeRef,
        key: CFStringRef,
        start: isize,
        count: isize,
        out: *mut CFArrayRef,
    ) -> i32;
    fn AXUIElementCopyActionNames(e: CFTypeRef, out: *mut CFArrayRef) -> i32;
    fn AXUIElementIsAttributeSettable(e: CFTypeRef, key: CFStringRef, out: *mut u8) -> i32;
    fn AXUIElementPerformAction(e: CFTypeRef, key: CFStringRef) -> i32;
    fn AXUIElementSetAttributeValue(e: CFTypeRef, key: CFStringRef, value: CFTypeRef) -> i32;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXValueCreate(kind: u32, value: *const std::ffi::c_void) -> CFTypeRef;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut std::ffi::c_void) -> u8;
    fn AXUIElementCopyParameterizedAttributeValue(
        e: CFTypeRef,
        key: CFStringRef,
        range: CFTypeRef,
        out: *mut CFTypeRef,
    ) -> i32;
}
fn unavailable(s: &str) -> io::Error {
    io::Error::other(s)
}
fn key(t: &str) -> CFString {
    CFString::new(t)
}
fn attr(e: &CFType, k: &str) -> Option<CFType> {
    let mut p = ptr::null();
    // SAFETY: The element and key are live and p is writable pointer storage.
    let rc = unsafe {
        AXUIElementCopyAttributeValue(e.as_CFTypeRef(), key(k).as_concrete_TypeRef(), &mut p)
    };
    if rc != 0 || p.is_null() {
        None
    } else {
        // SAFETY: A successful Copy call returned a non-null owned attribute.
        Some(unsafe { CFType::wrap_under_create_rule(p) })
    }
}
fn text(e: &CFType, k: &str, n: usize) -> String {
    attr(e, k)
        .and_then(|v| v.downcast_into::<CFString>())
        .map(|v| v.to_string().chars().take(n).collect())
        .unwrap_or_default()
}
fn window_bounds(window: &CFType) -> Option<Value> {
    let position = attr(window, "AXPosition")?;
    let size = attr(window, "AXSize")?;
    let mut origin = CGPoint::new(0., 0.);
    let mut extent = CGSize::new(0., 0.);
    // SAFETY: Verify both retained AXValues before asking Core Foundation
    // to write a CGPoint (1) and CGSize (2) to their respective buffers.
    let valid = unsafe {
        position.type_of() == AXValueGetTypeID()
            && size.type_of() == AXValueGetTypeID()
            && AXValueGetValue(position.as_CFTypeRef(), 1, ptr::addr_of_mut!(origin).cast()) != 0
            && AXValueGetValue(size.as_CFTypeRef(), 2, ptr::addr_of_mut!(extent).cast()) != 0
    };
    valid.then(|| json!({"x":origin.x,"y":origin.y,"width":extent.width,"height":extent.height}))
}
pub(super) fn configure_timeouts() {
    // SAFETY: Only a system-wide element changes the helper's own default
    // timeout, including independently returned window and child objects.
    let system = unsafe { AXUIElementCreateSystemWide() };
    if !system.is_null() {
        // SAFETY: A successful Create call transferred a live retain.
        let system = unsafe { CFType::wrap_under_create_rule(system) };
        // SAFETY: The element and timeout are valid for the call.
        unsafe {
            AXUIElementSetMessagingTimeout(system.as_CFTypeRef(), 0.65);
        }
    }
}

fn flag(element: &CFType, name: &str) -> Option<bool> {
    attr(element, name)
        .and_then(|v| v.downcast_into::<CFBoolean>())
        .map(bool::from)
}
fn minimized(window: &CFType) -> bool {
    flag(window, "AXMinimized") == Some(true)
}
fn file_item(root: &Root, e: &CFType, role: &str) -> Option<core_foundation::url::CFURL> {
    // AppKit exposes Finder item labels as settable text fields. Editing
    // one can rename the file. Only the actual input fields accept setText.
    if !matches!(root.panel, Some(FilePanel::Open | FilePanel::Save)) || role != "AXTextField" {
        return None;
    }
    attr(e, "AXURL")?.downcast_into()
}
fn elements(e: &CFType, k: &str, n: usize) -> Vec<CFType> {
    checked_elements(e, k, n).unwrap_or_default()
}
fn checked_elements(e: &CFType, k: &str, n: usize) -> Option<Vec<CFType>> {
    let mut p: CFArrayRef = ptr::null();
    // SAFETY: The element and key are live and p is writable array-pointer storage.
    let r = unsafe {
        AXUIElementCopyAttributeValues(
            e.as_CFTypeRef(),
            key(k).as_concrete_TypeRef(),
            0,
            n as isize,
            &mut p,
        )
    };
    // AXErrorAttributeUnsupported and AXErrorNoValue are valid leaves.
    // A timeout is not evidence that a child disappeared.
    if matches!(r, -25205 | -25212) {
        return Some(Vec::new());
    }
    if r != 0 || p.is_null() {
        return None;
    }
    // SAFETY: The Copy call succeeded and returned a non-null array owned by this function.
    let a: CFArray = unsafe { CFArray::wrap_under_create_rule(p) };
    Some(
        a.get_all_values()
            .into_iter()
            .take(n)
            .filter_map(|p| {
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is a non-null borrowed entry retained by the live array.
                let v = unsafe { CFType::wrap_under_get_rule(p) };
                // SAFETY: AXUIElementGetTypeID takes no arguments or pointers.
                if v.type_of() == unsafe { AXUIElementGetTypeID() } {
                    Some(v)
                } else {
                    None
                }
            })
            .collect(),
    )
}
fn actions(e: &CFType) -> Vec<String> {
    let mut p: CFArrayRef = ptr::null();
    // SAFETY: The element is live and p is writable array-pointer storage.
    if unsafe { AXUIElementCopyActionNames(e.as_CFTypeRef(), &mut p) } != 0 || p.is_null() {
        return Vec::new();
    }
    // SAFETY: The successful Copy call returned a non-null owned action-name array.
    let a: CFArray = unsafe { CFArray::wrap_under_create_rule(p) };
    a.get_all_values()
        .into_iter()
        .take(64)
        .filter_map(|p| {
            // SAFETY: The live action-name array retains this borrowed Core Foundation entry.
            unsafe { CFType::wrap_under_get_rule(p) }
                .downcast_into::<CFString>()
                .map(|v| v.to_string())
        })
        .collect()
}
fn secure(e: &CFType) -> bool {
    let role = text(e, "AXRole", 96);
    let sub = text(e, "AXSubrole", 96).to_ascii_lowercase();
    if role.is_empty() || sub.contains("secure") || sub.contains("password") {
        return true;
    }
    attr(e, "AXProtectedContent")
        .and_then(|v| v.downcast_into::<CFBoolean>())
        .is_some_and(bool::from)
}
fn save_destination(panel: Option<FilePanel>, role: &str, identifier: &str) -> bool {
    panel == Some(FilePanel::Save) && role == "AXPopUpButton" && identifier == "where popup"
}

// The Where popup exposes a display value but no AXStringForRange.
// Re-read the retained element so read_text can verify a changed folder.
fn folder_name(e: &CFType) -> io::Result<String> {
    if secure(e) {
        return Err(unavailable("Protected text cannot be read."));
    }
    let value = attr(e, "AXValue")
        .and_then(|v| v.downcast_into::<CFString>())
        .ok_or_else(|| unavailable("The Save panel no longer exposes its folder name."))?;
    if secure(e) {
        return Err(unavailable("This control became protected."));
    }
    Ok(value.to_string())
}

fn page(e: &CFType, offset: usize, limit: usize) -> io::Result<Value> {
    if secure(e) {
        return Err(unavailable("Protected text cannot be read."));
    }
    let count = attr(e, "AXNumberOfCharacters")
        .and_then(|v| v.downcast_into::<CFNumber>())
        .and_then(|n| n.to_i64())
        .filter(|n| *n >= 0)
        .ok_or_else(|| unavailable("This control has no bounded text interface."))?
        as usize;
    let start = offset.min(count);
    let len = (count - start).min(limit);
    if len == 0 {
        return Ok(
            json!({"text":"","offset":start,"limit":limit,"totalChars":count,"hasMore":false}),
        );
    }
    let range = core_foundation::base::CFRange::init(start as isize, len as isize);
    // SAFETY: Type 4 describes the initialized CFRange passed by address for this call.
    let range =
        unsafe { AXValueCreate(4, (&range as *const core_foundation::base::CFRange).cast()) };
    if range.is_null() {
        return Err(unavailable("Could not describe the requested text range."));
    }
    // SAFETY: AXValueCreate returned a non-null owned value.
    let range = unsafe { CFType::wrap_under_create_rule(range) };
    let mut out = ptr::null();
    // SAFETY: The input references are live and out is writable pointer storage.
    if unsafe {
        AXUIElementCopyParameterizedAttributeValue(
            e.as_CFTypeRef(),
            key("AXStringForRange").as_concrete_TypeRef(),
            range.as_CFTypeRef(),
            &mut out,
        )
    } != 0
        || out.is_null()
    {
        return Err(unavailable("This control does not expose a text page."));
    }
    // SAFETY: The Copy call succeeded and returned a non-null owned text value.
    let value = unsafe { CFType::wrap_under_create_rule(out) }
        .downcast_into::<CFString>()
        .ok_or_else(|| unavailable("The control returned unexpected text."))?
        .to_string();
    if secure(e) {
        return Err(unavailable("This control became protected."));
    }
    Ok(json!({
        "text": value.chars().take(limit).collect::<String>(),
        "offset": start,
        "limit": limit,
        "totalChars": count,
        "hasMore": start+len<count
    }))
}
pub fn accessible() -> bool {
    // SAFETY: AXIsProcessTrusted takes no pointers and only queries process permission.
    unsafe { AXIsProcessTrusted() }
}
pub fn diagnostics(prompt: bool) -> Value {
    // SAFETY: The framework key is live and the options dictionary outlives the trust check.
    let accessibility = unsafe {
        if prompt {
            let k = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
            let d = CFDictionary::from_CFType_pairs(&[(k, CFBoolean::true_value())]);
            AXIsProcessTrustedWithOptions(d.as_concrete_TypeRef())
        } else {
            accessible()
        }
    };
    json!({
        "protocolVersion": 7,
        "accessibility": accessibility,
        "screenRecording": visual::check(prompt),
        "pid": std::process::id()
    })
}
fn owned_by(e: &CFType, pid: i32) -> bool {
    let mut owner = 0;
    // SAFETY: The element is retained and the output slot is writable.
    unsafe { AXUIElementGetPid(e.as_CFTypeRef(), &mut owner) == 0 && owner == pid }
}

// AppKit reports sheets as the focused window but omits them from AXWindows.
// Present the top sheet in place of its covered host, only after following
// its same-process parent chain all the way to a listed window.
fn surfaces(app: &CFType, pid: i32, focused: Option<&CFType>) -> Vec<(CFType, Vec<CFType>)> {
    let mut roots: Vec<_> = elements(app, "AXWindows", 128)
        .into_iter()
        .map(|window| (window, Vec::new()))
        .collect();
    let Some(sheet) = focused else { return roots };
    if text(sheet, "AXRole", 96) != "AXSheet" {
        return roots;
    }
    let mut current = sheet.clone();
    let mut parents = Vec::new();
    while parents.len() < 24 && text(&current, "AXRole", 96) == "AXSheet" && owned_by(&current, pid)
    {
        let Some(parent) = attr(&current, "AXParent") else {
            break;
        };
        if parent == *sheet || parents.contains(&parent) || !owned_by(&parent, pid) {
            break;
        }
        parents.push(parent.clone());
        if text(&parent, "AXRole", 96) == "AXWindow" {
            if roots.iter().any(|(window, _)| window == &parent) {
                roots.retain(|(window, _)| window != sheet && !parents.contains(window));
                roots.insert(0, (sheet.clone(), parents));
            }
            break;
        }
        current = parent;
    }
    roots
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilePanel {
    Open,
    Save,
    Path,
}

fn file_panel(window: &CFType, parents: &[CFType]) -> Option<FilePanel> {
    let id = text(window, "AXIdentifier", 96);
    match id.as_str() {
        "open-panel" => Some(FilePanel::Open),
        "save-panel" => Some(FilePanel::Save),
        "GoToWindow"
            if matches!(
                text(parents.first()?, "AXIdentifier", 96).as_str(),
                "open-panel" | "save-panel"
            ) =>
        {
            Some(FilePanel::Path)
        }
        _ => None,
    }
}

#[derive(Clone)]
struct Root {
    parents: Vec<CFType>,
    panel: Option<FilePanel>,
    menu: Option<visual::Menu>,
    pid: i32,
    window: CFType,
    app: CFType,
    title: String,
    name: String,
    bundle: String,
    focused: bool,
}
impl Root {
    // Offer a new reference only across the exact panel ↔ path-sheet
    // boundary. Another window in this process is not a continuation.
    fn follows_panel(&self, previous: &Root) -> bool {
        if !self.focused
            || self.pid != previous.pid
            || self.menu.is_some()
            || previous.menu.is_some()
        {
            return false;
        }
        let (sheet, panel) = match (self.panel, previous.panel) {
            (Some(FilePanel::Path), Some(FilePanel::Open | FilePanel::Save)) => (self, previous),
            (Some(FilePanel::Open | FilePanel::Save), Some(FilePanel::Path)) => (previous, self),
            _ => return false,
        };
        sheet
            .parents
            .split_first()
            .is_some_and(|(parent, ancestors)| {
                parent == &panel.window && ancestors == panel.parents
            })
    }

    fn bounds(&self) -> io::Result<Value> {
        match &self.menu {
            Some(menu) if visual::menus(self.pid)?.contains(menu) => Ok(menu.bounds.clone()),
            Some(_) => Err(unavailable("The popup menu closed or moved.")),
            None => {
                window_bounds(&self.window).ok_or_else(|| unavailable("No frame for this window."))
            }
        }
    }
}
#[derive(Clone)]
struct Node {
    object: CFType,
    parent: Option<String>,
    role: String,
    subrole: String,
    identifier: String,
}
struct Look {
    input: input::InputStamp,
    frame: Option<Frame>,
    root: Root,
    nodes: HashMap<String, Node>,
}
impl Look {
    fn outside(&self, scope: &str) -> HashMap<String, Node> {
        self.nodes
            .iter()
            .filter(|(id, _)| {
                let mut at = Some(id.as_str());
                while let Some(key) = at {
                    if key == scope {
                        return false;
                    }
                    at = self.nodes.get(key).and_then(|n| n.parent.as_deref());
                }
                true
            })
            .map(|(k, n)| (k.clone(), n.clone()))
            .collect()
    }
}
#[derive(Default)]
pub struct Session {
    roots: HashMap<String, Root>,
    looks: VecDeque<(String, Look)>,
}
impl Session {
    fn find(&mut self, p: &Value) -> io::Result<Value> {
        let previous = p["checkRoot"].as_str().and_then(|id| self.roots.get(id));
        let closed = previous.is_some_and(|root| {
            let mut pid = 0;
            // SAFETY: A retained element and writable PID slot. Only a
            // definitive invalid-element response establishes closure.
            let rc = unsafe { AXUIElementGetPid(root.window.as_CFTypeRef(), &mut pid) };
            root.menu.as_ref().is_some_and(|m| {
                visual::menus(root.pid).is_ok_and(|all| !all.iter().any(|x| x.id == m.id))
            }) || rc == -25202
                || (rc == 0 && pid != root.pid)
                || NSRunningApplication::runningApplicationWithProcessIdentifier(root.pid).is_none()
        });
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        let mut roots = HashMap::new();
        let mut rows = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(8);
        for app in apps.iter().take(512) {
            let pid = app.processIdentifier();
            if pid <= 1 || p["pid"].as_i64().is_some_and(|v| v != pid as i64) {
                continue;
            }
            if Instant::now() >= deadline || rows.len() >= 256 {
                break;
            }
            // SAFETY: The validated positive PID names the application for this handle.
            let ax = unsafe { AXUIElementCreateApplication(pid) };
            if ax.is_null() {
                continue;
            }
            // SAFETY: The Create call returned a non-null owned AX reference.
            let ax = unsafe { CFType::wrap_under_create_rule(ax) };
            // SAFETY: The owned AX element remains live while the timeout is set.
            unsafe { AXUIElementSetMessagingTimeout(ax.as_CFTypeRef(), 0.5) };
            let name = app
                .localizedName()
                .map(|v| v.to_string())
                .unwrap_or_default();
            let bundle = app
                .bundleIdentifier()
                .map(|v| v.to_string())
                .unwrap_or_default();
            let focused = attr(&ax, "AXFocusedWindow");
            for (window, parents) in surfaces(&ax, pid, focused.as_ref()) {
                let panel = file_panel(&window, &parents);
                let mut title = text(&window, "AXTitle", 512);
                if title.is_empty() {
                    title = match panel {
                        Some(FilePanel::Open) => "Open",
                        Some(FilePanel::Save) => "Save",
                        Some(FilePanel::Path) => "Go to Folder",
                        None => "",
                    }
                    .into();
                }
                if title.is_empty() && name.is_empty() {
                    continue;
                }
                let reference = self
                    .roots
                    .iter()
                    .find(|(_, r)| {
                        r.pid == pid
                            && r.window == window
                            && r.parents == parents
                            && r.panel == panel
                            && r.menu.is_none()
                    })
                    .map(|(id, _)| id.clone())
                    .unwrap_or_else(|| format!("@w{}", Uuid::new_v4().simple()));
                let root = Root {
                    parents,
                    panel,
                    menu: None,
                    pid,
                    window: window.clone(),
                    app: ax.clone(),
                    title,
                    name: name.clone(),
                    bundle: bundle.clone(),
                    focused: app.isActive() && focused.as_ref() == Some(&window),
                };
                let subrole = text(&root.window, "AXSubrole", 96);
                let kind = if root.panel.is_some()
                    || !root.parents.is_empty()
                    || subrole.contains("Dialog")
                {
                    "dialog"
                } else if subrole.contains("Popover") || text(&window, "AXRole", 96) == "AXPopover"
                {
                    "popover"
                } else {
                    "window"
                };
                if root.focused {
                    for menu in visual::menus(pid).unwrap_or_default() {
                        let id = self
                            .roots
                            .iter()
                            .find(|(_, r)| {
                                r.pid == pid && r.window == window && r.menu.as_ref() == Some(&menu)
                            })
                            .map(|(id, _)| id.clone())
                            .unwrap_or_else(|| format!("@m{}", Uuid::new_v4().simple()));
                        rows.push(
                            json!({"rootRef":id,"title":"Menu","appName":name,"bundleId":bundle,
                            "pid":pid,"kind":"menu","isFocused":true,"bounds":menu.bounds,
                            "isOnscreen":true,"windowId":menu.id,"zOrder":rows.len()}),
                        );
                        roots.insert(
                            id,
                            Root {
                                menu: Some(menu),
                                title: "Menu".into(),
                                ..root.clone()
                            },
                        );
                    }
                }
                rows.push(json!({
                    "rootRef": reference,
                    "title": root.title,
                    "appName": root.name,
                    "bundleId": root.bundle,
                    "pid": pid,
                    "kind": kind,
                    "isFocused": root.focused,
                    "panelTransition": previous.is_some_and(|prior| root.follows_panel(prior)),
                    "isModal": !root.parents.is_empty(),
                    "bounds": window_bounds(&root.window),
                    "isMinimized": attr(&root.window, "AXMinimized").and_then(|v| v.downcast_into::<CFBoolean>()).map(bool::from),
                    "zOrder": rows.len()
                }));
                roots.insert(reference, root);
            }
        }
        // A targeted query refreshes one application's windows. Keep other
        // apps' handles available to a turn that switches between them.
        if let Some(queried) = p["pid"].as_i64() {
            roots.extend(self.roots.drain().filter(|(_, r)| {
                i64::from(r.pid) != queried
                    && NSRunningApplication::runningApplicationWithProcessIdentifier(r.pid)
                        .is_some()
            }));
        }
        self.roots = roots;
        Ok(json!({"roots":rows,"closedRoot":closed}))
    }
    pub fn run(&mut self, cmd: &str, p: &Value, active: impl Fn() -> bool) -> io::Result<Value> {
        if !active() {
            return Err(unavailable("The person took over."));
        }
        if cmd == "listRoots" {
            return self.find(p);
        }
        if cmd == "look" {
            let root = self
                .roots
                .get(p["rootRef"].as_str().unwrap_or(""))
                .ok_or_else(|| unavailable("Choose a current window."))?
                .clone();
            check_root(&root)?;
            let id = Uuid::new_v4().to_string();
            let mut look = Look {
                input: input::input_stamp(),
                frame: None,
                root,
                nodes: HashMap::new(),
            };
            // expand_ui grafts this subtree into the previous outline. Keep
            // the handles outside it valid in the successor observation.
            let (target, parent) = if let Some(scope) = p["scopeRef"].as_str() {
                let base = self
                    .looks
                    .iter()
                    .find(|(id, _)| Some(id.as_str()) == p["baseLookId"].as_str())
                    .map(|(_, l)| l)
                    .filter(|l| {
                        l.root.pid == look.root.pid
                            && l.root.window == look.root.window
                            && l.root.menu == look.root.menu
                    })
                    .ok_or_else(|| unavailable("This observation has expired."))?;
                let node = check_node(base, scope)?;
                look.nodes = base.outside(scope);
                look.frame = base.frame;
                look.input = base.input;
                (node.object.clone(), node.parent.clone())
            } else {
                (look.root.window.clone(), None)
            };
            let ocr = p["recognizeText"] == true;
            let mut image = Value::Null;
            if p["includeImage"] == true {
                let w = &look.root.window;
                if minimized(w) {
                    return Err(unavailable(
                        "The window is minimized. Use focus to restore it, then observe again.",
                    ));
                }
                let bounds = look.root.bounds()?;
                let pinned = look.root.menu.as_ref().map(|menu| menu.id);
                let name = if pinned.is_some() {
                    String::new()
                } else {
                    text(w, "AXTitle", usize::MAX)
                };
                let (frame, packet) = Frame::capture(look.root.pid, &bounds, &name, ocr, pinned)?;
                look.frame = Some(frame);
                image = packet;
            }
            if !active() {
                return Err(unavailable("The person took over."));
            }
            let mut scan = Scan::new(&look, p, Duration::from_secs(8));
            scan.summarize_save_columns =
                look.root.panel == Some(FilePanel::Save) && p["scopeRef"].is_null();
            let mut outline = if look.root.menu.is_some() {
                look.root.bounds()?;
                json!({"role":"Menu","ref":format!("menu-{id}"),"title":"Menu · use visualText to locate items","children":[]})
            } else {
                snapshot(&mut look, &target, parent, 0, &mut scan)
            };
            if let Some(frame) = look.frame {
                check_root(&look.root)?;
                frame.verify(&look.root.bounds()?)?;
                if let Some(lines) = image
                    .get_mut("lines")
                    .map(Value::take)
                    .and_then(|v| v.as_array().cloned())
                {
                    if let Some(children) = outline["children"].as_array_mut() {
                        for (index, line) in lines.into_iter().enumerate() {
                            children.push(json!({"role":"RecognizedText","pictureOnly":true,
                                "ref":format!("ocr-{id}-{index}"),"title":line["text"],"rect":line["rect"]}));
                        }
                    }
                } else if ocr {
                    image["ocrUnavailable"] = true.into();
                }
            }
            let complete = scan.complete;
            if self.looks.len() >= 8 {
                self.looks.pop_front();
            }
            let panel = look.root.panel.filter(|_| look.root.menu.is_none());
            self.looks.push_back((id.clone(), look));
            let mut answer = json!({"lookId":id,"outline":outline,"complete":complete,"readText":{"executed":ocr}});
            match panel {
                Some(FilePanel::Open) => answer["openPanel"] = true.into(),
                Some(FilePanel::Save) => answer["savePanel"] = true.into(),
                _ => {}
            }
            if !image.is_null() {
                answer["image"] = image;
            }
            return Ok(answer);
        }
        let look = self
            .looks
            .iter_mut()
            .find(|(id, _)| Some(id.as_str()) == p["lookId"].as_str())
            .map(|(_, l)| l)
            .ok_or_else(|| unavailable("This observation has expired."))?;
        check_root(&look.root)?;
        if cmd == "testCondition" {
            if look.root.menu.is_some() {
                return Err(unavailable(
                    "Check popup menu changes with a fresh visualText observation.",
                ));
            }
            return condition(look, p);
        }
        if cmd == "act" && p["action"].as_str().is_some_and(input::physical) {
            return input::run(look, p, &active);
        }
        let reference = if cmd == "act" {
            &p["target"]["ref"]
        } else {
            &p["elementRef"]
        };
        let node = check_node(look, reference.as_str().unwrap_or(""))?;
        if cmd == "readText" {
            let offset = p["offset"].as_u64().unwrap_or(0);
            let limit = p["limit"].as_u64().unwrap_or(12288).clamp(1, 12288) as usize;
            if save_destination(look.root.panel, &node.role, &node.identifier) {
                return Ok(amplefile_computer::mac_text_page(
                    &folder_name(&node.object)?,
                    offset,
                    limit,
                ));
            }
            return page(&node.object, offset as usize, limit);
        }
        if cmd != "act" {
            return Err(unavailable("Unknown accessibility operation."));
        }
        // Recheck the same retained button. Never redirect input to another
        // control when a dynamic interface repurposes this button.
        if let Some(label) = p["params"].get("label") {
            let title = text(&node.object, "AXTitle", usize::MAX);
            let name = if title.is_empty() {
                text(&node.object, "AXDescription", usize::MAX)
            } else {
                title
            };
            if node.role != "AXButton" || name.is_empty() || label.as_str() != Some(name.as_str()) {
                return Err(unavailable(
                    "The button label changed. Observe the window again.",
                ));
            }
        }
        if !active() {
            return Err(unavailable("The person took over."));
        }
        if look.root.panel.is_some() && look.input != input::input_stamp() {
            return Err(unavailable(
                "Input changed since observing the file panel. Check the selection again.",
            ));
        }
        if flag(&node.object, "AXEnabled") == Some(false) {
            return Err(unavailable(
                "This control is disabled. Observe the window again.",
            ));
        }
        let result = match p["action"].as_str() {
            Some("press") if actions(&node.object).iter().any(|v| v == "AXPress") => {
                if !active() {
                    return Err(unavailable("Input was cancelled."));
                }
                // SAFETY: The observed node is live and its action list attests to AXPress.
                unsafe {
                    AXUIElementPerformAction(
                        node.object.as_CFTypeRef(),
                        key("AXPress").as_concrete_TypeRef(),
                    )
                }
            }
            Some("setText")
                if matches!(
                    node.role.as_str(),
                    "AXTextField" | "AXTextArea" | "AXComboBox"
                ) && !secure(&node.object)
                    && file_item(&look.root, &node.object, &node.role).is_none()
                    && settable(&node.object) =>
            {
                let value = p["params"]["text"]
                    .as_str()
                    .ok_or_else(|| unavailable("Invalid text."))?;
                let value = key(value);
                if !active() {
                    return Err(unavailable("Input was cancelled."));
                }
                // SAFETY: The node and both temporary strings are live, with the attribute checked above.
                unsafe {
                    AXUIElementSetAttributeValue(
                        node.object.as_CFTypeRef(),
                        key("AXValue").as_concrete_TypeRef(),
                        value.as_CFTypeRef(),
                    )
                }
            }
            _ => {
                return Err(unavailable(
                    "This control does not support the requested Mac accessibility action.",
                ))
            }
        };
        if result != 0 {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "The Mac application did not acknowledge the action. Observe before trying again.",
            ));
        }
        Ok(json!({"outcome":"unknown","performed":{"delivery":"ax","mechanism":"Accessibility"}}))
    }
}
fn settable(e: &CFType) -> bool {
    let mut flag = 0u8;
    // SAFETY: The AX element and key are live and flag is writable result storage.
    unsafe {
        AXUIElementIsAttributeSettable(
            e.as_CFTypeRef(),
            key("AXValue").as_concrete_TypeRef(),
            &mut flag,
        ) == 0
            && flag != 0
    }
}
fn check_root(r: &Root) -> io::Result<()> {
    if !owned_by(&r.window, r.pid)
        || NSRunningApplication::runningApplicationWithProcessIdentifier(r.pid).is_none()
        || !surfaces(&r.app, r.pid, attr(&r.app, "AXFocusedWindow").as_ref())
            .iter()
            .any(|(window, parents)| window == &r.window && parents == &r.parents)
        || file_panel(&r.window, &r.parents) != r.panel
    {
        return Err(unavailable(
            "The window closed or its active sheet changed. Find the focused window again.",
        ));
    }
    Ok(())
}
fn check_node<'a>(look: &'a Look, ref_id: &str) -> io::Result<&'a Node> {
    let n = look
        .nodes
        .get(ref_id)
        .ok_or_else(|| unavailable("The element does not belong to this observation."))?;
    let mut v = n;
    for _ in 0..=24 {
        if !owned_by(&v.object, look.root.pid)
            || text(&v.object, "AXRole", 96) != v.role
            || text(&v.object, "AXSubrole", 96) != v.subrole
            || text(&v.object, "AXIdentifier", 192) != v.identifier
        {
            return Err(unavailable("The observed control changed."));
        }
        if v.object == look.root.window {
            return Ok(n);
        }
        let expected = v
            .parent
            .as_ref()
            .and_then(|id| look.nodes.get(id))
            .ok_or_else(|| unavailable("The observed ancestry changed."))?;
        let actual = attr(&v.object, "AXParent")
            .ok_or_else(|| unavailable("Could not validate the observed ancestry."))?;
        if actual != expected.object {
            return Err(unavailable("The observed control moved."));
        }
        v = expected;
    }
    Err(unavailable("The observed ancestry is too deep."))
}
struct Scan {
    focused: Option<CFType>,
    limit: usize,
    deadline: Instant,
    read_text: bool,
    summarize_save_columns: bool,
    complete: bool,
}
impl Scan {
    fn new(look: &Look, p: &Value, budget: Duration) -> Self {
        let count = p["maxNodes"].as_u64().unwrap_or(512).clamp(1, 512) as usize;
        Self {
            focused: attr(&look.root.app, "AXFocusedUIElement"),
            limit: (look.nodes.len() + count).min(4096),
            deadline: Instant::now() + budget,
            read_text: p["readText"] != "never",
            summarize_save_columns: false,
            complete: true,
        }
    }
}
// AppKit can put hundreds of ancestor items in a nested split group
// before the filename, destination and confirmation controls.
fn panel_child_priority(role: &str) -> u8 {
    match role {
        "AXSplitGroup" | "AXBrowser" | "AXTable" | "AXOutline" => 1,
        "AXScrollArea" => 2,
        _ => 0,
    }
}

fn fold_column<T: PartialEq>(children: &mut Vec<T>, mut selected: Vec<T>, visible: Vec<T>) -> bool {
    if selected.is_empty() || visible.is_empty() || visible.len() >= children.len() {
        return false;
    }
    for child in visible {
        if !selected.contains(&child) {
            selected.push(child);
        }
    }
    if selected.len() >= children.len() {
        return false;
    }
    *children = selected;
    true
}

fn snapshot(
    look: &mut Look,
    e: &CFType,
    parent: Option<String>,
    depth: usize,
    scan: &mut Scan,
) -> Value {
    if depth > 20
        || look.nodes.len() >= scan.limit
        || Instant::now() >= scan.deadline
        || look.nodes.values().any(|n| n.object == *e)
    {
        scan.complete = false;
        return Value::Null;
    }
    let role = text(e, "AXRole", 96);
    if role.is_empty() {
        scan.complete = false;
    }
    let subrole = text(e, "AXSubrole", 96);
    let identifier = text(e, "AXIdentifier", 192);
    // A traversal position is not a stable native identity.
    let id = format!("n{}", Uuid::new_v4().simple());
    let mut name = text(e, "AXTitle", 384);
    let desc = text(e, "AXDescription", 256);
    let protected = secure(e);
    let item = file_item(&look.root, e, &role);
    let selected = item.is_some() && !protected && flag(e, "AXSelected") == Some(true);
    let input =
        item.is_none() && matches!(role.as_str(), "AXTextField" | "AXTextArea" | "AXComboBox");
    let disabled = (input || role == "AXButton") && flag(e, "AXEnabled") == Some(false);
    let can_set = !disabled && !protected && input && settable(e);
    let readable = !protected && attr(e, "AXNumberOfCharacters").is_some();
    let destination = save_destination(look.root.panel, &role, &identifier);
    let filename = look.root.panel == Some(FilePanel::Save)
        && role == "AXTextField"
        && identifier == "saveAsNameTextField";
    let val = if !scan.read_text || protected {
        None
    } else if destination {
        // This is the displayed folder name, not an absolute path.
        folder_name(e).ok()
    } else if readable {
        page(e, 0, 512)
            .ok()
            .and_then(|p| p["text"].as_str().map(str::to_owned))
    } else if matches!(
        role.as_str(),
        "AXStaticText" | "AXHeading" | "AXCheckBox" | "AXRadioButton"
    ) {
        // Many labels and toggle states have AXValue but no text range API.
        attr(e, "AXValue").and_then(|v| {
            if let Some(s) = v.downcast::<CFString>() {
                Some(s.to_string().chars().take(512).collect::<String>())
            } else {
                v.downcast_into::<CFNumber>()?
                    .to_i64()
                    .map(|n| n.to_string())
            }
        })
    } else {
        None
    };
    // AppKit and SwiftUI commonly expose a button name through its
    // description, and static labels through AXValue. Never use an edit
    // field's contents as its name.
    if name.is_empty() && !protected {
        if let Some(url) = item.filter(|_| scan.read_text) {
            name = selected
                .then(|| url.to_path())
                .flatten()
                .and_then(|path| path.to_str().map(str::to_owned))
                .or_else(|| val.clone())
                .unwrap_or_default();
        } else if look.root.panel == Some(FilePanel::Path) && identifier == "PathTextField" {
            name = "Go to Folder".into();
        } else if filename {
            name = attr(e, "AXTitleUIElement")
                .filter(|label| text(label, "AXRole", 96) == "AXStaticText" && !secure(label))
                .map(|label| text(&label, "AXValue", 256))
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| "Save As".into());
        } else if !desc.is_empty() {
            name.clone_from(&desc);
        } else if input {
            name = text(e, "AXPlaceholderValue", 256);
        } else if matches!(role.as_str(), "AXStaticText" | "AXHeading") {
            name = val.clone().unwrap_or_default();
        }
    }
    let press = !disabled && actions(e).iter().any(|a| a == "AXPress");
    look.nodes.insert(
        id.clone(),
        Node {
            object: e.clone(),
            parent,
            role: role.clone(),
            subrole: subrole.clone(),
            identifier: identifier.clone(),
        },
    );
    let room = scan.limit - look.nodes.len();
    let mut raw = checked_elements(e, "AXChildren", room + 1).unwrap_or_else(|| {
        scan.complete = false;
        Vec::new()
    });
    let mut folded_column = false;
    if look.root.panel.is_some() {
        // A large directory can exhaust a page before the selected file
        // or the confirmation buttons. Keep these visible in the outline.
        if role == "AXSplitGroup" {
            raw.sort_by_cached_key(|child| panel_child_priority(&text(child, "AXRole", 96)));
        } else if role == "AXScrollArea"
            && look.nodes[&id]
                .parent
                .as_ref()
                .and_then(|p| look.nodes.get(p))
                .is_some_and(|parent| parent.role == "AXBrowser")
        {
            // In column view the current folder follows all its ancestors.
            raw.reverse();
        } else if role == "AXList" && scan.summarize_save_columns && !raw.is_empty() {
            // AppKit includes all the offscreen siblings in every ancestor
            // column. Keep the highlighted path and visible items on the
            // initial pass. A scoped expansion still uses the full list.
            let selected = elements(e, "AXSelectedChildren", room);
            if !selected.is_empty() {
                let visible = elements(e, "AXVisibleChildren", room);
                folded_column = fold_column(&mut raw, selected, visible);
            }
        } else if matches!(role.as_str(), "AXOutline" | "AXTable") {
            let selected = elements(e, "AXSelectedRows", room);
            if !selected.is_empty() {
                raw.retain(|child| !selected.contains(child));
                raw.splice(0..0, selected);
            }
        }
    }
    let count = raw.len();
    let mut children = Vec::new();
    for child in raw.into_iter().take(room) {
        if look.nodes.len() >= scan.limit || Instant::now() >= scan.deadline {
            break;
        }
        let row = snapshot(look, &child, Some(id.clone()), depth + 1, scan);
        if !row.is_null() {
            children.push(row);
        }
    }
    let truncated = folded_column || count > children.len();
    scan.complete &= !truncated;
    json!({
        "ref": id,
        "role": role.trim_start_matches("AX"),
        "title": name,
        "rect": look.frame.and_then(|frame| window_bounds(e).and_then(|r| frame.pixel_bounds(&r))),
        "subrole": subrole,
        "identifier": identifier,
        "isTextInput": input && !protected && !disabled,
        "focused": scan.focused.as_ref() == Some(e),
        "selected": selected,
        "disabled": disabled,
        "truncated": truncated,
        "description": desc,
        "value": val,
        "valueReadable": readable || (destination && val.is_some()),
        "showPanelValue": (destination || filename) && val.is_some(),
        "canPress": press,
        "canSetValue": can_set,
        "children": children
    })
}
fn condition(look: &Look, p: &Value) -> io::Result<Value> {
    let mut fresh = Look {
        input: Default::default(),
        frame: None,
        root: look.root.clone(),
        nodes: HashMap::new(),
    };
    let root = if let Some(id) = p["scopeRef"].as_str() {
        check_node(look, id)?.object.clone()
    } else {
        look.root.window.clone()
    };
    let mut scan = Scan::new(&fresh, p, Duration::from_secs(3));
    let mut outline = snapshot(&mut fresh, &root, None, 0, &mut scan);
    // Exact checks must compare the actual field, even if the window
    // outline shows only its opening characters.
    if p["scopeExact"] == true
        && p["value"].is_string()
        && outline["value"].is_string()
        && !secure(&root)
    {
        if let Some(value) = attr(&root, "AXValue").and_then(|v| v.downcast_into::<CFString>()) {
            outline["value"] = value.to_string().into();
        }
    }
    Ok(condition_result(&outline, p, scan.complete))
}
fn condition_result(outline: &Value, p: &Value, complete: bool) -> Value {
    fn matches(n: &Value, p: &Value, deep: bool) -> bool {
        let text = p["text"].as_str().map(str::to_lowercase);
        let role = p["role"].as_str().map(str::to_lowercase);
        let val = p["value"].as_str().map(str::to_lowercase);
        let here = text.as_ref().is_none_or(|t| {
            ["title", "description", "value"]
                .iter()
                .any(|k| n[k].as_str().unwrap_or("").to_lowercase().contains(t))
        }) && role
            .as_ref()
            .is_none_or(|r| n["role"].as_str().unwrap_or("").to_lowercase() == *r)
            && val
                .as_ref()
                .is_none_or(|v| n["value"].as_str().is_some_and(|s| s.to_lowercase() == *v));
        here || deep
            && n["children"]
                .as_array()
                .is_some_and(|children| children.iter().any(|c| matches(c, p, true)))
    }
    let present = matches(outline, p, p["scopeExact"] != true);
    let done = if p["gone"] == true {
        !present && complete
    } else {
        present
    };
    json!({"found":done,"complete":complete})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_values_and_partial_scans_cannot_confirm_absence() {
        let row = json!({"role":"Window","value":null,"children":[{"title":"Save"}]});
        assert_eq!(
            condition_result(&row, &json!({"scopeExact":true,"value":""}), true)["found"],
            false
        );
        assert_eq!(
            condition_result(&row, &json!({"text":"Save","scopeExact":true}), true)["found"],
            false
        );
        assert_eq!(
            condition_result(&row, &json!({"text":"save"}), true)["found"],
            true
        );
        for complete in [false, true] {
            assert_eq!(
                condition_result(&row, &json!({"text":"Cancel","gone":true}), complete)["found"],
                complete
            );
        }
    }

    #[test]
    fn only_the_save_folder_picker_reads_a_live_popup_value() {
        let save = Some(FilePanel::Save);
        assert!(save_destination(save, "AXPopUpButton", "where popup"));
        assert!(!save_destination(
            Some(FilePanel::Open),
            "AXPopUpButton",
            "where popup"
        ));
        assert!(!save_destination(save, "AXTextField", "where popup"));
        assert!(!save_destination(save, "AXPopUpButton", "format"));
        assert_eq!(
            amplefile_computer::mac_text_page("🦊 Files", 1, 2)["text"],
            "🦊"
        );
    }

    #[test]
    fn folded_columns_preserve_the_path_and_do_not_hide_an_unreported_list() {
        let mut all = vec![1, 2, 3, 4, 5, 6];
        assert!(!fold_column(&mut all, vec![], vec![2]));
        assert!(!fold_column(&mut all, vec![1], vec![]));
        assert_eq!(all.len(), 6);
        assert!(fold_column(&mut all, vec![4], vec![2, 3, 4]));
        assert_eq!(all, vec![4, 2, 3]);
        assert!(fold_column(&mut all, vec![4], vec![2]));
        assert_eq!(all, vec![4, 2]);
    }

    #[test]
    fn save_panel_controls_precede_the_browser_and_sidebar() {
        let mut roles = [
            "AXScrollArea",
            "AXSplitGroup",
            "AXPopUpButton",
            "AXTextField",
            "AXButton",
        ];
        roles.sort_by_key(|role| panel_child_priority(role));
        assert_eq!(
            roles,
            [
                "AXPopUpButton",
                "AXTextField",
                "AXButton",
                "AXSplitGroup",
                "AXScrollArea"
            ]
        );
    }

    #[test]
    fn only_the_focused_path_sheet_and_its_own_panel_are_linked() {
        let ax = |name| CFString::new(name).as_CFType();
        let panel = Root {
            pid: 42,
            menu: None,
            window: ax("picker"),
            app: ax("app"),
            parents: vec![ax("host")],
            panel: Some(FilePanel::Open),
            title: "Open".into(),
            name: "Bench".into(),
            bundle: "sample".into(),
            focused: true,
        };
        let mut sheet = Root {
            window: ax("sheet"),
            panel: Some(FilePanel::Path),
            parents: vec![panel.window.clone(), ax("host")],
            ..panel.clone()
        };
        assert!(sheet.follows_panel(&panel));
        assert!(panel.follows_panel(&sheet));
        assert!(!panel.follows_panel(&panel));
        let save = Root {
            panel: Some(FilePanel::Save),
            ..panel.clone()
        };
        assert!(save.follows_panel(&sheet));
        assert!(sheet.follows_panel(&save));
        sheet.focused = false;
        assert!(!sheet.follows_panel(&panel));
        sheet.focused = true;
        sheet.pid = 43;
        assert!(!sheet.follows_panel(&panel));
        sheet.pid = 42;
        sheet.parents[1] = ax("other host");
        assert!(!panel.follows_panel(&sheet));
        sheet.parents = vec![ax("other picker"), ax("host")];
        assert!(!sheet.follows_panel(&panel));
    }

    #[test]
    fn expanding_a_subtree_preserves_ancestors_and_siblings_only() {
        // Only exercise the map. No Accessibility calls or system permissions.
        let object = CFString::new("fixture").as_CFType();
        let root = Root {
            parents: Vec::new(),
            panel: None,
            pid: 42,
            app: object.clone(),
            window: object.clone(),
            menu: None,
            name: "Bench".into(),
            title: "Orders".into(),
            bundle: "example.test".into(),
            focused: false,
        };
        let mut look = Look {
            input: Default::default(),
            frame: None,
            root,
            nodes: HashMap::new(),
        };
        for (id, parent) in [
            ("root", None),
            ("group", Some("root")),
            ("field", Some("group")),
            ("button", Some("root")),
        ] {
            look.nodes.insert(
                id.into(),
                Node {
                    object: object.clone(),
                    parent: parent.map(str::to_owned),
                    role: String::new(),
                    subrole: String::new(),
                    identifier: id.into(),
                },
            );
        }
        let retained = look.outside("group");
        assert_eq!(retained.len(), 2);
        assert_eq!(retained["button"].parent.as_deref(), Some("root"));
        assert!(retained.contains_key("root"));
        assert!(look.outside("root").is_empty());
        let scan = Scan::new(
            &look,
            &json!({"maxNodes":30,"readText":"never"}),
            Duration::from_secs(1),
        );
        assert!(!scan.read_text);
        assert_eq!(scan.limit, 34);
    }
}
