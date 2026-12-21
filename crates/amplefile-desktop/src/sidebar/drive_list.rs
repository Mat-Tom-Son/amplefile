//! Drive rows, their navigation menu and mount and eject controls.
use super::*;
use amplefile_desktop::ui::{NavRow, NavRowKind, tokens};

impl FileManager {
    pub(super) fn ordered_drive_ids(&self, cx: &App) -> Vec<String> {
        let mut rows = crate::drives::DriveInventory::rows(cx).to_vec();
        let order = cx
            .try_global::<layout::SidebarLayout>()
            .map(|layout| layout.0.drives_order.as_slice())
            .unwrap_or_default();
        if !order.is_empty() {
            let rank: HashMap<&str, usize> = order
                .iter()
                .enumerate()
                .map(|(index, id)| (id.as_str(), index))
                .collect();
            rows.sort_by_key(|drive| rank.get(drive.id.as_str()).copied().unwrap_or(usize::MAX));
        }
        rows.into_iter().map(|drive| drive.id).collect()
    }

    pub(super) fn sidebar_drives(
        &self,
        width: gpui::Pixels,
        folded: bool,
        dragging: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let ui = crate::appearance::ui();
        let mut drives = column()
            .w(width)
            .flex_shrink_0()
            .child(self.sidebar_section_header(
                ui,
                layout::SidebarSection::Drives,
                folded,
                None::<Div>,
                cx,
            ));
        if folded {
            return Description::new("sidebar-drives", Role::Group, "Drives").wrap(drives);
        }
        use crate::drives::DriveInventory;
        let ejecting = DriveInventory::ejecting(cx);
        let mut rows = DriveInventory::rows(cx).to_vec();
        let order = cx
            .try_global::<layout::SidebarLayout>()
            .map(|layout| layout.0.drives_order.as_slice())
            .unwrap_or_default();
        if !order.is_empty() {
            let rank: HashMap<&str, usize> = order
                .iter()
                .enumerate()
                .map(|(index, id)| (id.as_str(), index))
                .collect();
            rows.sort_by_key(|drive| rank.get(drive.id.as_str()).copied().unwrap_or(usize::MAX));
        }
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
            let desc = Description::new(key.clone(), Role::Button, name)
                .reveal_in(&self.sidebar.focus_scroll())
                .properties(|node| {
                    node.set_selected(active);
                    if let Some(space) = &capacity {
                        node.set_description(space.clone());
                    }
                });
            let tooltip_name = drive.name.clone();
            let drag_title = drive.name.clone();
            let drive_id = drive.id.clone();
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
                let eject = Description::new(id, Role::Button, format!("Eject {}", drive.name))
                    .reveal_in(&self.sidebar.focus_scroll());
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
            let row = column()
                .relative()
                .w_full()
                .min_w_0()
                .child(entry)
                .children(eject.map(|action| NavRow::action(action, tokens::SPACE_6)));
            drives = drives.child(self.sidebar_item_drop_zone(
                ui,
                layout::SidebarItemKey::Drive(drive_id),
                drag_title,
                dragging,
                row,
                cx,
            ));
        }
        Description::new("sidebar-drives", Role::Group, "Drives").wrap(drives)
    }
}
