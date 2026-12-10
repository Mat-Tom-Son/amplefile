use super::*;
use crate::appearance::theme::Color;
use crate::controls::ControlFeedback;
use gpui::ScrollHandle;

pub(super) struct Navigation {
    tabs: Vec<FocusHandle>,
    scroll: ScrollHandle,
    pub body: ScrollHandle,
    viewport: Option<gpui::Size<gpui::Pixels>>,
}
impl Navigation {
    pub fn new(cx: &App) -> Self {
        Self {
            tabs: Page::ALL.iter().map(|_| cx.focus_handle()).collect(),
            scroll: ScrollHandle::new(),
            body: ScrollHandle::new(),
            viewport: None,
        }
    }
}
impl Page {
    fn symbol(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Providers => "providers",
            Self::Models => "models",
            Self::ComputerControl => "desktop",
            Self::Search => "search-20",
            Self::Automations => "automations",
            Self::CommandLine => "terminal",
            #[cfg(target_os = "linux")]
            Self::FileManager => "folder-open",
            Self::RecentlyDeleted => "trash",
            Self::Shortcuts => "keyboard",
            Self::About => "info",
        }
    }
}
fn close() -> impl IntoElement {
    let button = row()
        .id("close-settings")
        .size(px(28.))
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(gpui::transparent_black())
        .bg(rgb(Color::Button))
        .text_color(rgb(Color::TextMuted))
        .cursor_default()
        .hover(|s| s.bg(rgb(Color::ButtonHover)).text_color(rgb(Color::Text)))
        .in_focus(|mut style| {
            style.box_shadow = Some(vec![crate::controls::focus_ring(
                rgb(Color::AccentText),
                2.,
            )]);
            style
        })
        .transition_feedback(110, Some(crate::controls::CONTROL_PRESS_SCALE))
        .child(gpui::svg().path("close-20").size(px(14.)))
        .tooltip(|w, cx| gpui_component::tooltip::Tooltip::new("Close Settings").build(w, cx));
    Description::new("close-settings", Role::Button, "Close Settings")
        .press(button, |_, w, cx| crate::dialog::close(w, cx))
}
impl Settings {
    pub(super) fn select_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = Page::ALL.iter().position(|p| *p == page)
            && let Some(tab) = self.navigation.tabs.get(i)
        {
            tab.focus(w);
            self.navigation.scroll.scroll_to_item(i);
        }
        self.load(page, false, cx);
    }
    pub(super) fn update_navigation_layout(&mut self, w: &mut Window, cx: &Context<Self>) {
        let size = w.viewport_size();
        if self.navigation.viewport.replace(size) == Some(size) {
            return;
        }
        // GPUI records the scroll axis and viewport during prepaint. Reveal
        // the selection after the resized rail has its new measurements.
        let settings = cx.weak_entity();
        w.on_next_frame(move |_, cx| {
            let _ = settings.update(cx, |s, cx| {
                if let Some(index) = Page::ALL.iter().position(|p| *p == s.page) {
                    s.navigation.scroll.scroll_to_item(index);
                    cx.notify();
                }
            });
        });
    }
    pub(super) fn navigation(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let font = crate::appearance::text_size();
        let radius = crate::appearance::theme::DIALOG_RADIUS;
        let rail = div()
            .flex()
            .id("settings-nav-pages")
            .track_scroll(&self.navigation.scroll)
            .map(|d| {
                if narrow {
                    d.flex_row()
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .items_center()
                } else {
                    d.flex_col().h_full().overflow_y_scroll()
                }
            })
            .on_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, w, cx| {
                let Some(i) = s.navigation.tabs.iter().position(|tab| tab.is_focused(w)) else {
                    return;
                };
                let count = Page::ALL.len();
                let next = match e.keystroke.key.as_ref() {
                    "left" | "up" => (i + count - 1) % count,
                    "right" | "down" => (i + 1) % count,
                    "home" => 0,
                    "end" => count - 1,
                    "enter" | "space" => i,
                    _ => return,
                };
                s.select_page(Page::ALL[next], w, cx);
                cx.stop_propagation();
            }));
        let mut rail = rail.gap(px(1.));
        for (i, page) in Page::ALL.iter().copied().enumerate() {
            let selected = page == self.page;
            let focus = &self.navigation.tabs[i];
            let click =
                std::rc::Rc::new(cx.listener(move |s, _, w, cx| s.select_page(page, w, cx)));
            let tab = row()
                .id(("settings-page", i))
                .flex_shrink_0()
                .track_focus(&focus.clone().tab_stop(selected))
                .when(!narrow, |d| d.w_full())
                .h(px(crate::appearance::row_height() + 2.))
                .px(px(8.))
                .gap(px(8.))
                .rounded(px(7.))
                .text_size(px(font))
                .border_1()
                .border_color(gpui::transparent_black())
                .text_color(crate::appearance::rgb(Color::Text))
                .cursor_default()
                .when(selected, |d| {
                    d.bg(crate::appearance::rgb(Color::ControlSelected))
                })
                .when(!selected, |d| {
                    d.hover(|s| s.bg(crate::appearance::rgb(Color::ButtonHover)))
                })
                .focus(|s| s.border_color(crate::appearance::rgb(Color::AccentText)))
                .transition_feedback(140, None)
                .child(
                    gpui::svg()
                        .path(page.symbol())
                        .size(px(16.))
                        .text_color(crate::appearance::rgb(Color::AccentText)),
                )
                .child(div().whitespace_nowrap().child(page.label()))
                .on_click({
                    let click = click.clone();
                    move |e, w, cx| click(e, w, cx)
                });
            rail = rail.child(
                Description::new(("settings-tab", i), Role::Tab, page.label())
                    .properties(|node| node.set_selected(selected))
                    .focused_with(focus.clone())
                    .click(click)
                    .wrap(tab),
            );
        }
        let rail = Description::new("settings-pages", Role::TabList, "Settings Pages").wrap(rail);
        if narrow {
            row()
                .h(px(52.))
                .px(px(10.))
                .flex_shrink_0()
                .border_b_1()
                .border_color(crate::appearance::rgb(Color::Border))
                .bg(crate::appearance::rgb(Color::Sidebar))
                .rounded_tl(radius)
                .rounded_tr(radius)
                .child(rail)
                .child(close())
        } else {
            col()
                .gap_0()
                .w(px(196.))
                .h_full()
                .p(px(10.))
                .flex_shrink_0()
                .border_r_1()
                .border_color(crate::appearance::rgb(Color::Border))
                .bg(crate::appearance::rgb(Color::Sidebar))
                .rounded_tl(radius)
                .rounded_bl(radius)
                .child(
                    note("Settings")
                        .px(px(8.))
                        .py(px(6.))
                        .text_size(px(11. * font / 13.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(rail)
        }
    }
    pub(super) fn content(&self, narrow: bool, inner: gpui::AnyElement, cx: &Context<Self>) -> Div {
        let mut body = col()
            .id("settings-content")
            .gap(px(18.))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.navigation.body)
            .pl(px(24.))
            .pr(px(34.))
            .pt(px(6.))
            .pb(px(28.));
        if self.read_failed
            && !self.page.inline_read_error()
            && let Some(error) = &self.error
        {
            body = body.child(
                Description::new("settings-read-error", Role::Alert, error.clone())
                    .properties(|node| node.set_live(accesskit::Live::Assertive))
                    .wrap(col().gap_1().child(note(error.clone())).when(
                        self.page != Page::CommandLine || self.data.is_null(),
                        |body| {
                            body.child(
                                row().child(
                                    settings_action("retry-settings", "Try Again")
                                        .disabled(self.busy)
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.load(s.page, true, cx)),
                                        ),
                                ),
                            )
                        },
                    )),
            );
        }
        body = body.child(inner);
        if let Some(notice) = &self.notice {
            body = body.child(
                crate::semantics::Description::new(
                    "settings-notice",
                    accesskit::Role::Status,
                    notice.clone(),
                )
                .properties(|node| node.set_live(accesskit::Live::Polite))
                .wrap(note(notice.clone())),
            );
        }
        if !self.read_failed
            && let Some(e) = &self.error
        {
            body = body.child(
                crate::semantics::Description::new(
                    "settings-problem",
                    accesskit::Role::Alert,
                    e.clone(),
                )
                .properties(|node| node.set_live(accesskit::Live::Assertive))
                .wrap(note(e.clone())),
            );
        }
        let body = Description::new("settings-page-content", Role::TabPanel, self.page.label())
            .identified_by(page_panel_id())
            .wrap(body);
        col()
            .gap_0()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                row()
                    .h(px(52.))
                    .flex_shrink_0()
                    .pl(px(24.))
                    .pr(px(14.))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(crate::appearance::text_size() * 15. / 13.))
                            .child(self.page.label()),
                    )
                    .when(!narrow, |r| r.child(close())),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(body)
                    .child(crate::controls::scrollbar(
                        "settings-scrollbar",
                        &self.navigation.body,
                        self.focus.clone(),
                    )),
            )
    }
    pub(super) fn shortcuts(&self, cx: &App) -> Div {
        let mut groups = Vec::<(&str, Vec<(&'static str, String)>)>::new();
        for (group, label, keys) in crate::shortcuts::bindings(cx) {
            if groups.last().is_none_or(|g| g.0 != group) {
                groups.push((group, Vec::new()));
            }
            if let Some((_, rows)) = groups.last_mut() {
                rows.push((label, keys));
            }
        }
        let render_group = |(name, bindings): (&str, Vec<(&'static str, String)>)| {
            let mut card = settings_card();
            for (i, (label, keys)) in bindings.into_iter().enumerate() {
                let mut caps = row().gap(px(3.)).justify_end();
                for (n, set) in keys.split("  /  ").enumerate() {
                    if n > 0 {
                        caps = caps.child(note("/"));
                    }
                    for key in set.split('-') {
                        let text = match key {
                            "cmd" => "⌘".into(),
                            "ctrl" => "Ctrl".into(),
                            "shift" => "Shift".into(),
                            "alt" => "Alt".into(),
                            "up" => if cfg!(target_os = "macos") {
                                "↑"
                            } else {
                                "Arrow up"
                            }
                            .into(),
                            "down" => if cfg!(target_os = "macos") {
                                "↓"
                            } else {
                                "Arrow down"
                            }
                            .into(),
                            "left" => if cfg!(target_os = "macos") {
                                "←"
                            } else {
                                "Arrow left"
                            }
                            .into(),
                            "right" => if cfg!(target_os = "macos") {
                                "→"
                            } else {
                                "Arrow right"
                            }
                            .into(),
                            "pageup" => "Page Up".into(),
                            "pagedown" => "Page Down".into(),
                            "enter" => "Enter".into(),
                            "escape" => "Esc".into(),
                            s if s.len() == 1 => s.to_uppercase(),
                            s => {
                                let mut c = s.chars();
                                c.next().map_or_else(String::new, |v| {
                                    v.to_uppercase().to_string() + c.as_str()
                                })
                            }
                        };
                        caps = caps.child(
                            div()
                                .rounded(px(4.))
                                .bg(crate::appearance::rgb(Color::Button))
                                .px(px(4.))
                                .text_size(px(11.))
                                .child(text),
                        );
                    }
                }
                card = card.child(semantics::text(
                    ("shortcut", i),
                    format!("{label}, {keys}"),
                    row()
                        .min_h(px(31.))
                        .px(px(9.))
                        .gap(px(5.))
                        .when(i > 0, |r| {
                            r.border_t_1()
                                .border_color(crate::appearance::rgb(Color::Border))
                        })
                        .child(div().flex_1().min_w_0().child(label))
                        .child(caps),
                ));
            }
            col()
                .gap(px(6.))
                .child(
                    Description::new(
                        SharedString::from(format!("shortcut-heading-{name}")),
                        Role::Heading,
                        name,
                    )
                    .wrap(settings_heading(name.to_owned())),
                )
                .child(
                    Description::new(
                        SharedString::from(format!("shortcut-group-{name}")),
                        Role::Group,
                        name,
                    )
                    .wrap(card),
                )
        };
        let mut page = col().gap(px(18.));
        for group in groups {
            page = page.child(render_group(group));
        }
        page
    }
    pub(super) fn take_tour(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        crate::dialog::close(w, cx);
        cx.defer(crate::window_book::replay_tour);
    }
    pub(super) fn about(&self, cx: &Context<Self>) -> Div {
        let details = |label: &'static str, value: &'static str| {
            row()
                .justify_between()
                .px(px(14.))
                .min_h(px(36.))
                .child(label)
                .child(semantics::text(label, value, note(value)))
        };
        let version = format!("Version {}", amplefile_core::identity::VERSION);
        col()
            .gap(px(18.))
            .child(
                col()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        gpui::img(gpui::ImageSource::Resource(gpui::Resource::Embedded(
                            "about-app.png".into(),
                        )))
                        .size(px(96.)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(20.))
                            .child("AmpleFile"),
                    )
                    .child(semantics::text("about-version", version.clone(), note(version))),
            )
            .child(
                settings_card().child(details("License", "MIT")).child({
                    #[cfg(not(target_os = "linux"))]
                    let updates = details("Updates", "Replace this local build with a newer version to update.");
                    #[cfg(target_os = "linux")]
                    let updates = {
                        use crate::installed_updates::{InstalledUpdate, Status};
                        let unavailable = "Updates are not available in this build.";
                        let status = InstalledUpdate::status(cx);
                        let message = match status {
                            Status::Unavailable | Status::Enrolled => None,
                            Status::Ready(version) if version == amplefile_core::identity::VERSION => {
                                Some(amplefile_core::rpm_installation::RESTART_REQUIRED.into())
                            }
                            Status::Ready(version) => Some(
                                format!("AmpleFile {version} was installed. Restart AmpleFile to use it."),
                            ),
                            Status::Restarting => Some("Restarting AmpleFile...".into()),
                        };
                        if let Some(message) = message {
                            let restarting = *status == Status::Restarting;
                            row().justify_between().px(px(14.)).min_h(px(42.))
                                .child(col().child("Updates").child(semantics::text(
                                    "installed-update-status", message.clone(), note(message),
                                )))
                                .child(settings_action("restart-installed-update", if restarting { "Restarting" } else { "Restart to Update" })
                                    .disabled(restarting)
                                    .on_click(cx.listener(|s, _, window, cx| crate::installed_updates::confirm(&s.state, window, cx))))
                        } else {
                            details("Updates", if *status == Status::Enrolled {
                                "AmpleFile updates arrive with your system's software updates."
                            } else {
                                unavailable
                            })
                        }
                    };
                    updates.border_t_1().border_color(crate::appearance::rgb(Color::Border))
                }),
            )
            .child(
                col()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        row().w_full().justify_center().child(
                            settings_action("take-tour", "Take the Tour")
                                .on_click(cx.listener(|s, _, w, cx| s.take_tour(w, cx))),
                        ),
                    )
                    .child(
                        crate::controls::Disclosure::new(
                            "icon-credits",
                            "Icon Credits",
                            self.icon_credits,
                            cx.listener(|s, _, _, cx| {
                                s.icon_credits = !s.icon_credits;
                                cx.notify();
                            }),
                        )
                        .when(self.icon_credits, |disclosure| disclosure.body(
                            col().gap_2()
                                .child(note("File type and folder icons come from vscode-icons by Roberto Huertas and contributors (MIT), adapted for inline rendering with simplified paths."))
                                .child(row().gap_2()
                                    .child(Button::new("vscode-icon-project").compact().ghost().label("vscode-icons")
                                        .on_click(|_, _, cx| cx.open_url("https://github.com/vscode-icons/vscode-icons")))
                                    .child(Button::new("vscode-icon-license").compact().ghost().label("MIT")
                                        .on_click(|_, _, cx| cx.open_url("https://github.com/vscode-icons/vscode-icons/blob/master/LICENSE"))))
                                .child(note("Connected Folder symbols come from Fluent UI System Icons by Microsoft (MIT)."))
                                .child(note("Chat header marks come from T3 Code, Lobe Icons, GitHub Octicons, and Pi under the MIT License."))
                                .child(note("Additional control icons come from GPUI Component Assets (Apache-2.0)."))
                                .child(note("Brand names and marks belong to their respective owners; their use does not imply endorsement."))
                                .child(note("These artwork licenses are separate from the MIT license for AmpleFile’s own code. The icons are provided without warranties under their respective licenses.")),
                        )),
                    ),
            )
    }
}
