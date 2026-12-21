//! Mac event sequences. A gesture owns any pressed keys and buttons until
//! their releases, including the cancellation and error paths.
use core_graphics::{
    event::{
        CGEvent, CGEventFlags as Flags, CGEventType as Kind, CGMouseButton as Button, EventField,
        ScrollEventUnit,
    },
    event_source::{CGEventSource, CGEventSourceStateID},
    geometry::CGPoint,
};
use foreign_types::ForeignType;
use std::{io, thread, time::Duration};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventGetTimestamp(event: core_graphics::sys::CGEventRef) -> u64;
    fn CGEventSetTimestamp(event: core_graphics::sys::CGEventRef, nanoseconds: u64);
    fn CGEventSetLocation(event: core_graphics::sys::CGEventRef, point: CGPoint);
}

pub trait Output {
    /// Called before each event which could cause an effect.
    fn check(&mut self, at: Option<CGPoint>) -> io::Result<()>;
    /// Releases must still be deliverable during cancellation.
    fn post(&mut self, event: &CGEvent, keyboard: bool);
    fn pause(&self, ms: u64) {
        thread::sleep(Duration::from_millis(ms));
    }
}

struct Release {
    event: CGEvent,
    keyboard: bool,
}
pub struct Gesture<S: Output> {
    source: CGEventSource,
    output: S,
    held: Vec<Release>,
    sent: bool,
}

impl<S: Output> Drop for Gesture<S> {
    fn drop(&mut self) {
        while !self.held.is_empty() {
            self.release();
        }
    }
}

fn allocation(_: ()) -> io::Error {
    io::Error::other("Could not create a Quartz event.")
}

fn mouse_types(button: Button) -> (Kind, Kind, Kind) {
    match button {
        Button::Left => (
            Kind::LeftMouseDown,
            Kind::LeftMouseDragged,
            Kind::LeftMouseUp,
        ),
        Button::Right => (
            Kind::RightMouseDown,
            Kind::RightMouseDragged,
            Kind::RightMouseUp,
        ),
        Button::Center => (
            Kind::OtherMouseDown,
            Kind::OtherMouseDragged,
            Kind::OtherMouseUp,
        ),
    }
}

impl<S: Output> Gesture<S> {
    pub fn new(output: S) -> io::Result<Self> {
        Ok(Self {
            source: CGEventSource::new(CGEventSourceStateID::Private).map_err(allocation)?,
            output,
            held: Vec::new(),
            sent: false,
        })
    }
    pub fn sent(&self) -> bool {
        self.sent
    }
    fn send(&mut self, event: &CGEvent, at: Option<CGPoint>) -> io::Result<()> {
        self.output.check(at)?;
        self.output.post(event, at.is_none());
        self.sent = true;
        Ok(())
    }
    fn release(&mut self) {
        if let Some(up) = self.held.pop() {
            // Allocate releases before pressing, but stamp them when sent.
            if let Ok(now) = CGEvent::new(self.source.clone()) {
                // SAFETY: Both events are retained here and timestamps use the Quartz time base.
                unsafe { CGEventSetTimestamp(up.event.as_ptr(), CGEventGetTimestamp(now.as_ptr())) }
            }
            self.output.post(&up.event, up.keyboard);
        }
    }
    fn key_down(
        &mut self,
        code: u16,
        before: Flags,
        after: Flags,
        literal: Option<&[u16]>,
    ) -> io::Result<()> {
        let down =
            CGEvent::new_keyboard_event(self.source.clone(), code, true).map_err(allocation)?;
        let up =
            CGEvent::new_keyboard_event(self.source.clone(), code, false).map_err(allocation)?;
        if before != after {
            down.set_type(Kind::FlagsChanged);
            up.set_type(Kind::FlagsChanged);
        }
        if let Some(units) = literal {
            down.set_string_from_utf16_unchecked(units);
            up.set_string_from_utf16_unchecked(units);
        }
        down.set_flags(after);
        up.set_flags(before);
        self.send(&down, None)?;
        self.held.push(Release {
            event: up,
            keyboard: true,
        });
        Ok(())
    }
    pub fn chord(&mut self, modifiers: &[(u16, Flags)], key: u16) -> io::Result<()> {
        let mut flags = Flags::empty();
        for &(code, flag) in modifiers {
            self.key_down(code, flags, flags | flag, None)?;
            flags |= flag;
        }
        self.key_down(key, flags, flags, None)?;
        self.output.pause(12);
        while !self.held.is_empty() {
            self.release();
        }
        Ok(())
    }
    pub fn text(&mut self, value: &str) -> io::Result<()> {
        // A single key event has a small Unicode payload. Never split a
        // surrogate pair or truncate a long sequence at a packet boundary.
        let mut chunk = Vec::with_capacity(20);
        let mut chars = value.chars().peekable();
        while let Some(c) = chars.next() {
            chunk.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            if chars
                .peek()
                .is_none_or(|next| chunk.len() + next.len_utf16() > 20)
            {
                self.key_down(0, Flags::empty(), Flags::empty(), Some(&chunk))?;
                self.release();
                self.output.pause(4);
                chunk.clear();
            }
        }
        Ok(())
    }

