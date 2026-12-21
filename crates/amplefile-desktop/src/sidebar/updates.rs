//! The sidebar shows the Engine's offers and operations. Dismissals belong to the preview profile.
use super::*;
use crate::appearance::theme::Color;
use crate::views::row;
use amplefile_desktop::ui::{Button as DesignButton, ButtonSize, ButtonVariant, UpdateRow, tokens};
#[cfg(target_os = "linux")]
use amplefile_desktop::ui::{NavRow, NavRowKind};
use amplefile_engine::{Harness, SetupAction, SetupPhase, SetupRequest};
use amplefile_host::HostClient;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct UpdateCards {
    rows: HashMap<Harness, UpdateCard>,
    expanded: bool,
}

struct UpdateCard {
    focus: gpui::FocusHandle,
    motion: crate::motion::CollapsingPaint,
}

#[derive(Clone, Debug, PartialEq)]
enum Update {
    Available(String),
    Waiting(Uuid),
    Working(Uuid, Option<u8>),
    Failed,
}

#[derive(Default)]
pub(super) struct Updates {
    dismissed: HashMap<Harness, String>,
    rows: Vec<(Harness, Update)>,
    submitting: HashSet<Harness>,
}

impl gpui::Global for Updates {}

impl Updates {
    fn file(state: &Path) -> PathBuf {
        state.join("native-window/dismissed-app-updates.json")
    }

