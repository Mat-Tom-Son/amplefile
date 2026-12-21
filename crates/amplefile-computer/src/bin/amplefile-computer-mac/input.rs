//! Physical input is bound to one retained AX window. Never activate a
//! different window to recover from a lost focus or a rejected event.
use super::*;
use crate::gesture::{Gesture, Output};
use amplefile_computer::mac_keys::{self, NamedKey};
use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop};
use core_graphics::{
    event::{CGEvent, CGEventTapLocation, CGEventType as Kind, CGMouseButton as Button},
    event_source::{CGEventSource, CGEventSourceStateID as Source},
};
use std::thread;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn af_layout_key(scalar: u32, command: bool, code: *mut u16, shift: *mut bool) -> bool;
    fn IsSecureEventInputEnabled() -> u8;
    fn CGEventSourceCounterForEventType(source: Source, event: Kind) -> u32;
    fn CGEventSourceButtonState(source: Source, button: Button) -> bool;
}

pub(super) fn physical(action: &str) -> bool {
    matches!(
        action,
        "focus" | "click" | "scroll" | "drag" | "moveMouse" | "keypress" | "typeText"
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct InputStamp {
    keyboard: u64,
    pointer: u64,
}

fn count(kind: Kind) -> u64 {
    // SAFETY: Counters report activity only. They do not expose keys or event contents.
    unsafe { CGEventSourceCounterForEventType(Source::HIDSystemState, kind) as u64 }
}

fn keyboard_events() -> u64 {
    count(Kind::KeyDown) + count(Kind::FlagsChanged)
}

pub(super) fn input_stamp() -> InputStamp {
    let pointer = [
        Kind::MouseMoved,
        Kind::LeftMouseDragged,
        Kind::RightMouseDragged,
        Kind::OtherMouseDragged,
        Kind::LeftMouseDown,
        Kind::RightMouseDown,
        Kind::OtherMouseDown,
        Kind::ScrollWheel,
    ]
    .into_iter()
    .map(count)
    .sum();
    InputStamp {
        keyboard: keyboard_events(),
        pointer,
    }
}

extern "C" {
    fn af_pointer_begin(marker: i64) -> *mut std::ffi::c_void;
    fn af_pointer_next_tag(watch: *mut std::ffi::c_void) -> i64;
    fn af_pointer_clear(watch: *mut std::ffi::c_void, finish: bool) -> bool;
    fn af_pointer_end(watch: *mut std::ffi::c_void);
}

// Main-thread only. Outside a pointer gesture there is no listener, so even
// an intervening movement between two actions invalidates the observation.
struct PointerWatch {
    handle: std::ptr::NonNull<std::ffi::c_void>,
}

impl PointerWatch {
    fn begin() -> io::Result<Self> {
        let marker = Uuid::new_v4().as_u128() as i64;
        // SAFETY: The native watch owns its callback context until Drop.
        let handle = std::ptr::NonNull::new(unsafe { af_pointer_begin(marker) })
            .ok_or_else(|| unavailable("Cannot monitor pointer takeover. Check Accessibility."))?;
        Ok(Self { handle })
    }
    fn next_tag(&self) -> i64 {
        // SAFETY: Only this main-thread owner posts events through the watch.
        unsafe { af_pointer_next_tag(self.handle.as_ptr()) }
    }
    fn clear(&self, finish: bool) -> bool {
        // SAFETY: Called on the creating thread with a live, uniquely owned watch.
        unsafe { af_pointer_clear(self.handle.as_ptr(), finish) }
    }
}

impl Drop for PointerWatch {
    fn drop(&mut self) {
        // SAFETY: This removes the source and releases the context exactly once.
        unsafe { af_pointer_end(self.handle.as_ptr()) }
    }
}

fn interrupted() -> io::Error {
    unavailable("Input stopped because the person took over or the turn ended. Check the window before continuing.")
}

fn front(root: &Root) -> bool {
    attr(&root.app, "AXFrontmost")
        .and_then(|v| v.downcast_into::<CFBoolean>())
        .is_some_and(bool::from)
        && attr(&root.app, "AXFocusedWindow").as_ref() == Some(&root.window)
}

fn belongs_to_window(focused: &CFType, root: &Root) -> bool {
    let window = &root.window;
    // AXWindow on a sheet's controls can point to the covered host.
    // A sheet needs the actual parent path, not just that window hint.
    let mut element = focused.clone();
    for _ in 0..=24 {
        if &element == window {
            return true;
        }
        if root.parents.is_empty() {
            if let Some(owner) = attr(&element, "AXWindow") {
                return &owner == window;
            }
        } else if !owned_by(&element, root.pid)
            || matches!(
                text(&element, "AXRole", 96).as_str(),
                "AXWindow" | "AXSheet"
            )
        {
            return false;
        }
        let Some(parent) = attr(&element, "AXParent") else {
            return false;
        };
        element = parent;
    }
    false
}

struct Window<'a> {
    look: &'a Look,
    active: &'a dyn Fn() -> bool,
    pointer: Option<&'a PointerWatch>,
    focus: Option<CFType>,
    target: Option<&'a str>,
}

impl Window<'_> {
    fn authorized(&self) -> io::Result<()> {
        let clear = match self.pointer {
            Some(watch) => self.look.input.keyboard == keyboard_events() && watch.clear(false),
            None => self.look.input == input_stamp(),
        };
        if !(self.active)() || !clear {
            return Err(interrupted());
        }
        Ok(())
    }
    fn raise(&self) -> io::Result<()> {
        self.authorized()?;
        let r = &self.look.root;
        if front(r) {
            return Ok(());
        }
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(r.pid)
            .ok_or_else(|| unavailable("The application exited."))?;
        let set = |target: &CFType, property: &str, value: CFBoolean| -> io::Result<()> {
            self.authorized()?;
            // SAFETY: Each boolean and its AX target are retained for this synchronous call.
            unsafe {
                AXUIElementSetAttributeValue(
                    target.as_CFTypeRef(),
                    key(property).as_concrete_TypeRef(),
                    value.as_CFTypeRef(),
                );
            }
            Ok(())
        };
        if minimized(&r.window) {
            set(&r.window, "AXMinimized", CFBoolean::false_value())?;
        }
        self.authorized()?;
        // SAFETY: Only the retained AX window is raised, never a title match.
        unsafe {
            AXUIElementPerformAction(
                r.window.as_CFTypeRef(),
                key("AXRaise").as_concrete_TypeRef(),
            );
        }
        set(&r.window, "AXMain", CFBoolean::true_value())?;
        set(&r.app, "AXFrontmost", CFBoolean::true_value())?;
        if !front(r) {
            self.authorized()?;
            app.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
        }
        let end = Instant::now() + Duration::from_millis(1400);
        while Instant::now() < end {
            self.authorized()?;
            if front(r) {
                return Ok(());
            }
            // SAFETY: System-owned constant used for the duration of a run-loop iteration.
            CFRunLoop::run_in_mode(
                unsafe { kCFRunLoopDefaultMode },
                Duration::from_millis(15),
                false,
            );
            thread::sleep(Duration::from_millis(10));
        }
        Err(unavailable(
            "The selected window did not become active. Check for a dialog, then observe again.",
        ))
    }
    fn keyboard(&mut self) -> io::Result<()> {
        // SAFETY: Query only. Do not issue keyboard events during secure input.
        if unsafe { IsSecureEventInputEnabled() } != 0 {
            return Err(unavailable("macOS Secure Input is active."));
        }
        let focused = attr(&self.look.root.app, "AXFocusedUIElement").ok_or_else(|| {
            unavailable("Could not confirm keyboard focus. Click an editable control first.")
        })?;
        if !belongs_to_window(&focused, &self.look.root) {
            return Err(unavailable(
                "The keyboard focus is outside the observed window.",
            ));
        }
        if secure(&focused) {
            return Err(unavailable(
                "Protected controls cannot receive keyboard input.",
            ));
        }
        if let Some(id) = self.target {
            if check_node(self.look, id)?.object != focused {
                return Err(unavailable(
                    "The requested control does not have keyboard focus.",
                ));
            }
        }
        let root = &self.look.root;
        if root.panel.is_some() {
            // Session routing follows foreground focus. Pin the complete
            // sheet stack and verify the active app again just before posting.
            check_root(root)?;
            if !owned_by(&focused, root.pid)
                || !front(root)
                || NSWorkspace::sharedWorkspace()
                    .frontmostApplication()
                    .is_none_or(|app| app.processIdentifier() != root.pid)
            {
                return Err(unavailable("The file panel lost focus. Observe it again."));
            }
        }
        if self.focus.get_or_insert_with(|| focused.clone()) != &focused
            || attr(&self.look.root.app, "AXFocusedUIElement").as_ref() != Some(&focused)
        {
            return Err(unavailable("Keyboard focus changed during input."));
        }
        Ok(())
    }
}

