//! The sidebar shows the Engine's offers and operations. Dismissals belong to the preview profile.
use super::*;
use crate::controls::Button;
use amplefile_engine::{Harness, SetupAction, SetupPhase, SetupRequest};
use amplefile_host::HostClient;
use gpui::SharedString;
use gpui_component::{Disableable, Sizable};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct UpdateCards(HashMap<Harness, UpdateCard>);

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
                view.error = Some(error.to_string());
                cx.notify();
            });
        }
    })
    .detach();
}

#[cfg(target_os = "linux")]
fn installed_update(width: f32, cx: &Context<FileManager>) -> Option<Div> {
    use crate::appearance::{rgb, theme::Color};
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
    Some(
        row().mx(px(11.)).mb(px(4.)).children(version.as_ref().map(|version| {
            Description::new(
                "installed-update-announcement",
                Role::Status,
                format!("AmpleFile {version} was installed. Restart to Update is at the bottom of the sidebar."),
            )
            .properties(|node| node.set_live(accesskit::Live::Polite))
            .wrap(div().size_0())
        })).child(
            Button::new("sidebar-installed-update")
                .small()
                .ghost()
                .w_full()
                .disabled(version.is_none())
                .accessible_as(Role::Button, accessible_name)
                .tooltip(tooltip)
                .child(
                    row()
                        .gap(px(6.))
                        .items_center()
                        .w_full()
                        .child(div().size(px(6.)).rounded_full().bg(rgb(Color::AccentText)))
                        .child(div().flex_1().child(label))
                        .children(
                            version
                                .map(|value| div().text_color(rgb(Color::TextMuted)).child(value)),
                        ),
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    crate::installed_updates::confirm(&view.state, window, cx)
                })),
        ),
    )
}

pub(super) fn footer(
    _width: f32,
    cards: &mut UpdateCards,
    window: &Window,
    cx: &Context<FileManager>,
) -> impl IntoElement {
    let updates = cx.global::<Updates>();
    let mut providers = column();
    for harness in Harness::ALL {
        let update = updates.rows.iter().find_map(|(key, row)| {
            (*key == harness && updates.visible(harness, row)).then_some(row)
        });
        let Some(update) = update else {
            if let Some(slot) = cards
                .0
                .get_mut(&harness)
                .and_then(|card| card.motion.departing(window))
            {
                providers = providers.child(slot);
            } else {
                cards.0.remove(&harness);
            }
            continue;
        };
        let card = cards.0.entry(harness).or_insert_with(|| UpdateCard {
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
        let group = SharedString::from(format!("sidebar-update-{}", harness.label()));
        let mut line = row()
            .id(("sidebar-update-line", harness as usize))
            .group(group.clone())
            .track_focus(&card.focus)
            .gap(px(4.))
            .mx(px(11.))
            .mb(px(4.))
            .justify_between();
        if action.is_some() {
            line = line.child(
                Description::new(
                    ("sidebar-update-status", harness as usize),
                    Role::Status,
                    label.clone(),
                )
                .properties(|node| node.set_live(accesskit::Live::Polite))
                .wrap(div().text_sm().min_w_0().child(label.clone())),
            );
        }
        let label = action.unwrap_or(label.as_str()).to_owned();
        let request_row = update.clone();
        let available_version = match update {
            Update::Available(version) => Some(version),
            _ => None,
        };
        line = line.child(
            Button::new(("sidebar-update", harness as usize))
                .small()
                .ghost()
                .max_w_full()
                .accessible_as(
                    Role::Button,
                    if action == Some("Cancel") {
                        format!("Cancel {app} Update")
                    } else {
                        label.clone()
                    },
                )
                .label(label)
                .when_some(available_version, |button, version| {
                    button.tooltip(format!("Version {version} is available."))
                })
                .disabled(updates.submitting.contains(&harness))
                .on_click(cx.listener(move |view, _, _, cx| {
                    request(view, harness, request_row.clone(), cx)
                })),
        );
        if let Some(version) = available_version {
            let version = version.clone();
            line = line.child(
                Description::new(
                    ("sidebar-dismiss-update-button", harness as usize),
                    Role::Button,
                    format!("Hide {app} Update"),
                )
                .press(
                    row()
                        .id(("sidebar-dismiss-update", harness as usize))
                        .size(px(20.))
                        .justify_center()
                        .flex_shrink_0()
                        .rounded(px(5.))
                        .opacity(if focused_inside { 1. } else { 0. })
                        .group_hover(group, |style| style.opacity(1.))
                        .in_focus(|style| style.opacity(1.))
                        .transition_feedback(120, None)
                        .tooltip(|window, cx| Tooltip::new("Hide").build(window, cx))
                        .child("×"),
                    cx.listener(move |view, _, _, cx| {
                        if let Err(error) = Updates::dismiss(harness, &version, &view.state, cx) {
                            view.error = Some(error.to_string());
                            cx.notify();
                        }
                    }),
                ),
            );
        }
        providers = providers.child(
            div()
                .flex_none()
                .child(line)
                .when_some(card.motion.mounted(), |slot, paint| {
                    slot.capture_paint(paint)
                }),
        );
    }
    #[cfg(target_os = "linux")]
    let providers = providers.children(installed_update(_width, cx));
    providers
}