    pub(super) fn observe(state: &Path, cx: &mut Context<FileManager>) {
        if !cx.has_global::<Self>() {
            let dismissed = preferences::read(&Self::file(state))
                .ok()
                .flatten()
                .unwrap_or_default();
            cx.set_global(Self {
                dismissed,
                ..Self::default()
            });
            let state = state.to_owned();
            cx.spawn(async move |_, cx| {
                let executor = cx.background_executor().clone();
                let mut refresh_at = Instant::now();
                let mut updating = HashSet::new();
                loop {
                    executor.timer(Duration::from_secs(2)).await;
                    let state = state.clone();
                    let refresh = Instant::now() >= refresh_at;
                    let result = executor
                        .spawn(async move {
                            let client = HostClient::connect(&state)?;
                            let offers = client.harness_updates(refresh)?;
                            let states: HashMap<_, _> =
                                client.harness_setup_states()?.into_iter().collect();
                            Ok::<_, io::Error>(
                                Harness::ALL
                                    .into_iter()
                                    .filter_map(|h| {
                                        let offer = || {
                                            offers
                                                .iter()
                                                .find(|offer| offer.harness == h)
                                                .and_then(|offer| offer.available_version.clone())
                                                .map(Update::Available)
                                        };
                                        let row = match states.get(&h) {
                                            Some(op) if op.action == SetupAction::Update => {
                                                Some(match op.phase {
                                                    SetupPhase::Waiting => Update::Waiting(op.id),
                                                    SetupPhase::Working | SetupPhase::Code => {
                                                        Update::Working(op.id, op.percent)
                                                    }
                                                    SetupPhase::Failed => Update::Failed,
                                                })
                                            }
                                            Some(op) if op.phase != SetupPhase::Failed => None,
                                            _ => offer(),
                                        };
                                        row.map(|row| (h, row))
                                    })
                                    .collect::<Vec<_>>(),
                            )
                        })
                        .await;
                    if let Ok(rows) = result {
                        let live: HashSet<_> = rows
                            .iter()
                            .filter_map(|(harness, row)| {
                                matches!(row, Update::Waiting(_) | Update::Working(_, _))
                                    .then_some(*harness)
                            })
                            .collect();
                        if refresh {
                            refresh_at = Instant::now() + Duration::from_secs(30 * 60);
                        }
                        if !updating.is_subset(&live) {
                            // The Engine drops the previous offer when an update settles,
                            // including after cancellation. Pick up the resulting version.
                            refresh_at = Instant::now();
                        }
                        updating = live;
                        if cx
                            .update(|cx| {
                                if cx.global::<Self>().rows != rows {
                                    cx.update_global::<Self, _>(|updates, _| updates.rows = rows);
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    } else if cx.update(|_| ()).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.observe_global::<Self>(|_, cx| cx.notify()).detach();
    }

    fn dismiss(harness: Harness, version: &str, state: &Path, cx: &mut App) -> io::Result<()> {
        let file = Self::file(state);
        let mut dismissed: HashMap<Harness, String> = preferences::read(&file)?.unwrap_or_default();
        dismissed.insert(harness, version.into());
        preferences::write(&file, &dismissed)?;
        cx.update_global::<Self, _>(|updates, _| updates.dismissed = dismissed);
        Ok(())
    }

    fn visible(&self, harness: Harness, row: &Update) -> bool {
        match row {
            Update::Available(version) => self.dismissed.get(&harness) != Some(version),
            _ => true,
        }
    }
}

fn request(view: &mut FileManager, harness: Harness, row: Update, cx: &mut Context<FileManager>) {
    if cx.global::<Updates>().submitting.contains(&harness) {
        return;
    }
    cx.update_global::<Updates, _>(|updates, _| {
        updates.submitting.insert(harness);
    });
    let state = view.state.clone();
    let work = cx.background_executor().spawn(async move {
        let client = HostClient::connect(&state)?;
        let request = match row {
            Update::Available(version) => SetupRequest::Update { version },
            Update::Waiting(id) | Update::Working(id, _) => SetupRequest::Cancel { id },
            Update::Failed => {
                let version = client
                    .harness_updates(true)?
                    .into_iter()
                    .find(|offer| offer.harness == harness)
                    .and_then(|offer| offer.available_version)
                    .ok_or_else(|| io::Error::other("There’s no update available."))?;
                SetupRequest::Update { version }
            }
        };
        client.harness_setup(harness, request)
    });
    cx.spawn(async move |this, cx| {
        let result = work.await;
        let _ = cx.update(|cx| {
            cx.update_global::<Updates, _>(|updates, _| {
                updates.submitting.remove(&harness);
            });
        });
        if let Err(error) = result {
            let _ = this.update(cx, |view, cx| {
                view.chrome.error = Some(error.to_string());
                cx.notify();
            });
        }
    })
    .detach();
}

#[cfg(target_os = "linux")]
fn installed_update(width: f32, cx: &Context<FileManager>) -> Option<Div> {
    use crate::installed_updates::{InstalledUpdate, Status};
    let (label, version, accessible_name, tooltip) = match InstalledUpdate::status(cx) {
        Status::Unavailable | Status::Enrolled => return None,
        Status::Ready(version) => (
            if width < 196. {
                "Restart"
            } else {
                "Restart to Update"
            },
            Some(version.clone()),
            format!("Restart to Update: AmpleFile {version}"),
            format!(
                "AmpleFile {version} was installed with your system's software updates. AmpleFile asks, then quits and opens again to use it."
            ),
        ),
        Status::Restarting => (
            if width < 224. {
                "Restarting"
            } else {
                "Restarting to Update"
            },
            None,
            "Restarting to Update".into(),
            "AmpleFile is restarting to install the update.".into(),
        ),
    };
    let ui = crate::appearance::ui();
    let description = Description::new("sidebar-installed-update", Role::Button, accessible_name);
    let button = NavRow::render(
        ui,
        "sidebar-installed-update",
        NavRowKind::Footer,
        false,
        div()
            .size(tokens::UPDATE_DOT)
            .rounded_full()
            .bg(ui.palette.link),
        row()
            .gap(tokens::SPACE_6)
            .child(ui.ellipsis(label, tokens::Text::Body).flex_1())
            .children(
                version
                    .as_ref()
                    .map(|value| div().text_color(ui.palette.muted).child(value.clone())),
            ),
    )
    .tooltip(move |_, cx| crate::controls::tooltip(tooltip.clone(), cx));
    let announcement = version.as_ref().map(|version| {
        Description::new(
            "installed-update-announcement",
            Role::Status,
            format!("AmpleFile {version} was installed. Restart to Update is at the bottom of the sidebar."),
        )
        .properties(|node| node.set_live(accesskit::Live::Polite))
        .wrap(div().size_0())
    });
    let button = if version.is_some() {
        description
            .press(
                button,
                cx.listener(|view, _, window, cx| {
                    crate::installed_updates::confirm(&view.state, window, cx)
                }),
            )
            .inset_focus()
            .into_any_element()
    } else {
        description
            .properties(|node| node.set_disabled())
            .wrap(button)
            .into_any_element()
    };
    Some(column().children(announcement).child(button))
}

pub(super) fn footer(
    _width: f32,
    cards: &mut UpdateCards,
    window: &Window,
    cx: &Context<FileManager>,
) -> impl IntoElement {
    let updates = cx.global::<Updates>();
    let ui = crate::appearance::ui();
    let mut providers = column();
    // Several background offers can displace the places a person came to
    // navigate. A disclosure groups idle offers only. Work and failures stay
    // visible, including when an update was started in a different window.
    let offers = updates
        .rows
        .iter()
        .filter(|(harness, row)| {
            updates.visible(*harness, row) && matches!(row, Update::Available(_))
        })
        .count();
    let grouped = offers > 1;
    if grouped {
        let expanded = cards.expanded;
        let label = format!("Updates ({offers})");
        let control = UpdateRow::command(
            ui,
            "updates-disclosure",
            label.clone(),
            appearance::rgb(Color::ActiveSelection),
            false,
        )
        .child(
            icons::glyph(
                if expanded { "chevron-down" } else { "chevron" },
                tokens::CARET_ICON,
            )
            .text_color(ui.palette.muted),
        );
        providers = providers.child(
            Description::new("updates-disclosure", Role::Button, label)
                .properties(move |node| node.set_expanded(expanded))
                .press(
                    control,
                    cx.listener(|view, _, _, cx| {
                        let cards = &mut view.sidebar.updates;
                        cards.expanded = !cards.expanded;
                        cx.notify();
                    }),
                )
                .inset_focus(),
        );
    }
    for harness in Harness::ALL {
        let update = updates.rows.iter().find_map(|(key, row)| {
            (*key == harness && updates.visible(harness, row)).then_some(row)
        });
        let Some(update) = update else {
            if let Some(slot) = cards
                .rows
                .get_mut(&harness)
                .and_then(|card| card.motion.departing(window))
            {
                providers = providers.child(slot);
            } else {
                cards.rows.remove(&harness);
            }
            continue;
        };
        if grouped && !cards.expanded && matches!(update, Update::Available(_)) {
            cards.rows.remove(&harness);
            continue;
        }
        let card = cards.rows.entry(harness).or_insert_with(|| UpdateCard {
            focus: cx.focus_handle(),
            motion: Default::default(),
        });
        let focused_inside = card.focus.contains_focused(window, cx);
        let app = harness.label();
        let (label, action) = match update {
            Update::Available(_) => (format!("Update {app}"), None),
            Update::Waiting(_) => (format!("Waiting to Update {app}…"), Some("Cancel")),
            Update::Working(_, percent) => (
                percent.map_or_else(
                    || format!("Updating {app}…"),
                    |p| format!("Updating {app}… {p}%"),
                ),
                Some("Cancel"),
            ),
            Update::Failed => (format!("{app} Update Failed"), Some("Try Again")),
        };
        let disabled = updates.submitting.contains(&harness);
        let command = update.clone();
        let run = cx.listener(move |view, _, _, cx| request(view, harness, command.clone(), cx));
        let id = ("sidebar-update", harness as usize);
        let main = UpdateRow::command(
            ui,
            id,
            if grouped && matches!(update, Update::Available(_)) {
                app.to_owned()
            } else {
                label.clone()
            },
            appearance::rgb(Color::ActiveSelection),
            disabled,
        );
        let line = match update {
            Update::Available(version) => {
                let version = version.clone();
                let tooltip = format!("Update {app} to {version}");
                let main = main.tooltip(move |_, cx| crate::controls::tooltip(tooltip.clone(), cx));
                let description = Description::new(id, Role::Button, label);
                let main = if disabled {
                    description
                        .properties(|node| node.set_disabled())
                        .wrap(main)
                        .into_any_element()
                } else {
                    description
                        .press(main, run)
                        .inset_focus()
                        .into_any_element()
                };
                let hide_label = format!("Hide {app} Update");
                let hide = Description::new(
                    ("sidebar-dismiss-update", harness as usize),
                    Role::Button,
                    hide_label,
                )
                .press(
                    UpdateRow::hide(ui, ("hide-update", harness as usize), "Hide")
                        .when(focused_inside, |hide| hide.opacity(1.)),
                    cx.listener(move |view, _, _, cx| {
                        if let Err(error) = Updates::dismiss(harness, &version, &view.state, cx) {
                            view.chrome.error = Some(error.to_string());
                            cx.notify();
                        }
                    }),
                );
                UpdateRow::layout(main, Some(hide))
            }
            _ => {
                let status = Description::new(
                    ("sidebar-update-status", harness as usize),
                    Role::Status,
                    label,
                )
                .properties(|node| node.set_live(accesskit::Live::Polite))
                .wrap(main.pr(tokens::SPACE_8).flex_1().w_auto());
                let text = action.unwrap_or("Try Again");
                let label = if text == "Cancel" {
                    format!("Cancel {app} Update")
                } else {
                    text.to_owned()
                };
                let button = DesignButton::new(ui, id, text)
                    .size(ButtonSize::Compact)
                    .variant(ButtonVariant::Plain)
                    .disabled(disabled)
                    .build();
                let description = Description::new(id, Role::Button, label);
                let action = if disabled {
                    description
                        .properties(|node| node.set_disabled())
                        .wrap(button)
                        .into_any_element()
                } else {
                    description.press(button, run).into_any_element()
                };
                UpdateRow::layout(row().w_full().child(status).child(action), None::<Div>)
            }
        };
        providers = providers.child(
            row()
                .w_full()
                .flex_none()
                .child(line.track_focus(&card.focus))
                .when_some(card.motion.mounted(), |slot, paint| {
                    slot.capture_paint(paint)
                }),
        );
    }
    #[cfg(target_os = "linux")]
    let providers = providers.children(installed_update(_width, cx));
    providers
}