impl Output for Window<'_> {
    fn check(&mut self, at: Option<CGPoint>) -> io::Result<()> {
        self.authorized()?;
        let root = &self.look.root;
        if !front(root) {
            return Err(unavailable(
                "The observed window is not in front. Use focus, then observe it again.",
            ));
        }
        if let Some(p) = at {
            let f = self
                .look
                .frame
                .ok_or_else(|| unavailable("Observe the window in visual mode first."))?;
            if !f.hit(p) {
                return Err(unavailable(
                    "The observed point is covered or its window moved. Observe again.",
                ));
            }
        } else {
            self.keyboard()?;
        }
        self.authorized()
    }
    fn post(&mut self, event: &CGEvent, keyboard: bool) {
        if keyboard {
            if self.look.root.panel.is_some() {
                // AppKit routes file panels through its remote view service.
                // A PID post reaches only the host. The session tap performs
                // that routing without incrementing physical HID counters.
                event.post(CGEventTapLocation::Session);
            } else {
                event.post_to_pid(self.look.root.pid);
            }
        } else if let Some(watch) = self.pointer {
            event.set_integer_value_field(
                core_graphics::event::EventField::EVENT_SOURCE_USER_DATA,
                watch.next_tag(),
            );
            event.post(CGEventTapLocation::HID);
        }
    }
}

