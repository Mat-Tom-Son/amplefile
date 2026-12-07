//! The OS panel opens the same machine-local Agent as the File menu.
use super::*;

use gpui::Global;
enum Command {
    Agent(Option<(i32, i32)>),
    Window,
    Quit,
}
#[cfg(target_os = "macos")]
struct StatusItem {
    _handle: tray_icon::TrayIcon,
}
impl Global for StatusItem {}
pub fn active(cx: &App) -> bool {
    cx.try_global::<StatusItem>().is_some()
}
pub fn start(state: PathBuf, cx: &mut App) {
    let (tx, rx) = async_channel::unbounded();
    #[cfg(target_os = "macos")]
    {
        use tray_icon::{
            MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
            menu::{Menu, MenuEvent, MenuItem},
        };
        let menu = Menu::new();
        let agent = MenuItem::new("AmpleFile Agent", true, None);
        let window = MenuItem::new("New Window", true, None);
        let quit = MenuItem::new("Quit AmpleFile", true, None);
        if menu.append_items(&[&agent, &window, &quit]).is_err() {
            return;
        }
        let item = TrayIconBuilder::new()
            .with_id("amplefile-agent")
            .with_title("AmpleFile")
            .with_tooltip("AmpleFile Agent")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build();
        let Ok(handle) = item else { return };
        let click = tx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                let _ = click.try_send(Command::Agent(Some((
                    rect.position.x as i32,
                    (rect.position.y + rect.size.height as f64) as i32,
                ))));
            }
        }));
        let ids = (agent.id().clone(), window.id().clone(), quit.id().clone());
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == ids.0 {
                let _ = tx.try_send(Command::Agent(None));
            } else if event.id == ids.1 {
                let _ = tx.try_send(Command::Window);
            } else if event.id == ids.2 {
                let _ = tx.try_send(Command::Quit);
            }
        }));
        cx.set_global(StatusItem { _handle: handle });
    }
    cx.spawn(async move |cx| {
        while let Ok(command) = rx.recv().await {
            if cx
                .update(|cx| match command {
                    Command::Agent(anchor) => agent::open_at(state.clone(), anchor, cx),
                    Command::Window => cx.dispatch_action(&NewWindow),
                    Command::Quit => cx.dispatch_action(&Quit),
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach()
}
