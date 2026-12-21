//! Keep the Mac menu bar installed. Its commands keep their original GPUI
//! action tags even as the front window and Connected Folder names change.
use super::*;
use crate::recent_folders::{self, LIMIT, Snapshot};
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::ProtocolObject,
};
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuDelegate, NSMenuItem,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString, ns_string};
use std::cell::RefCell;

#[derive(Clone, PartialEq, Eq, Action)]
#[action(namespace = mac_menu, no_json)]
struct OpenRecent {
    index: usize,
}
actions!(mac_menu, [ClearRecent, NoRecent]);

pub(super) fn open_recent() -> Item {
    let mut items: Vec<_> = (0..LIMIT)
        .map(|index| Item::action("", OpenRecent { index }))
        .collect();
    items.extend([
        Item::action("No Recent Folders", NoRecent),
        Item::separator(),
        Item::action("Clear Menu", ClearRecent),
    ]);
    Item::submenu(Menu {
        name: "Open Recent".into(),
        items,
    })
}

struct RecentState {
    snapshot: Snapshot,
    folders: RefCell<Vec<ConnectedFolder>>,
    shown: RefCell<Vec<String>>,
}

impl RecentState {
    fn update(&self, menu: &NSMenu) {
        let entries = self.snapshot.entries(&self.folders.borrow());
        for index in 0..LIMIT {
            if let Some(item) = menu.itemAtIndex(index as isize) {
                if let Some((name, _)) = entries.get(index) {
                    item.setTitle(&NSString::from_str(name));
                    item.setHidden(false);
                } else {
                    item.setHidden(true);
                    item.setTitle(ns_string!(""));
                }
            }
        }
        if let Some(empty) = menu.itemAtIndex(LIMIT as isize) {
            empty.setHidden(!entries.is_empty());
        }
        // Hide the divider and Clear Menu when there is nothing to clear.
        for index in LIMIT + 1..LIMIT + 3 {
            if let Some(item) = menu.itemAtIndex(index as isize) {
                item.setHidden(entries.is_empty());
            }
        }
        // Resolve the exact identity displayed, even if another window
        // records a visit before the menu action is dispatched.
        *self.shown.borrow_mut() = entries.into_iter().map(|(_, id)| id).collect();
    }
}

define_class!(
    // SAFETY: NSObject has no subclass requirements. AppKit owns all callbacks
    // on the main thread and this class does not override destruction.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = RecentState]
    struct AmpleFileRecentMenu;

    // SAFETY: NSObject supplies the protocol's required methods.
    unsafe impl NSObjectProtocol for AmpleFileRecentMenu {}

    // SAFETY: The delegate implements the AppKit menuNeedsUpdate: signature.
    unsafe impl NSMenuDelegate for AmpleFileRecentMenu {
        #[unsafe(method(menuNeedsUpdate:))]
        fn update(&self, menu: &NSMenu) {
            self.ivars().update(menu);
        }
    }
);

struct MenuBar {
    recent: Retained<AmpleFileRecentMenu>,
    hidden: Retained<NSMenuItem>,
    tabs: Retained<NSMenuItem>,
}
impl gpui::Global for MenuBar {}

fn find(main: MainThreadMarker, cx: &App) -> Option<MenuBar> {
    let bar = NSApplication::sharedApplication(main).mainMenu()?;
    let file = bar.itemWithTitle(ns_string!("File"))?.submenu()?;
    let menu = file.itemWithTitle(ns_string!("Open Recent"))?.submenu()?;
    let view = bar.itemWithTitle(ns_string!("View"))?.submenu()?;
    let hidden = view.itemWithTitle(ns_string!("Show Hidden Files"))?;
    let tabs = view.itemWithTitle(ns_string!("Show Tab Bar"))?;
    let delegate = AmpleFileRecentMenu::alloc(main).set_ivars(RecentState {
        snapshot: recent_folders::snapshot(cx),
        folders: RefCell::default(),
        shown: RefCell::default(),
    });
    // SAFETY: The delegate is allocated above, with initialized Rust fields.
    let recent: Retained<AmpleFileRecentMenu> = unsafe { msg_send![super(delegate), init] };
    menu.setDelegate(Some(ProtocolObject::from_ref(&*recent)));
    recent.ivars().update(&menu);
    Some(MenuBar {
        recent,
        hidden,
        tabs,
    })
}

pub(super) fn install(cx: &mut App) {
    if let Some(menu) = MainThreadMarker::new().and_then(|main| find(main, cx)) {
        cx.set_global(menu);
    }
}

pub(crate) fn registry_changed(folders: &[ConnectedFolder], cx: &App) {
    if let Some(menu) = cx.try_global::<MenuBar>() {
        *menu.recent.ivars().folders.borrow_mut() = folders.to_vec();
    }
}

pub(crate) fn view_checks(hidden: bool, tabs: bool, cx: &App) {
    let Some(menu) = cx.try_global::<MenuBar>() else {
        return;
    };
    for (item, enabled) in [(&menu.hidden, hidden), (&menu.tabs, tabs)] {
        let state = if enabled {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        };
        if item.state() != state {
            item.setState(state);
        }
    }
}

pub(super) fn actions(body: Div, cx: &mut Context<tabs::FileTabs>) -> Div {
    body.on_action(cx.listener(|tabs, action: &OpenRecent, w, cx| {
        let Some(menu) = cx.try_global::<MenuBar>() else {
            return;
        };
        let id = menu
            .recent
            .ivars()
            .shown
            .borrow()
            .get(action.index)
            .cloned();
        if let Some(id) = id
            && let Some(view) = tabs.front_view()
        {
            view.update(cx, |view, cx| {
                if let Some(folder) = view.sidebar.folders.iter().find(|f| f.id == id) {
                    view.go(folder.root.clone(), w, cx);
                }
            });
        }
    }))
    .on_action(cx.listener(|tabs, _: &ClearRecent, _, cx| {
        if let Some(view) = tabs.front_view() {
            recent_folders::clear(view.downgrade(), cx);
        }
    }))
}
