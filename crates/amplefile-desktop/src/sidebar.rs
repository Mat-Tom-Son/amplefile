//! The file window’s places, Drives, and Chats.
use super::*;
use crate::appearance::rgb;
use crate::controls::ControlFeedback;
use crate::views::{BLUE, MUTED, column, icon, row, selection_marker, styled_glyph, with_separator};
use gpui::{Div, FontWeight, div};
use gpui_component::{Placement, menu::ContextMenuExt, tooltip::Tooltip};

fn section(label: &'static str) -> Div {
    div()
        .mt(px(20.))
        .mb(px(5.))
        .mx(px(9.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(MUTED))
        .child(label)
}
impl FileManager {
    fn place(
        &self,
        id: usize,
        path: PathBuf,
        label: String,
        glyph_name: &'static str,
        connected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.special.is_none() && self.path == path;
        let target = path.clone();
        let drop_target = path.clone();
        let view = cx.weak_entity();
        let place = row()
            .id(("place", id))
            .relative()
            .h(px(29.))
            .w_full()
            .gap(px(9.))
            .px(px(12.))
            .rounded(px(6.))
            .filled_feedback(rgb(selection_marker(active)))
            .when(connected, |d| {
                d.child(styled_glyph(
                    true,
                    true,
                    self.folders
                        .iter()
                        .find(|f| f.root == target)
                        .and_then(|f| self.extras.styles.get(&f.id)),
                    18.,
                ))
            })
            .when(!connected, |d| d.child(icon(glyph_name, 17., BLUE)))
            .when(!connected && glyph_name == "documents", |d| {
                d.children(self.tour.mark(tour::Step::Make, cx))
            })
            .when(connected && active, |d| {
                d.children(self.tour.mark(tour::Step::Storage, cx))
            })
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |this, _, w, cx| this.go(path.clone(), w, cx)));
        let context = self
            .folders
            .iter()
            .find(|f| connected && f.root == target)
            .cloned();
        crate::transfers::destination(place, drop_target, cx).context_menu(move |menu, _, _| {
            crate::folder_actions::menu(
                crate::commands::place_menu(menu, view.clone(), target.clone(), true),
                view.clone(),
                context.clone(),
            )
        })
    }
    pub(super) fn sidebar(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let frame_time = self.extras.branches.motion.update(window);
        let mut body = column()
            .id("sidebar-places")
            .flex_1()
            .overflow_y_scroll()
            .px(px(10.))
            .pb(px(10.))
            .child(
                row()
                    .id("recent-place")
                    .mt(px(16.))
                    .h(px(29.))
                    .w_full()
                    .gap(px(9.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .filled_feedback(rgb(selection_marker(self.special == Some(SpecialPlace::Recents))))
                    .child(icon("history", 17., BLUE))
                    .child("Recents")
                    .on_click(cx.listener(|this, _, w, cx| this.go_recent(w, cx)))
                    .context_menu({
                        let view = cx.weak_entity();
                        move |menu, _, _| {
                            menu.item(
                                gpui_component::menu::PopupMenuItem::new("Open in New Tab")
                                    .on_click({
                                        let view = view.clone();
                                        move |_, _, cx| {
                                            let _ = view.update(cx, |_, cx| {
                                                cx.emit(crate::tabs::TabEvent::OpenSpecial(SpecialPlace::Recents))
                                            });
                                        }
                                    }),
                            )
                        }
                    }),
            )
            .child(
                row()
                    .id("trash-place")
                    .h(px(29.))
                    .w_full()
                    .gap(px(9.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .filled_feedback(rgb(selection_marker(self.is_trash())))
                    .child(icon("trash", 17., BLUE))
                    .child("Trash")
                    .on_click(cx.listener(|v, _, w, cx| v.go_special(SpecialPlace::Trash, w, cx)))
                    .context_menu(|menu, _, _| {
                        menu.menu("Open in New Tab", Box::new(crate::trash::OpenTrashTab))
                    }),
            )
            .child(section("Standard Folders"));
        for (index, (path, label, icon)) in self.standard.iter().enumerate() {
            if self.folders.iter().any(|f| f.root == *path) {
                continue;
            }
            body = body.child(self.place(index, path.clone(), label.clone(), icon, false, cx));
        }
        let mut folders = column()
            .relative()
            .flex_shrink_0()
            .child(section("Connected Folders"));
        for (i, f) in self.folders.iter().enumerate() {
            let nested = self
                .folders
                .iter()
                .any(|p| p.root != f.root && f.root.starts_with(&p.root));
            folders = folders.child(div().w_full().flex().when(nested, |d| d.pl(px(12.))).child(
                self.place(
                    i + self.standard.len(),
                    f.root.clone(),
                    f.name.clone(),
                    "folder",
                    true,
                    cx,
                ),
            ));
        }
        body = body
            .child(folders.children(self.tour.mark(tour::Step::Folders, cx)))
            .child(section("Drives"));
        for (i, drive) in self.drives.rows.iter().cloned().enumerate() {
            let target = drive.clone();
            let available = target.mount_point.is_some() || target.mountable;
            let mut entry = row()
                .id(("drive-place", i))
                .w_full().h(px(29.)).gap(px(8.)).px(px(12.)).rounded(px(6.))
                .when(available, |d| d.control_feedback().on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(p) = &target.mount_point {
                        this.go(p.clone(), w, cx)
                    } else {
                        this.drive_action(target.clone(), false, w, cx)
                    }
                })))
                .child(icon("drive", 17., BLUE))
                .child(div().flex_1().min_w_0().truncate().child(drive.name.clone()));
            if drive.ejectable && drive.mount_point.is_some() {
                entry = entry.child(
                    div()
                        .id(("eject-drive", i))
                        .rounded(px(4.)).px(px(3.)).control_feedback()
                        .child("⏏")
                        .tooltip(|w, cx| Tooltip::new("Eject").build(w, cx))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.drive_action(drive.clone(), true, w, cx)
                        })),
                );
            }
            body = body.child(entry);
        }
        let chats = self.sidebar_chats(frame_time, cx);
        column()
            .flex_shrink_0()
            .w(px(self.side_width(window)))
            .h_full()
            .bg(crate::appearance::sidebar_color())
            .map(|pane| with_separator(pane, Placement::Right))
            .child(
                body.children(
                    chats.map(|chats| chats.children(self.tour.mark(tour::Step::Chats, cx))),
                ),
            )
            .child(
                row()
                    .id("settings-sidebar")
                    .relative()
                    .children(self.tour.mark(tour::Step::Settings, cx))
                    .m(px(11.))
                    .px(px(8.))
                    .h(px(29.))
                    .gap(px(8.))
                    .rounded_md()
                    .control_feedback()
                    .child(icon("settings", 17., BLUE))
                    .child("Settings")
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::settings::open(
                            this.state.clone(),
                            this.folder.clone(),
                            crate::settings::Page::Appearance,
                            cx,
                        )
                    })),
            )
    }
}
