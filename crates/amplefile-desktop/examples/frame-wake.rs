//! Run with a visible window in an interactive session. No file, provider,
//! synthetic input or periodic redraw should be needed to start these frames.
use gpui::{
    App, Application, AsyncApp, Bounds, Context, Render, Timer, Window, WindowBounds, WindowHandle,
    WindowOptions, div, prelude::*, px, rgb, size,
};
use std::{cell::Cell, io, rc::Rc, time::Duration};

struct Probe {
    draws: Rc<Cell<usize>>,
    remaining: usize,
}

impl Render for Probe {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.draws.set(self.draws.get() + 1);
        if self.remaining > 0 {
            self.remaining -= 1;
            window.request_animation_frame();
        }
        div()
            .size_full()
            .bg(rgb(if self.remaining.is_multiple_of(2) {
                0x3272be
            } else {
                0x3171bc
            }))
    }
}

async fn expect(label: &str, complete: impl Fn() -> bool) -> gpui::Result<()> {
    for _ in 0..100 {
        if complete() {
            println!("PASS {label}");
            return Ok(());
        }
        Timer::after(Duration::from_millis(20)).await;
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, label.to_owned()).into())
}

async fn exercise(
    handle: WindowHandle<Probe>,
    draws: Rc<Cell<usize>>,
    cx: &mut AsyncApp,
) -> gpui::Result<()> {
    // Let the one-second presentation period following input expire each time.
    let quiet = Duration::from_millis(1500);
    expect("initial draw", || draws.get() > 0).await?;
    Timer::after(quiet).await;
    let second = Rc::new(Cell::new(false));
    let done = second.clone();
    handle.update(cx, |_, window, _| {
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, _| done.set(true));
        });
    })?;
    expect("nested frame callbacks", || second.get()).await?;

    Timer::after(quiet).await;
    let before = draws.get();
    handle.update(cx, |_, window, _| window.refresh())?;
    expect("window refresh", || draws.get() > before).await?;

    Timer::after(quiet).await;
    let before = draws.get();
    handle.update(cx, |probe, _, cx| {
        probe.remaining = 8;
        cx.notify();
    })?;
    expect("view invalidation and animation", || {
        draws.get() >= before + 9
    })
    .await
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let draws = Rc::new(Cell::new(0));
        let bounds = Bounds::centered(None, size(px(300.), px(160.)), cx);
        let probe = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title("Frame Wake Probe");
                cx.new(|_| Probe {
                    draws: draws.clone(),
                    remaining: 0,
                })
            },
        );
        cx.activate(true);
        cx.spawn(async move |cx| {
            let result = match probe {
                Ok(handle) => exercise(handle, draws, cx).await,
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                eprintln!("Frame wake check failed: {error:#}");
                std::process::exit(1);
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