    fn mouse(
        &self,
        kind: Kind,
        button: Button,
        point: CGPoint,
        flags: Flags,
        count: i64,
    ) -> io::Result<CGEvent> {
        let e = CGEvent::new_mouse_event(self.source.clone(), kind, point, button)
            .map_err(allocation)?;
        e.set_flags(flags);
        e.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, count);
        Ok(e)
    }
    fn down(&mut self, point: CGPoint, button: Button, flags: Flags, count: i64) -> io::Result<()> {
        let (down, _, up) = mouse_types(button);
        let press = self.mouse(down, button, point, flags, count)?;
        let release = self.mouse(up, button, point, flags, count)?;
        self.send(&press, Some(point))?;
        self.held.push(Release {
            event: release,
            keyboard: false,
        });
        Ok(())
    }
    fn move_to(&mut self, p: CGPoint, flags: Flags, dragging: Option<Button>) -> io::Result<()> {
        let kind = dragging
            .map(|b| mouse_types(b).1)
            .unwrap_or(Kind::MouseMoved);
        let event = self.mouse(kind, dragging.unwrap_or(Button::Left), p, flags, 0)?;
        self.send(&event, Some(p))?;
        if let Some(release) = self.held.last_mut() {
            // SAFETY: The prepared release is retained exclusively by this gesture.
            unsafe { CGEventSetLocation(release.event.as_ptr(), p) };
        }
        Ok(())
    }
    pub fn click(
        &mut self,
        point: CGPoint,
        button: Button,
        flags: Flags,
        count: i64,
    ) -> io::Result<()> {
        self.move_to(point, flags, None)?;
        self.output.pause(24);
        for n in 1..=count {
            self.down(point, button, flags, n)?;
            self.output.pause(18);
            self.release();
            if n < count {
                self.output.pause(42);
            }
        }
        Ok(())
    }
    pub fn scroll(&mut self, point: CGPoint, flags: Flags, x: i32, y: i32) -> io::Result<()> {
        self.move_to(point, flags, None)?;
        self.output.pause(24);
        let e =
            CGEvent::new_scroll_event(self.source.clone(), ScrollEventUnit::PIXEL, 2, -y, -x, 0)
                .map_err(allocation)?;
        // SAFETY: The newly created scroll event is owned by this function.
        unsafe { CGEventSetLocation(e.as_ptr(), point) };
        e.set_flags(flags);
        self.send(&e, Some(point))
    }
    pub fn travel(
        &mut self,
        path: &[CGPoint],
        drag: Option<Button>,
        flags: Flags,
        duration: u64,
    ) -> io::Result<()> {
        let start = *path
            .first()
            .ok_or_else(|| io::Error::other("A path needs a starting point."))?;
        self.move_to(start, flags, None)?;
        if let Some(button) = drag {
            self.output.pause(22);
            self.down(start, button, flags, 1)?;
            self.output.pause(100);
        }
        let distance = |edge: &[CGPoint]| (edge[1].x - edge[0].x).hypot(edge[1].y - edge[0].y);
        let length = path.windows(2).map(distance).sum::<f64>();
        if length > 0. {
            for edge in path.windows(2) {
                let ms = duration as f64 * distance(edge) / length;
                let frames = (ms / 14.).ceil().max(1.) as u64;
                let mut previous = edge[0];
                for frame in 1..=frames {
                    let t = frame as f64 / frames as f64;
                    let eased = t * t * (3. - 2. * t);
                    let p = if frame == frames {
                        edge[1]
                    } else {
                        CGPoint::new(
                            edge[0].x + eased * (edge[1].x - edge[0].x),
                            edge[0].y + eased * (edge[1].y - edge[0].y),
                        )
                    };
                    self.output.pause((ms / frames as f64).round() as u64);
                    if (p.x, p.y) != (previous.x, previous.y) {
                        self.move_to(p, flags, drag)?;
                    }
                    previous = p;
                }
            }
        }
        if drag.is_some() {
            self.output.pause(32);
            self.release();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_graphics::event::KeyCode;
    use std::{cell::RefCell, rc::Rc};

    extern "C" {
        fn CGEventKeyboardGetUnicodeString(
            e: core_graphics::sys::CGEventRef,
            n: usize,
            len: *mut usize,
            buf: *mut u16,
        );
    }
    #[derive(Debug)]
    struct Observed {
        kind: u32,
        key: i64,
        flags: Flags,
        location: (f64, f64),
        clicks: i64,
        units: Vec<u16>,
    }
    struct Probe {
        records: Rc<RefCell<Vec<Observed>>>,
        cancel_at: usize,
    }
    impl Output for Probe {
        fn check(&mut self, _: Option<CGPoint>) -> io::Result<()> {
            if self.records.borrow().len() >= self.cancel_at {
                Err(io::Error::other("test takeover"))
            } else {
                Ok(())
            }
        }
        fn post(&mut self, event: &CGEvent, keyboard: bool) {
            let point = event.location();
            let mut units = [0; 32];
            let mut count = 0;
            if keyboard {
                // SAFETY: The retained event outlives the call and the buffer has 32 slots.
                unsafe {
                    CGEventKeyboardGetUnicodeString(
                        event.as_ptr(),
                        units.len(),
                        &mut count,
                        units.as_mut_ptr(),
                    )
                }
            }
            self.records.borrow_mut().push(Observed {
                kind: event.get_type() as u32,
                key: event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE),
                flags: event.get_flags(),
                location: (point.x, point.y),
                clicks: event.get_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE),
                units: units[..count].to_vec(),
            });
        }
        fn pause(&self, _: u64) {}
    }
    fn record(
        cancel_at: usize,
        task: impl FnOnce(&mut Gesture<Probe>) -> io::Result<()>,
    ) -> (io::Result<()>, Vec<Observed>) {
        let records = Rc::new(RefCell::new(vec![]));
        let mut g = Gesture::new(Probe {
            records: records.clone(),
            cancel_at,
        })
        .unwrap();
        let result = task(&mut g);
        drop(g);
        (result, Rc::try_unwrap(records).unwrap().into_inner())
    }
    #[test]
    fn interrupted_drags_always_release_at_the_last_delivered_point() {
        let points = [
            CGPoint::new(-230., 40.),
            CGPoint::new(-150., 110.),
            CGPoint::new(-70., 13.),
        ];
        let drag = |gesture: &mut Gesture<Probe>| {
            gesture.travel(&points, Some(Button::Left), Flags::empty(), 140)
        };
        let (done, all) = record(usize::MAX, drag);
        done.unwrap();
        assert_eq!(all.last().unwrap().location, (-70., 13.));
        assert!(all.iter().any(|p| p.location == (-150., 110.)));
        for idx in 0..all.len() - 1 {
            let (r, events) = record(idx, drag);
            assert!(r.is_err());
            let count = |k: Kind| events.iter().filter(|e| e.kind == k as u32).count();
            assert_eq!(count(Kind::LeftMouseDown), count(Kind::LeftMouseUp));
            if idx >= 2 {
                assert_eq!(events.last().unwrap().kind, Kind::LeftMouseUp as u32);
                assert_eq!(events.last().unwrap().location, events[idx - 1].location);
            }
        }
    }
    #[test]
    fn chord_releases_in_reverse_even_after_takeover() {
        let mods = [
            (KeyCode::COMMAND, Flags::CGEventFlagCommand),
            (KeyCode::SHIFT, Flags::CGEventFlagShift),
        ];
        for limit in 0..4 {
            let (result, events) = record(limit, |g| g.chord(&mods, KeyCode::TAB));
            assert_eq!(result.is_ok(), limit == 3);
            assert_eq!(events.len(), 2 * limit);
            assert!(events
                .iter()
                .map(|e| e.key)
                .eq(events.iter().rev().map(|e| e.key)));
            if let Some(end) = events.last() {
                assert!(end.flags.is_empty());
            }
        }
    }
    #[test]
    fn quartz_unicode_preserves_pairs_and_combining_text() {
        let text = format!(
            "{}🙂👩🏾‍💻 café e\u{301} 東京 {}",
            "a".repeat(19),
            "x".repeat(1200)
        );
        let (result, events) = record(usize::MAX, |g| g.text(&text));
        result.unwrap();
        let mut actual = String::new();
        let (pairs, trailing) = events.as_chunks::<2>();
        assert!(
            trailing.is_empty(),
            "every key down needs a matching key up"
        );
        for [down, up] in pairs {
            assert_eq!(down.kind, Kind::KeyDown as u32);
            assert_eq!(up.kind, Kind::KeyUp as u32);
            actual.push_str(&String::from_utf16(&down.units).unwrap());
        }
        assert_eq!(actual, text);
    }
    #[test]
    fn double_click_targets_right_button_and_wheel_is_positioned() {
        let point = CGPoint::new(180., 330.);
        let (result, events) = record(usize::MAX, |g| {
            g.click(point, Button::Right, Flags::CGEventFlagAlternate, 2)?;
            g.scroll(point, Flags::empty(), 3, 4)
        });
        result.unwrap();
        assert_eq!(events[1].kind, Kind::RightMouseDown as u32);
        assert_eq!(events[1].clicks, 1);
        assert_eq!(events[4].clicks, 2);
        assert_eq!(events[4].kind, Kind::RightMouseUp as u32);
        assert_eq!(events[6].location, (180., 330.));
        assert_eq!(events[6].kind, Kind::ScrollWheel as u32);
    }
}