fn position(frame: Frame, look: &Look, target: &Value) -> io::Result<CGPoint> {
    let point = frame.point(target)?;
    if let Some(id) = target["ref"].as_str() {
        let node = check_node(look, id)?;
        let rect = window_bounds(&node.object)
            .and_then(|r| frame.pixel_bounds(&r))
            .ok_or_else(|| unavailable("The control is no longer visible."))?;
        for (axis, span) in [("x", "w"), ("y", "h")] {
            let center = rect[axis].as_f64().unwrap_or_default()
                + rect[span].as_f64().unwrap_or_default() / 2.;
            if (center - target[axis].as_f64().unwrap_or_default()).abs() > 1. {
                return Err(unavailable("The control moved. Observe it again."));
            }
        }
    }
    Ok(point)
}

pub(super) fn run(look: &mut Look, p: &Value, active: &dyn Fn() -> bool) -> io::Result<Value> {
    let params = &p["params"];
    let action = p["action"].as_str().unwrap_or("");
    let pointer = match action {
        "focus" | "keypress" | "typeText" => None,
        _ => Some(PointerWatch::begin()?),
    };
    // Install the monitor before comparing the observation so there is no gap.
    if input_stamp() != look.input {
        return Err(interrupted());
    }
    let window = Window {
        look,
        active,
        pointer: pointer.as_ref(),
        focus: None,
        target: p["target"]["ref"].as_str(),
    };
    window.authorized()?;
    if action == "focus" {
        window.raise()?;
        return Ok(json!({"outcome":"worked","performed":{"delivery":"ax","mechanism":"focus"}}));
    }
    let mut gesture = Gesture::new(window)?;
    let dispatch = (|| -> io::Result<()> {
        match action {
            "typeText" => gesture.text(
                params["text"]
                    .as_str()
                    .ok_or_else(|| unavailable("Missing text."))?,
            ),
            "keypress" => {
                let (mut modifiers, key) = mac_keys::chord(&params["keys"])?;
                let code = match key {
                    NamedKey::Code(code) => code,
                    NamedKey::Character(c) => {
                        let mut code = 0;
                        let mut shift = false;
                        // SAFETY: Main-thread layout query writes to the two provided stack slots.
                        if !unsafe {
                            af_layout_key(
                                c as u32,
                                modifiers
                                    .iter()
                                    .any(|(k, _)| *k == core_graphics::event::KeyCode::COMMAND),
                                &mut code,
                                &mut shift,
                            )
                        } {
                            return Err(unavailable("This character has no key on the active layout. Use typeText for literal text."));
                        }
                        let modifier = mac_keys::modifier("shift").unwrap();
                        if shift && !modifiers.contains(&modifier) {
                            modifiers.push(modifier);
                        }
                        code
                    }
                };
                gesture.chord(&modifiers, code)
            }
            _ => {
                let frame = look
                    .frame
                    .ok_or_else(|| unavailable("Use visual mode to obtain image coordinates."))?;
                frame.verify(&look.root.bounds()?)?;
                if [Button::Left, Button::Right, Button::Center]
                    .into_iter()
                    // SAFETY: These Quartz enums name valid buttons and a live input source.
                    .any(|b| unsafe { CGEventSourceButtonState(Source::HIDSystemState, b) })
                {
                    return Err(unavailable(
                        "A mouse button is held. Wait for the person to finish.",
                    ));
                }
                let button = match params["button"].as_str() {
                    Some("right") => Button::Right,
                    Some("middle") => Button::Center,
                    _ => Button::Left,
                };
                let flags = mac_keys::pointer_flags(&params["modifiers"])?;
                let duration = params["durationMs"].as_u64();
                let point = position(frame, look, &p["target"])?;
                match action {
                    "click" => gesture.click(
                        point,
                        button,
                        flags,
                        params["clickCount"].as_i64().unwrap_or(1),
                    ),
                    "scroll" => gesture.scroll(
                        point,
                        flags,
                        params["scrollX"].as_f64().unwrap_or_default() as i32,
                        params["scrollY"].as_f64().unwrap_or_default() as i32,
                    ),
                    "moveMouse" => {
                        let start = CGEventSource::new(Source::CombinedSessionState)
                            .and_then(CGEvent::new)
                            .ok()
                            .map(|event| event.location())
                            .filter(|&p| frame.hit(p))
                            .unwrap_or(point);
                        gesture.travel(&[start, point], None, flags, duration.unwrap_or(120))
                    }
                    "drag" => {
                        let path = params["path"]
                            .as_array()
                            .ok_or_else(|| unavailable("Missing drag path."))?
                            .iter()
                            .map(|v| frame.point(v))
                            .collect::<io::Result<Vec<_>>>()?;
                        if path.len() < 2 || path.iter().any(|&p| !frame.hit(p)) {
                            return Err(unavailable(
                                "All drag points must belong to the visible window.",
                            ));
                        }
                        gesture.travel(&path, Some(button), flags, duration.unwrap_or(420))
                    }
                    _ => Err(unavailable("Unknown pointer action.")),
                }
            }
        }
    })();
    if let Err(e) = dispatch {
        if gesture.sent() {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                format!("Some input was delivered. {e}"),
            ));
        }
        return Err(e);
    }
    drop(gesture);
    if let Some(watch) = pointer {
        // The last post must reach the session before its HID count becomes
        // the baseline. Drain once more after sampling so an intervening
        // human move cannot silently become part of the next action.
        let delivered = watch.clear(true);
        let next = input_stamp();
        if !delivered || !watch.clear(false) || !active() || next.keyboard != look.input.keyboard {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "Pointer input may have been delivered before interruption. Observe again.",
            ));
        }
        look.input = next;
    }
    Ok(json!({"outcome":"unknown","performed":{"delivery":"foreground","mechanism":action}}))
}
