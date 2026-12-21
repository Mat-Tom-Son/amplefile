//! Exercise the Mac text-input client with an isolated field. No system
//! input source, clipboard, network service, or user document is touched.
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The AppKit composition check runs on macOS.");
}

#[cfg(target_os = "macos")]
fn main() {
    use gpui::{
        App, Application, Bounds, Context, Entity, Render, Timer, Window, WindowBounds,
        WindowOptions, div, prelude::*, px, size,
    };
    use gpui_component::{
        Root,
        input::{Input, InputEvent, InputState},
    };
    use objc2::{MainThreadMarker, msg_send, sel};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSNotFound, NSObjectProtocol, NSRange, NSString};
    use std::{cell::Cell, rc::Rc, time::Duration};

    struct TestField(Entity<InputState>);
    impl Render for TestField {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().p_4().child(Input::new(&self.0))
        }
    }

    Application::new()
        .with_assets(gpui_component_assets::Assets)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            let bounds = Bounds::centered(None, size(px(390.), px(90.)), cx);
            let changes = Rc::new(Cell::new(0));
            let mut state = None;
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("Text Composition Check");
                    let input = cx.new(|cx| InputState::new(window, cx).default_value("a🗺hi!"));
                    let observed = changes.clone();
                    cx.subscribe(&input, move |_, event, _| {
                        if matches!(event, InputEvent::Change) {
                            observed.set(observed.get() + 1);
                        }
                    })
                    .detach();
                    state = Some(input.clone());
                    let view = cx.new(|_| TestField(input.clone()));
                    let root = cx.new(|cx| Root::new(view, window, cx));
                    input.update(cx, |field, cx| field.focus(window, cx));
                    root
                },
            )
            .expect("test window");
            cx.activate(true);
            let field = state.unwrap();
            cx.spawn(async move |cx| {
                check(cx, field, changes).await;
                cx.update(|cx| cx.quit()).unwrap();
            })
            .detach();
        });

    async fn check(cx: &mut gpui::AsyncApp, field: Entity<InputState>, changes: Rc<Cell<usize>>) {
        let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        let start = std::time::Instant::now();
        let view = loop {
            Timer::after(Duration::from_millis(25)).await;
            if let Some(view) = app.keyWindow().and_then(|win| win.firstResponder())
                && view.respondsToSelector(sel!(selectedRange))
            {
                // SAFETY: Ask only our first responder for its selected range.
                // NSNotFound means GPUI has not yet painted the input handler.
                let selected: NSRange = unsafe { msg_send![&*view, selectedRange] };
                if selected.location != NSNotFound as usize {
                    break view;
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "text field never focused"
            );
        };
        assert!(view.respondsToSelector(sel!(setMarkedText:selectedRange:replacementRange:)));
        let inspect = || {
            cx.update(|cx| {
                let input = field.read(cx);
                (
                    input.value().to_string(),
                    input.selection_offsets(),
                    input.cursor(),
                )
            })
            .unwrap()
        };
        let select = |a, b| {
            cx.update(|cx| field.update(cx, |f, cx| f.set_selection_offsets(a, b, cx)))
                .unwrap()
        };
        let at = NSRange::new;
        let current = at(NSNotFound as usize, 0);
        // SAFETY: This is the sole test window's GPUI NSTextInputClient
        // on the main thread. All strings and ranges are owned here.
        let mark = |s: &str, range: NSRange| unsafe {
            let _: () = msg_send![&*view, setMarkedText: &*NSString::from_str(s), selectedRange:range, replacementRange:current];
        };
        // SAFETY: The retained main-thread client receives a live NSString
        // and the NSRange sentinel for replacement of the current selection.
        let commit = |s: &str| unsafe {
            let _: () =
                msg_send![&*view, insertText: &*NSString::from_str(s), replacementRange:current];
        };
        // SAFETY: unmarkText is the client's no-argument, void selector.
        // The client is retained for this entire main-thread interaction.
        let unmark = || unsafe {
            let _: () = msg_send![&*view, unmarkText];
        };
        // SAFETY: Both NSTextInputClient queries return NSRange by value
        // on this retained main-thread view.
        let ranges = || unsafe {
            let whole: NSRange = msg_send![&*view, markedRange];
            let sub: NSRange = msg_send![&*view, selectedRange];
            (whole, sub)
        };
        // Reverse-select "hi" after a supplementary scalar. Change the
        // marked text twice. The selection is relative to the new string.
        assert!(select(7, 5));
        let initial = changes.get();
        mark("かな", at(0, 2));
        assert_eq!(ranges(), (at(3, 2), at(3, 2)));
        mark("🦊e\u{301}", at(3, 0));
        assert_eq!(ranges(), (at(3, 4), at(6, 0)));
        assert_eq!(inspect(), ("a🗺🦊e\u{301}!".into(), (10, 10), 10));
        assert!(!select(0, 0));
        Timer::after(Duration::from_millis(130)).await;
        assert_eq!(changes.get(), initial);
        unmark();
        assert_eq!(inspect(), ("a🗺🦊e\u{301}!".into(), (12, 12), 12));
        assert_eq!(ranges(), (current, at(7, 0)));
        assert_eq!(changes.get(), initial + 1);
        assert!(!select(10, 10));
        println!("PASS replacement, relative UTF-16, unmark, selection, single change");

        assert!(select(5, 12));
        mark("とうきょう", at(0, 3));
        commit("東京");
        unmark();
        assert_eq!(inspect(), ("a🗺東京!".into(), (11, 11), 11));
        assert_eq!(changes.get(), initial + 2);
        println!("PASS commit followed by unmark");

        mark("test", at(4, 0));
        mark("", at(0, 0));
        assert_eq!(inspect(), ("a🗺東京!".into(), (11, 11), 11));
        assert_eq!(ranges(), (current, at(5, 0)));
        assert_eq!(changes.get(), initial + 3);
        println!("PASS cancelling marked text");

        assert!(select(0, 12));
        commit("👩🚀!");
        assert!(select(4, 4));
        commit("\u{200d}");
        assert_eq!(inspect(), ("👩‍🚀!".into(), (11, 11), 11));
        assert_eq!(ranges(), (current, at(5, 0)));
        assert!(!select(7, 7));
        println!("PASS caret follows joined emoji");
        // Explicit ranges are absolute UTF-16 offsets, even when the
        // caret is elsewhere. Only replace the exclamation point.
        assert!(select(0, 0));
        let before = changes.get();
        // SAFETY: Same text client as above. The range is in bounds.
        unsafe {
            let _: () = msg_send![&*view,
                setMarkedText: &*NSString::from_str("は"),
                selectedRange: at(1,0),
                replacementRange: at(5,1)
            ];
        }
        assert_eq!(ranges(), (at(5, 1), at(6, 0)));
        commit("葉");
        assert_eq!(inspect(), ("👩‍🚀葉".into(), (14, 14), 14));
        assert_eq!(changes.get(), before + 1);
        println!("PASS explicit replacement in UTF-16");
    }
}
