//! Drive rows, their navigation menu and mount and eject controls.
use super::*;
use amplefile_desktop::ui::{NavRow, NavRowKind, SectionHeader, tokens};

impl FileManager {
    pub(super) fn sidebar_drives(
        &self,
        width: gpui::Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let ui = crate::appearance::ui();
        let mut drives = column()
            .w(width)
            .flex_shrink_0()
            .child(SectionHeader::render(ui, "Drives", None::<Div>));
        use crate::drives::DriveInventory;
        let ejecting = DriveInventory::ejecting(cx);
        let rows = DriveInventory::rows(cx);
        let current = (self.nav.special.is_none() && self.nav.folder.is_none())
            .then(|| {
                rows.iter()
                    .filter_map(|drive| drive.mount_point.as_ref().map(|path| (drive, path)))
                    .filter(|(_, path)| {
                        self.nav.path.starts_with(path)
                            && (path.as_path() != Path::new("/") || self.nav.path == **path)
                    })
                    .max_by_key(|(_, path)| path.components().count())
                    .map(|(drive, _)| drive.id.as_str())
            })
            .flatten();
        for drive in rows.iter().cloned() {
            let mounted = drive.mount_point.is_some();
            let pending = self.sidebar.pending_drives.contains(&drive.id);
            let active = current == Some(drive.id.as_str());
            let key = gpui::SharedString::from(format!("drive:{}", drive.id));
            let name = if !mounted && drive.mountable {
                format!("Mount {}", drive.name)
            } else {
                drive.name.clone()
            };
            let capacity = DriveInventory::space(&drive.id, cx).map(str::to_owned);
            let desc = Description::new(key.clone(), Role::Button, name).properties(|node| {
                node.set_selected(active);
                if let Some(space) = &capacity {
                    node.set_description(space.clone());
                }
            });
            let tooltip_name = drive.name.clone();
            let entry = NavRow::render(
                ui,
                key,
                NavRowKind::Place { depth: 0 },
                active,
                place_icon(if drive.ejectable {
                    "place-removable-drive"
                } else {
                    "place-drive"
                }),
                ui.ellipsis(drive.name.clone(), tokens::Text::Body),
            )
            .when(drive.ejectable && mounted, |row| {
                row.pr(tokens::NAV_EJECT_END)
            })
            .tooltip(move |_, cx| {
                let tooltip = capacity.as_ref().map_or_else(
                    || tooltip_name.clone(),
                    |space| format!("{tooltip_name}\n{space}"),
                );
                crate::controls::tooltip(tooltip, cx)
            });
            let eject = (drive.ejectable && mounted).then(|| {
                let id = gpui::SharedString::from(format!("drive-eject:{}", drive.id));
                let button = IconButton::new(ui, id.clone(), "Eject", "eject")
                    .size(IconButtonSize::Heading)
                    .disabled(pending || ejecting)
                    .build();
                let eject = Description::new(id, Role::Button, format!("Eject {}", drive.name));
                let target = drive.clone();
                if pending || ejecting {
                    eject
                        .properties(|node| node.set_disabled())
                        .wrap(button)
                        .into_any_element()
                } else {
                    eject
                        .press(
                            button,
                            cx.listener(move |this, _, w, cx| {
                                this.drive_action(target.clone(), true, w, cx)
                            }),
                        )
                        .inset_focus()
                        .into_any_element()
                }
            });
            let entry = if pending || (!mounted && !drive.mountable) {
                desc.properties(|node| node.set_disabled())
                    .wrap(entry)
                    .into_any_element()
            } else if let Some(path) = drive.mount_point.clone() {
                let view = cx.weak_entity();
                let target = path.clone();
                sidebar_navigation(
                    desc,
                    entry,
                    Location::Folder(path.clone()),
                    move |this, w, cx| this.go(path.clone(), w, cx),
                    cx,
                )
                .context_menu(
                    gpui::SharedString::from(format!("drive-menu:{}", drive.id)),
                    move |menu, _, _| crate::commands::folder_navigation_menu(menu, &view, &target),
                )
                .into_any_element()
            } else {
                desc.press(
                    entry,
                    cx.listener(move |this, _, w, cx| {
                        this.drive_action(drive.clone(), false, w, cx)
                    }),
                )
                .inset_focus()
                .into_any_element()
            };
            drives = drives.child(
                div()
                    .relative()
                    .w_full()
                    .child(entry)
                    .children(eject.map(|action| NavRow::action(action, tokens::SPACE_6))),
            );
        }
        Description::new("sidebar-drives", Role::Group, "Drives").wrap(drives)
    }
}
