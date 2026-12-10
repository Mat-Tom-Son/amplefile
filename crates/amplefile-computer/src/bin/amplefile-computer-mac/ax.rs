//! Apple accessibility objects stay on the helper thread. Every effect
//! rechecks the owning process, top-level window, role and parent ancestry.
use core_foundation::{
    array::{CFArray, CFArrayRef},
    base::{CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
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
    fn AXUIElementCopyParameterizedAttributeValue(
        e: CFTypeRef,
        key: CFStringRef,
        range: CFTypeRef,
        out: *mut CFTypeRef,
    ) -> i32;
}
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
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
fn elements(e: &CFType, k: &str, n: usize) -> Vec<CFType> {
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
    if r != 0 || p.is_null() {
        return Vec::new();
    }
    // SAFETY: The Copy call succeeded and returned a non-null array owned by this function.
    let a: CFArray = unsafe { CFArray::wrap_under_create_rule(p) };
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
        .collect()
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
pub fn diagnostics(prompt: bool) -> Value {
    // SAFETY: The framework key is live and the options dictionary outlives the trust check.
    let accessibility = unsafe {
        if prompt {
            let k = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
            let d = CFDictionary::from_CFType_pairs(&[(k, CFBoolean::true_value())]);
            AXIsProcessTrustedWithOptions(d.as_concrete_TypeRef())
        } else {
            AXIsProcessTrusted()
        }
    };
    json!({
        "protocolVersion": 7,
        "accessibility": accessibility,
        // SAFETY: The preflight check takes no pointers and only queries process permission.
        "screenRecording": unsafe{CGPreflightScreenCaptureAccess()},
        "pid": std::process::id()
    })
}
#[derive(Clone)]
struct Root {
    pid: i32,
    window: CFType,
    app: CFType,
    title: String,
    name: String,
    bundle: String,
    focused: bool,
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
    root: Root,
    nodes: HashMap<String, Node>,
}
#[derive(Default)]
pub struct Session {
    roots: HashMap<String, Root>,
    looks: VecDeque<(String, Look)>,
}
impl Session {
    fn find(&mut self, p: &Value) -> io::Result<Value> {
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
            for window in elements(&ax, "AXWindows", 64) {
                let title = text(&window, "AXTitle", 512);
                if title.is_empty() && name.is_empty() {
                    continue;
                }
                let reference = self
                    .roots
                    .iter()
                    .find(|(_, r)| r.pid == pid && r.window == window)
                    .map(|(id, _)| id.clone())
                    .unwrap_or_else(|| format!("@w{}", Uuid::new_v4().simple()));
                let root = Root {
                    pid,
                    window,
                    app: ax.clone(),
                    title,
                    name: name.clone(),
                    bundle: bundle.clone(),
                    focused: app.isActive(),
                };
                let kind = if text(&root.window, "AXSubrole", 96).contains("Dialog") {
                    "dialog"
                } else {
                    "window"
                };
                rows.push(json!({
                    "rootRef": reference,
                    "title": root.title,
                    "appName": root.name,
                    "bundleId": root.bundle,
                    "pid": pid,
                    "kind": kind,
                    "isFocused": root.focused,
                    "zOrder": rows.len()
                }));
                roots.insert(reference, root);
            }
        }
        self.roots = roots;
        Ok(json!({"roots":rows}))
    }
    pub fn run(&mut self, cmd: &str, p: &Value, active: impl Fn() -> bool) -> io::Result<Value> {
        // SAFETY: AXIsProcessTrusted takes no pointers and only queries process permission.
        if !active() || !unsafe { AXIsProcessTrusted() } {
            return Err(unavailable(
                "Allow AmpleFile Computer in Accessibility settings.",
            ));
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
                root: root.clone(),
                nodes: HashMap::new(),
            };
            let mut complete = true;
            let outline = snapshot(
                &mut look,
                &root.window,
                None,
                0,
                &mut complete,
                Instant::now() + Duration::from_secs(8),
            );
            if self.looks.len() >= 8 {
                self.looks.pop_front();
            }
            self.looks.push_back((id.clone(), look));
            return Ok(json!({"lookId":id,"outline":outline,"complete":complete}));
        }
        let look = self
            .looks
            .iter()
            .find(|(id, _)| Some(id.as_str()) == p["lookId"].as_str())
            .map(|(_, l)| l)
            .ok_or_else(|| unavailable("This observation has expired."))?;
        check_root(&look.root)?;
        if cmd == "testCondition" {
            return condition(look, p);
        }
        let reference = if cmd == "act" {
            &p["target"]["ref"]
        } else {
            &p["elementRef"]
        };
        let node = check_node(look, reference.as_str().unwrap_or(""))?;
        if cmd == "readText" {
            return page(
                &node.object,
                p["offset"].as_u64().unwrap_or(0) as usize,
                p["limit"].as_u64().unwrap_or(12288).clamp(1, 12288) as usize,
            );
        }
        if cmd != "act" {
            return Err(unavailable("Unknown accessibility operation."));
        }
        if !active() {
            return Err(unavailable("The person took over."));
        }
        let result = match p["action"].as_str() {
            // SAFETY: The observed node is live and its action list attests to AXPress.
            Some("press") if actions(&node.object).iter().any(|v| v == "AXPress") => unsafe {
                AXUIElementPerformAction(
                    node.object.as_CFTypeRef(),
                    key("AXPress").as_concrete_TypeRef(),
                )
            },
            Some("setText") if !secure(&node.object) && settable(&node.object) => {
                let value = p["params"]["text"]
                    .as_str()
                    .filter(|t| t.len() <= 32768)
                    .ok_or_else(|| unavailable("Invalid text."))?;
                // SAFETY: The node and both temporary strings are live, with the attribute checked above.
                unsafe {
                    AXUIElementSetAttributeValue(
                        node.object.as_CFTypeRef(),
                        key("AXValue").as_concrete_TypeRef(),
                        key(value).as_CFTypeRef(),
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
            return Err(unavailable(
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
    let mut pid = 0;
    // SAFETY: The observed window is retained and pid is writable result storage.
    if unsafe { AXUIElementGetPid(r.window.as_CFTypeRef(), &mut pid) } != 0
        || pid != r.pid
        || NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_none()
        || !elements(&r.app, "AXWindows", 128).contains(&r.window)
    {
        return Err(unavailable("The observed application or window changed."));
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
        let mut pid = 0;
        // SAFETY: The retained element is live and pid is writable result storage.
        if unsafe { AXUIElementGetPid(v.object.as_CFTypeRef(), &mut pid) } != 0
            || pid != look.root.pid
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
fn snapshot(
    look: &mut Look,
    e: &CFType,
    parent: Option<String>,
    depth: usize,
    complete: &mut bool,
    deadline: Instant,
) -> Value {
    if depth > 20
        || look.nodes.len() >= 512
        || Instant::now() >= deadline
        || look.nodes.values().any(|n| n.object == *e)
    {
        *complete = false;
        return Value::Null;
    }
    let role = text(e, "AXRole", 96);
    let subrole = text(e, "AXSubrole", 96);
    let identifier = text(e, "AXIdentifier", 192);
    let id = format!("n{}", look.nodes.len() + 1);
    let name = text(e, "AXTitle", 384);
    let desc = text(e, "AXDescription", 256);
    let protected = secure(e);
    let can_set = !protected && settable(e);
    let readable = !protected && attr(e, "AXNumberOfCharacters").is_some();
    let val = if readable {
        page(e, 0, 512)
            .ok()
            .and_then(|p| p["text"].as_str().map(str::to_owned))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let press = actions(e).iter().any(|a| a == "AXPress");
    look.nodes.insert(
        id.clone(),
        Node {
            object: e.clone(),
            parent,
            role: role.clone(),
            subrole,
            identifier,
        },
    );
    let room = (512 - look.nodes.len()).min(128);
    let raw = elements(e, "AXChildren", room + 1);
    if raw.len() > room {
        *complete = false;
    }
    let children: Vec<_> = raw
        .into_iter()
        .take(room)
        .map(|c| snapshot(look, &c, Some(id.clone()), depth + 1, complete, deadline))
        .filter(|v| !v.is_null())
        .collect();
    json!({
        "ref": id,
        "role": role.trim_start_matches("AX"),
        "title": name,
        "description": desc,
        "value": val,
        "valueReadable": readable,
        "canPress": press,
        "canSetValue": can_set,
        "children": children
    })
}
fn condition(look: &Look, p: &Value) -> io::Result<Value> {
    let mut fresh = Look {
        root: look.root.clone(),
        nodes: HashMap::new(),
    };
    let mut complete = true;
    let root = if let Some(id) = p["scopeRef"].as_str() {
        check_node(look, id)?.object.clone()
    } else {
        look.root.window.clone()
    };
    let outline = snapshot(
        &mut fresh,
        &root,
        None,
        0,
        &mut complete,
        Instant::now() + Duration::from_secs(3),
    );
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
                .is_none_or(|v| n["value"].as_str().unwrap_or("").to_lowercase() == *v);
        here || deep
            && n["children"]
                .as_array()
                .is_some_and(|children| children.iter().any(|c| matches(c, p, true)))
    }
    let present = matches(&outline, p, p["scopeExact"] != true);
    let done = if p["gone"] == true {
        !present && complete
    } else {
        present
    };
    Ok(json!({"found":done,"complete":complete}))
}
