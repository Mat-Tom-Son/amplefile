use super::*;
use crate::appearance::theme::Color;
use amplefile_desktop::ui::ShortcutRow;
use gpui::ScrollHandle;

pub(super) struct Navigation {
    tabs: Vec<FocusHandle>,
    scroll: ScrollHandle,
    pub body: ScrollHandle,
    viewport: Option<gpui::Size<gpui::Pixels>>,
    pub keyboard_focus: bool,
}
impl Navigation {
    pub fn new(cx: &App) -> Self {
        Self {
            tabs: Page::ALL.iter().map(|_| cx.focus_handle()).collect(),
            scroll: ScrollHandle::new(),
            body: ScrollHandle::new(),
            viewport: None,
            keyboard_focus: false,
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
    let button = IconButton::new(
        crate::appearance::ui(),
        "close-settings",
        "Close Settings",
        "close-20",
    )
    .size(IconButtonSize::SettingsClose)
    .build();
    Description::new("close-settings", Role::Button, "Close Settings")
        .press(button, |_, w, cx| crate::dialog::close(w, cx))
}
impl Settings {
    pub(super) fn focus_page_tab(&self, page: Page, w: &mut Window) {
        if let Some(i) = Page::ALL.iter().position(|p| *p == page)
            && let Some(tab) = self.navigation.tabs.get(i)
        {
            tab.focus(w);
            self.navigation.scroll.scroll_to_item(i);
        }
    }

    pub(super) fn select_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        self.focus_page_tab(page, w);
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
        let ui = crate::appearance::ui();
        let rail = SettingsPane::tabs(&self.navigation.scroll, narrow).on_key_down(cx.listener(
            |s, e: &gpui::KeyDownEvent, w, cx| {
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
                s.navigation.keyboard_focus = true;
                s.select_page(Page::ALL[next], w, cx);
                cx.stop_propagation();
            },
        ));
        let mut rail = rail;
        for (i, page) in Page::ALL.iter().copied().enumerate() {
            let selected = page == self.page;
            let focus = &self.navigation.tabs[i];
            let click = std::rc::Rc::new(cx.listener(move |s, event: &gpui::ClickEvent, w, cx| {
                s.navigation.keyboard_focus = event.is_keyboard();
                s.select_page(page, w, cx);
            }));
            let tab = SettingsPane::tab(
                ui,
                ("settings-page", i),
                page.label(),
                page.symbol(),
                selected,
                narrow,
            )
            .when(self.navigation.keyboard_focus, |tab| {
                SettingsPane::tab_focus(ui, tab)
            })
            .when(narrow, |tab| {
                tab.tooltip(move |_, cx| crate::controls::tooltip(page.label(), cx))
            })
            .track_focus(&focus.clone().tab_stop(selected))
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
        SettingsPane::rail(ui, narrow, rgb(Color::Sidebar), rail, close())
    }
    pub(super) fn content(&self, narrow: bool, inner: gpui::AnyElement, cx: &Context<Self>) -> Div {
        let mut body = SettingsPane::body(&self.navigation.body)
            .when(self.page == Page::About && !self.icon_credits, |body| {
                body.pb(SPACE_12)
            });
        if self.read_failed
            && !self.page.inline_read_error()
            && let Some(error) = &self.error
        {
            body = body.child(
                Description::new("settings-read-error", Role::Alert, error.clone())
                    .properties(|node| node.set_live(accesskit::Live::Assertive))
                    .wrap(col().gap(SPACE_4).child(note(error.clone())).when(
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
        SettingsPane::content(
            crate::appearance::ui(),
            self.page.label(),
            (!narrow).then(close),
            body,
            div()
                .absolute()
                .inset_0()
                // The fade is painted as a quad. Leave the dialog's rounded
                // corners untouched, inside the page's horizontal padding.
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .left(RADIUS_DIALOG)
                        .right(RADIUS_DIALOG)
                        .child(crate::controls::scroll_edges(
                            self.navigation.body.clone(),
                            rgb(Color::Panel),
                        )),
                )
                .child(crate::controls::scrollbar(
                    "settings-scrollbar",
                    &self.navigation.body,
                    self.focus.clone(),
                )),
        )
    }
    pub(super) fn shortcuts(&self, cx: &App) -> Div {
        let ui = crate::appearance::ui();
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
                let mut caps = row().gap(SPACE_3).justify_end();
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
                        caps = caps.child(ShortcutRow::key(ui, text));
                    }
                }
                card = card.child(semantics::text(
                    ("shortcut", i),
                    format!("{label}, {keys}"),
                    ShortcutRow::render(ui, label, caps, i > 0),
                ));
            }
            col()
                .gap(SPACE_6)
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
        let mut page = col().gap(SPACE_18);
        for group in groups {
            page = page.child(render_group(group));
        }
        page
    }
    pub(super) fn take_tour(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        crate::dialog::close(w, cx);
        cx.defer(crate::window_book::replay_tour);
    }
    pub(super) fn about(&self, inline: bool, cx: &Context<Self>) -> Div {
        let ui = crate::appearance::ui();
        let details = |label: &'static str, value: &'static str| {
            SettingsRow::detail(ui, false)
                .child(label)
                .child(semantics::text(
                    label,
                    value,
                    ui.ellipsis(value, Text::Settings)
                        .text_color(ui.palette.muted),
                ))
        };
        let version = format!("Version {}", amplefile_core::identity::VERSION);
        let icon = gpui::img(gpui::ImageSource::Resource(gpui::Resource::Embedded(
            "about-app.png".into(),
        )));
        let label = col()
            .gap(SPACE_2)
            .when(!inline, |label| label.items_center())
            .child(
                ui.metrics
                    .text(div(), Text::Display)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("AmpleFile"),
            )
            .child(semantics::text(
                "about-version",
                version.clone(),
                note(version),
            ));
        let identity = if inline {
            row()
                .justify_center()
                .gap(SPACE_12)
                .child(icon.size(ABOUT_ICON_SIZE / 2.))
                .child(label)
        } else {
            col()
                .items_center()
                .gap(SPACE_8)
                .child(icon.size(ABOUT_ICON_SIZE))
                .child(label)
        };
        col()
            .gap(if inline { SPACE_12 } else { SPACE_16 })
            .pt(SPACE_4)
            .child(identity)
            .child(
                settings_card().child(details("License", "MIT")).child({
                    #[cfg(target_os = "macos")]
                    let updates = if let Some(update) = crate::mac_updates::Updates::view(cx) {
                        SettingsRow::layout(ui, false)
                            .child(col().gap(SPACE_2).flex_1().min_w_0().child("Updates").child(semantics::text(
                                "installed-update-status", update.message.clone(), note(update.message),
                            )))
                            .child(settings_action("mac-update-action", update.action)
                                .disabled(!update.enabled)
                                .on_click(cx.listener(|s, _, window, cx| crate::mac_updates::Updates::act(&s.state, window, cx))))
                    } else {
                        details("Updates", "This build updates manually.")
                    };
                    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                    let updates = details("Updates", "This build updates manually.");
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
                            SettingsRow::layout(ui, false)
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
                    .gap(SPACE_12)
                    .child(
                        row().w_full().justify_center().child(
                            settings_action("take-tour", "Take the Tour").min_w(ABOUT_TOUR_WIDTH)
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
                        .reveal_in(&self.navigation.body)
                        .when(self.icon_credits, |disclosure| disclosure.body(
                            col().gap(SPACE_8)
                                .child(note("File type and folder icons come from vscode-icons by Roberto Huertas and contributors (MIT), adapted for inline rendering with simplified paths."))
                                .child(row().gap(SPACE_8)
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
