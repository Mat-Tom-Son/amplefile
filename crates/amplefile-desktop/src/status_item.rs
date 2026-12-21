//! The OS panel opens the same machine-local Agent as the View menu.
use super::*;

use gpui::Global;
enum Command {
    Agent,
    Window,
    Updates,
    Quit,
}
#[cfg(target_os = "macos")]
struct StatusItem {
    handle: tray_icon::TrayIcon,
}
impl Global for StatusItem {}
pub fn active(cx: &App) -> bool {
    cx.try_global::<StatusItem>().is_some()
}
/// AppKit and GPUI use points relative to each screen. The tray event's
/// rectangle is in physical pixels, and can come from a different display.
pub(crate) struct Anchor {
    pub display: gpui::DisplayId,
    pub point: gpui::Point<gpui::Pixels>,
}

pub(crate) fn anchor(cx: &App) -> Option<Anchor> {
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSNumber, ns_string};
    let status = cx.try_global::<StatusItem>()?.handle.ns_status_item()?;
    let window = status.button(MainThreadMarker::new()?)?.window()?;
    if !window.isVisible() {
        return None;
    }
    let screen = window.screen()?;
    let id = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?
        .downcast::<NSNumber>()
        .ok()?
        .unsignedIntValue();
    let display = cx
        .displays()
        .into_iter()
        .map(|d| d.id())
        .find(|d| u32::from(*d) == id)?;
    let area = screen.frame();
    let item = window.frame();
    let point = menu_anchor(
        (area.origin.x, area.origin.y + area.size.height),
        (item.origin.x, item.origin.y, item.size.width),
    );
    Some(Anchor { display, point })
}

fn menu_anchor(screen_top_left: (f64, f64), item: (f64, f64, f64)) -> gpui::Point<gpui::Pixels> {
    let (x, bottom, width) = item;
    gpui::point(
        gpui::Pixels::from((x + width / 2. - screen_top_left.0) as f32),
        gpui::Pixels::from((screen_top_left.1 - bottom) as f32),
    )
}

fn menu_icon() -> Option<tray_icon::Icon> {
    let pixels = image::load_from_memory(include_bytes!(
        "../../../desktop/assets/iconTemplate@2x.png"
    ))
    .ok()?
    .into_rgba8();
    let (width, height) = pixels.dimensions();
    tray_icon::Icon::from_rgba_with_scale(pixels.into_raw(), width, height, 2.).ok()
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
        let updates = MenuItem::new("Check for Updates…", true, None);
        if menu.append_items(&[&agent, &window]).is_err()
            || (amplefile_platform::mac_update::enrolled() && menu.append(&updates).is_err())
            || menu.append(&quit).is_err()
        {
            return;
        }
        let item = TrayIconBuilder::new().with_id("amplefile-agent");
        let item = match menu_icon() {
            Some(icon) => item.with_icon_templated(icon),
            None => item.with_title("AmpleFile"),
        }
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
                ..
            } = event
            {
                let _ = click.try_send(Command::Agent);
            }
        }));
        let ids = (
            agent.id().clone(),
            window.id().clone(),
            quit.id().clone(),
            updates.id().clone(),
        );
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            if event.id == ids.0 {
                let _ = tx.try_send(Command::Agent);
            } else if event.id == ids.1 {
                let _ = tx.try_send(Command::Window);
            } else if event.id == ids.2 {
                let _ = tx.try_send(Command::Quit);
            } else if event.id == ids.3 {
                let _ = tx.try_send(Command::Updates);
            }
        })));
        cx.set_global(StatusItem { handle });
    }
    cx.spawn(async move |cx| {
        while let Ok(command) = rx.recv().await {
            if cx
                .update(|cx| match command {
                    Command::Agent => agent::toggle(state.clone(), None, cx),
                    Command::Window => {
                        cx.activate(true);
                        cx.dispatch_action(&NewWindow);
                    }
                    Command::Quit => cx.dispatch_action(&Quit),
                    Command::Updates => mac_updates::Updates::check_and_show(&state, cx),
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_bar_anchor_is_the_local_midpoint_on_either_screen() {
        let expected = gpui::point(gpui::Pixels::from(878.), gpui::Pixels::from(33.));
        assert_eq!(menu_anchor((0., 982.), (860., 949., 36.)), expected);
        assert_eq!(menu_anchor((-1920., 1200.), (-1060., 1167., 36.)), expected);
        assert!(menu_icon().is_some());
    }
}
