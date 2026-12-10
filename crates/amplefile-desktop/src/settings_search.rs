//! Search settings are machine-local. Each row pins its Connected Folder id.
use super::*;
use crate::{controls::Button, panel_search::Phase};
use amplefile_core::{
    INDEX_ATTENTION_PAGE_SIZE, IndexAttention, IndexPhase, IndexProgress, Registry,
    SmartSearchMode, smart_search_attention, smart_search_master_enabled, smart_search_status,
};
use amplefile_desktop::ui::{Button as UiButton, ButtonVariant, Ui};
use amplefile_host::{HostClient, WindowAction};
use gpui::{Animation, AnimationExt, SharedString};
use gpui_component::Disableable;
use serde_json::{Value, json};
use std::io;

pub fn read(state: &Path) -> io::Result<Value> {
    let enabled = smart_search_master_enabled(state)?;
    let mut rows = vec![];
    if enabled {
        let registry = match Registry::load(state) {
            Ok(registry) => registry,
            Err(error) => return Ok(json!({"enabled":enabled, "foldersError":error.to_string()})),
        };
        let ids = registry
            .folders()
            .iter()
            .map(|folder| folder.id.clone())
            .collect();
        let mut activity = HostClient::connect(state)
            .and_then(|host| host.smart_search_activity(ids))
            .unwrap_or_default();
        for folder in registry.folders() {
            let mut row = json!({"id":folder.id,"name":folder.name});
            match smart_search_status(state, folder) {
                Ok(status) => {
                    let activity = activity.remove(&folder.id).unwrap_or_default();
                    let phase = Phase::with_activity(Some(&status), false, &activity);
                    row["phase"] = json!(phase);
                    row["active"] = json!(
                        status.mode == "on"
                            && (status.indexing_now
                                || activity.work.is_some()
                                || phase == Phase::Waiting)
                    );
                    row["progress"] = json!(status.progress);
                    row["status"] = json!(status);
                }
                Err(e) => row["error"] = json!(e.to_string()),
            }
            rows.push(row);
        }
    }
    Ok(json!({"enabled":enabled,"folders":rows}))
}
#[derive(Clone, Hash)]
pub(super) enum Action {
    Refresh,
    Details(String),
    Pause(Vec<String>),
    Resume(Vec<String>),
    TurnOff(String),
    Files(String),
    Page(String, usize),
    Technical(String),
    Reveal(PathBuf),
}

impl Action {
    pub(super) fn apply(
        &self,
        settings: &mut Settings,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) {
        match self {
            Self::Refresh => settings.load(Page::Search, false, cx),
            Self::Details(id) => {
                if !settings.search_details.remove(id) {
                    settings.search_details.insert(id.clone());
                    if !settings.search_attention.contains_key(id) {
                        read_attention(settings, id.clone(), 0, cx);
                    }
                }
                cx.notify();
            }
            Self::Files(id) => {
                if let Some(attention) = settings.search_attention.get_mut(id) {
                    attention.shown = !attention.shown;
                }
                cx.notify();
            }
            Self::Page(id, offset) => read_attention(settings, id.clone(), *offset, cx),
            Self::Technical(id) => {
                if !settings.search_technical.remove(id) {
                    settings.search_technical.insert(id.clone());
                }
                cx.notify();
            }
            Self::Reveal(path) => {
                crate::dialog::close(window, cx);
                crate::window_book::reveal_file(path.clone(), window, cx);
            }
            Self::Pause(ids) => configure(settings, ids.clone(), SmartSearchMode::Paused, cx),
            Self::Resume(ids) => configure(settings, ids.clone(), SmartSearchMode::On, cx),
            Self::TurnOff(id) => configure(settings, vec![id.clone()], SmartSearchMode::Off, cx),
        }
    }
}

#[derive(Default)]
pub(super) struct Attention {
    offset: usize,
    shown: bool,
    loading: bool,
    result: Option<io::Result<(PathBuf, IndexAttention)>>,
}

fn read_attention(settings: &mut Settings, id: String, offset: usize, cx: &mut Context<Settings>) {
    let row = settings.search_attention.entry(id.clone()).or_default();
    if row.loading {
        return;
    }
    row.loading = true;
    let version = settings.version;
    let state = settings.state.clone();
    let scope = id.clone();
    let read = cx.background_executor().spawn(async move {
        let registry = Registry::load(&state)?;
        let folder = registry.select(&scope)?;
        Ok((
            folder.root.clone(),
            smart_search_attention(&state, folder, offset)?,
        ))
    });
    cx.spawn(async move |view, cx| {
        let result = read.await;
        let _ = view.update(cx, |s, cx| {
            if s.version == version
                && let Some(row) = s.search_attention.get_mut(&id)
            {
                row.offset = offset;
                row.loading = false;
                row.result = Some(result);
                cx.notify();
            }
        });
    })
    .detach();
    cx.notify();
}

pub(crate) fn reason(reason: &str) -> &'static str {
    match reason {
        "not-downloaded" => "Download to this computer",
        "too-large" => "Too large to read",
        "unsupported" => "File type can’t be read",
        "partial" => "Only part of this file is searchable",
        "binary" => "No readable text",
        "empty" => "No text found",
        "damaged" => "Couldn’t read this file",
        "locked" => "Needs a password",
        "timed-out" => "Took too long to read",
        "reader-ended" => "Couldn’t finish reading",
        "unreadable" | "read-failed" => "Couldn’t open this file",
        _ => "Couldn’t read this file",
    }
}

fn configure(
    settings: &mut Settings,
    folders: Vec<String>,
    mode: SmartSearchMode,
    cx: &mut Context<Settings>,
) {
    settings.change(
        move |host| {
            for folder in folders {
                host.window_action(WindowAction::ConfigureSmartSearch {
                    folder,
                    mode: Some(mode),
                    pictures: None,
                })?;
            }
            Ok(())
        },
        cx,
    )
}

fn folders(data: &Value) -> impl Iterator<Item = &Value> {
    data["folders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["error"].is_string() || f["status"]["enabled"] == true)
}
fn grouped_count(count: u64) -> String {
    let number = count.to_string();
    let mut grouped = String::with_capacity(number.len() + number.len() / 3);
    for (i, digit) in number.chars().enumerate() {
        if i > 0 && (number.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

pub(crate) fn progress_text(progress: &IndexProgress) -> Option<String> {
    match progress.phase {
        IndexPhase::ReadingFiles => progress.total.map(|total| {
            format!(
                "{} of {}",
                grouped_count(progress.done as u64),
                grouped_count(total as u64)
            )
        }),
        IndexPhase::Meaning => progress.seconds_left.map(|seconds| match seconds {
            0..=59 => "Less Than a Minute Left".into(),
            60 => "About a Minute Left".into(),
            _ => format!("About {} Minutes Left", grouped_count(seconds.div_ceil(60))),
        }),
        _ => None,
    }
}

pub(crate) fn running_progress(
    phase: Phase,
    progress: Option<IndexProgress>,
) -> Option<IndexProgress> {
    let Phase::Running(phase) = phase else {
        return None;
    };
    Some(progress.unwrap_or(IndexProgress {
        phase,
        done: 0,
        total: None,
        seconds_left: None,
    }))
}

fn progress_fraction(progress: &IndexProgress) -> Option<f32> {
    progress
        .total
        .filter(|&total| total > progress.done)
        .map(|total| progress.done as f32 / total as f32)
}

// The moving segment enters and leaves the clipped track on every pass.
fn progress_segment_start(t: f32) -> f32 {
    1.3 * t - 0.3
}

pub(crate) fn progress_bar(id: String, label: String, progress: IndexProgress) -> impl IntoElement {
    let fraction = progress_fraction(&progress);
    let description = crate::semantics::Description::new(
        SharedString::from(format!("search-progress-{id}")),
        accesskit::Role::ProgressIndicator,
        label,
    )
    .properties(|node| {
        if let Some(fraction) = fraction {
            node.set_min_numeric_value(0.);
            node.set_max_numeric_value(100.);
            node.set_numeric_value(f64::from(fraction) * 100.);
        }
        if let Some(text) = progress_text(&progress) {
            node.set_value(text);
        }
    });
    let fill = div()
        .h_full()
        .rounded_full()
        .bg(rgb(crate::appearance::theme::Color::ActiveSelection));
    let fill = match fraction {
        Some(fraction) => fill.w(gpui::relative(fraction)).into_any_element(),
        None => fill
            .absolute()
            .w(gpui::relative(0.3))
            .with_animation(
                SharedString::from(format!("search-progress-motion-{id}")),
                Animation::new(std::time::Duration::from_millis(1600)).repeat(),
                |fill, t| fill.left(gpui::relative(progress_segment_start(t))),
            )
            .into_any_element(),
    };
    description.wrap(
        div()
            .w_full()
            .h(SPACE_6)
            .relative()
            .overflow_hidden()
            .rounded_full()
            .bg(rgb(crate::appearance::theme::Color::Border))
            .child(fill),
    )
}

fn has_work(folder: &Value) -> bool {
    folder["active"] == true
}
fn detail(status: &Value) -> String {
    let files = status["files"].as_u64();
    let mut lines = vec![match files {
        None => "The first index is being prepared.".into(),
        Some(1) => "1 file is searchable.".into(),
        Some(n) => format!("{n} files are searchable."),
    }];
    if let Some(n) = status["pending"].as_u64().filter(|n| *n > 0) {
        lines.push(format!(
            "{n} {} pending or unreadable.",
            if n == 1 { "file is" } else { "files are" }
        ));
    }
    if files.is_some() {
        lines.push(
            if status["ranking"] == "hybrid" {
                "Matches use words and their meaning."
            } else {
                "Matches use words in the index."
            }
            .into(),
        );
    }
    lines.join(" ")
}

// A failed list read still returns the current master preference. Keep the
// last rows beside the error until the person retries that section.
pub(super) fn retain_folder_rows(previous: &Value, next: &mut Value) {
    if next["foldersError"].is_string() && previous["folders"].is_array() {
        next["folders"] = previous["folders"].clone();
    }
}

pub(super) fn observe_work(settings: &Settings, cx: &mut Context<Settings>) {
    if settings.data["foldersError"].is_string() || folders(&settings.data).next().is_none() {
        return;
    }
    let version = settings.version;
    let state = settings.state.clone();
    cx.spawn(async move |this, cx| {
        loop {
            let Ok(active) = this.read_with(cx, |s, _| folders(&s.data).any(has_work)) else {
                break;
            };
            cx.background_executor()
                .timer(std::time::Duration::from_secs(if active { 1 } else { 5 }))
                .await;
            if !this
                .read_with(cx, |s, _| {
                    s.page == Page::Search && s.version == version && !s.busy
                })
                .unwrap_or(false)
            {
                break;
            }
            let state = state.clone();
            let result = cx
                .background_executor()
                .spawn(async move { read(&state) })
                .await;
            let keep = this
                .update(cx, |s, cx| {
                    if s.version != version || s.busy {
                        return false;
                    }
                    match result {
                        Ok(mut data) => {
                            let keep = !data["foldersError"].is_string()
                                && folders(&data).next().is_some();
                            retain_folder_rows(&s.data, &mut data);
                            if s.data != data {
                                s.data = data;
                                cx.notify();
                            }
                            keep
                        }
                        Err(error) => {
                            s.error = Some(format!("Couldn’t read Search settings. {error}"));
                            s.read_failed = true;
                            cx.notify();
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
        }
    })
    .detach();
}

pub(super) fn page_actions(settings: &Settings) -> Vec<(&'static str, Action)> {
    let rows: Vec<_> = folders(&settings.data).collect();
    let group = |filter: fn(&Value) -> bool| {
        rows.iter()
            .copied()
            .filter(|f| filter(f))
            .filter_map(|f| f["id"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let mut actions = Vec::new();
    let pause = group(has_work);
    let resume = group(|f| f["status"]["mode"] == "paused");
    if !pause.is_empty() {
        actions.push(("Pause All", Action::Pause(pause)));
    }
    if !resume.is_empty() {
        actions.push(("Resume All", Action::Resume(resume)));
    }
    actions
}

pub(super) struct FolderRow {
    pub id: String,
    pub name: String,
    pub phase: Phase,
    pub details: Option<String>,
    progress: Option<IndexProgress>,
    pub notes: Vec<String>,
    pub files: Vec<(String, String, Action)>,
    status_action: Option<(&'static str, Action)>,
    expanded: Option<bool>,
    pub actions: Vec<(&'static str, Action)>,
}

pub(super) fn folder_rows(settings: &Settings) -> impl Iterator<Item = FolderRow> + '_ {
    folders(&settings.data).filter_map(|f| {
        let id = f["id"].as_str()?;
        let name = f["name"].as_str().unwrap_or(id).to_owned();
        if let Some(error) = f["error"].as_str() {
            return Some(FolderRow {
                id: id.into(),
                name,
                phase: Phase::Unavailable,
                details: Some(error.to_owned()),
                progress: None,
                notes: Vec::new(),
                files: Vec::new(),
                status_action: Some(("Try Again", Action::Refresh)),
                expanded: None,
                actions: Vec::new(),
            });
        }
        let status = &f["status"];
        let progress: Option<IndexProgress> = serde_json::from_value(f["progress"].clone()).ok();
        let phase = serde_json::from_value(f["phase"].clone()).ok()?;
        let expanded = settings.search_details.contains(id);
        let status_action = if status["mode"] == "paused" {
            Some(("Resume", Action::Resume(vec![id.into()])))
        } else if matches!(phase, Phase::Unavailable | Phase::WatchUnavailable) {
            Some(("Try Again", Action::Resume(vec![id.into()])))
        } else if has_work(f) {
            Some(("Pause", Action::Pause(vec![id.into()])))
        } else {
            None
        };
        let mut actions = Vec::new();
        let mut notes = Vec::new();
        let mut files = Vec::new();
        if expanded {
            if let Some(attention) = settings.search_attention.get(id) {
                match &attention.result {
                    Some(Ok((root, page))) if page.total > 0 => {
                        let label = if page.total == 1 {
                            "file needs"
                        } else {
                            "files need"
                        };
                        let reasons = page
                            .reasons
                            .iter()
                            .map(|(key, count)| format!("{count} · {}", reason(key)))
                            .collect::<Vec<_>>()
                            .join(". ");
                        notes.push(format!("{} {label} attention. {reasons}", page.total));
                        actions.push((
                            if attention.shown {
                                "Hide Files"
                            } else {
                                "Show Files"
                            },
                            Action::Files(id.into()),
                        ));
                        if attention.shown {
                            for file in &page.entries {
                                let relative = Path::new(&file.path);
                                if relative
                                    .components()
                                    .all(|part| matches!(part, std::path::Component::Normal(_)))
                                {
                                    files.push((
                                        file.path.clone(),
                                        reason(&file.reason).into(),
                                        Action::Reveal(root.join(relative)),
                                    ));
                                }
                            }
                            if attention.offset > 0 {
                                actions.push((
                                    "Previous Files",
                                    Action::Page(
                                        id.into(),
                                        attention.offset.saturating_sub(INDEX_ATTENTION_PAGE_SIZE),
                                    ),
                                ));
                            }
                            if attention.offset + INDEX_ATTENTION_PAGE_SIZE < page.total {
                                actions.push((
                                    "More Files",
                                    Action::Page(
                                        id.into(),
                                        attention.offset + INDEX_ATTENTION_PAGE_SIZE,
                                    ),
                                ));
                            }
                        }
                    }
                    Some(Err(error)) => {
                        notes.push(format!("Couldn’t read the file list. {error}"));
                        actions.push(("Try Again", Action::Page(id.into(), attention.offset)));
                    }
                    _ => (),
                }
            }
            actions.push(("Technical Details", Action::Technical(id.into())));
            if settings.search_technical.contains(id) {
                if let Some(date) = status["lastSyncAt"].as_str() {
                    notes.push(format!("Last indexed: {date}"));
                }
                if let Some(pending) = status["pending"].as_u64().filter(|count| *count > 0) {
                    notes.push(format!("Files waiting: {pending}"));
                }
            }
            let label =
                if status["mode"] == "paused" || has_work(f) || status["lastSyncAt"].is_null() {
                    "Stop"
                } else {
                    "Turn Off"
                };
            actions.push((label, Action::TurnOff(id.into())));
        }
        Some(FolderRow {
            id: id.into(),
            name,
            phase,
            progress: running_progress(phase, progress),
            details: expanded.then(|| detail(status)),
            notes,
            files,
            status_action,
            expanded: Some(expanded),
            actions,
        })
    })
}
fn buttons(
    id: &str,
    actions: Vec<(&'static str, Action)>,
    settings: &Settings,
    cx: &Context<Settings>,
) -> Div {
    let mut controls = row().flex_wrap();
    for (label, action) in actions {
        controls = controls.child(
            Button::new(SharedString::from(format!("{id}-{label}")))
                .compact()
                .label(label)
                .accessible()
                .disabled(settings.busy)
                .on_click(cx.listener(move |s, _, w, cx| action.apply(s, w, cx))),
        );
    }
    controls
}

fn details_button(
    ui: Ui,
    id: &str,
    expanded: bool,
    busy: bool,
    cx: &Context<Settings>,
) -> gpui::AnyElement {
    let label = if expanded { "Hide Details" } else { "Details" };
    let key = SharedString::from(format!("search-details-{id}"));
    let action = Action::Details(id.to_owned());
    let button = UiButton::new(ui, key.clone(), label)
        .size(ButtonSize::CompactLink)
        .variant(ButtonVariant::Link)
        .disabled(busy)
        .build();
    let description =
        Description::new(key, Role::Button, label).properties(|node| node.set_expanded(expanded));
    if busy {
        description
            .properties(|node| node.set_disabled())
            .wrap(button)
            .into_any_element()
    } else {
        description
            .press(
                button,
                cx.listener(move |s, _, w, cx| action.apply(s, w, cx)),
            )
            .inset_focus()
            .into_any_element()
    }
}

pub fn render(settings: &Settings, cx: &Context<Settings>) -> Div {
    let Some(enabled) = settings.data["enabled"].as_bool() else {
        return col().child("Reading Search Settings…");
    };
    let change = std::rc::Rc::new(cx.listener(move |s, _: &bool, _, cx| {
        s.change(
            move |host| {
                host.window_action(WindowAction::SetSmartSearchMaster { enabled: !enabled })
                    .map(|_| ())
            },
            cx,
        )
    }));
    let switch = Description::new("search-master", Role::Switch, "Smart Search")
        .properties(|node| {
            node.set_toggled(enabled.into());
            if settings.busy {
                node.set_disabled();
            }
        })
        .click({
            let change = change.clone();
            std::rc::Rc::new(move |_, w, cx| change(&!enabled, w, cx))
        })
        .wrap(crate::controls::toggle_switch(
            "smart-search-master",
            enabled,
            settings.busy,
            move |checked, w, cx| change(checked, w, cx),
        ));
    let ui = crate::appearance::ui();
    let card = settings_card()
        .border_0()
        .px(SPACE_14)
        .py(SPACE_10)
        .gap(SPACE_4)
        .child(
            row()
                .justify_between()
                .child(
                    ui.metrics
                        .text(div(), Text::Settings)
                        .line_height(SPACE_20)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Smart Search"),
                )
                .child(switch),
        )
        .child(note(if enabled {
            "Turning this off deletes this computer’s search indexes."
        } else {
            "Name and text search are available."
        }));
    let mut body = col().gap(SPACE_18).child(card);
    if enabled {
        if let Some(error) = settings.data["foldersError"].as_str() {
            body = body
                .child(
                    crate::semantics::Description::new(
                        "search-folders-error",
                        accesskit::Role::Alert,
                        error.to_owned(),
                    )
                    .properties(|node| node.set_live(accesskit::Live::Assertive))
                    .wrap(
                        note(error.to_owned())
                            .text_color(rgb(crate::appearance::theme::Color::DangerText)),
                    ),
                )
                .child(
                    row().child(
                        Button::new("retry-search-folders")
                            .design(ButtonSize::Settings)
                            .label("Try Again")
                            .accessible()
                            .disabled(settings.busy)
                            .on_click(cx.listener(|s, _, _, cx| s.load(Page::Search, false, cx))),
                    ),
                );
        }
        let actions = page_actions(settings);
        if folders(&settings.data).next().is_none() {
            return body.when(settings.data["foldersError"].is_null(), |body| {
                body.child(note(
                    "Turn on Smart Search in a Connected Folder’s Info tab.",
                ))
            });
        }
        if !actions.is_empty() {
            body = body.child(buttons("index-toolbar", actions, settings, cx));
        }
        for (index, folder) in folder_rows(settings).enumerate() {
            let label = folder.phase.label();
            let key = SharedString::from(folder.id.clone());
            let status = Description::new((key.clone(), 0), Role::Status, label)
                .properties(|node| node.set_live(accesskit::Live::Polite))
                .wrap(
                    ui.metrics
                        .text(div().flex_1().min_w_0(), Text::Compact)
                        .child(label),
                );
            let mut card = settings_card()
                .px(SPACE_24 + SPACE_2)
                .pt(SPACE_24)
                .pb(SPACE_24 + SPACE_2)
                .gap(SPACE_6)
                .child(
                    row()
                        .min_h(SPACE_30 * ui.metrics.text_scale.factor())
                        .gap(SPACE_8)
                        .child(
                            folder
                                .phase
                                .mark(SharedString::from(format!("settings-ring-{}", folder.id))),
                        )
                        .child(status)
                        .children(folder.status_action.map(|action| {
                            buttons(&format!("index-status-{index}"), vec![action], settings, cx)
                        }))
                        .children(folder.expanded.map(|expanded| {
                            details_button(ui, &folder.id, expanded, settings.busy, cx)
                        })),
                );
            if let Some(progress) = folder.progress {
                let text = progress_text(&progress);
                card = card.child(progress_bar(folder.id.clone(), label.into(), progress));
                if let Some(text) = text {
                    card = card.child(note(text));
                }
            }
            if let Some(details) = folder.details {
                card = card.child(semantics::text(
                    "search-folder-details",
                    details.clone(),
                    note(details),
                ));
            }
            for (line, text) in folder.notes.into_iter().enumerate() {
                card = card.child(semantics::text(
                    ("search-folder-note", line),
                    text.clone(),
                    note(text),
                ));
            }
            for (i, (path, reason, action)) in folder.files.into_iter().enumerate() {
                card = card.child(
                    row()
                        .justify_between()
                        .child(
                            Button::new(("index-file", index * INDEX_ATTENTION_PAGE_SIZE + i))
                                .compact()
                                .ghost()
                                .accessible_as(Role::Button, format!("{path} · {reason}"))
                                .label(path)
                                .on_click(cx.listener(move |s, _, w, cx| action.apply(s, w, cx))),
                        )
                        .child(note(reason)),
                );
            }
            if !folder.actions.is_empty() {
                card = card.child(buttons(
                    &format!("index-folder-{index}"),
                    folder.actions,
                    settings,
                    cx,
                ));
            }
            body = body.child(
                crate::views::column()
                    .pt(SPACE_12)
                    .child(
                        Description::new((key.clone(), 1), Role::Heading, folder.name.clone())
                            .wrap(
                                settings_heading(folder.name)
                                    .px(gpui::Pixels::ZERO)
                                    .min_h(gpui::Pixels::ZERO)
                                    .line_height(gpui::relative(1.3)),
                            ),
                    )
                    .child(Description::new((key, 2), Role::Region, "Smart Search").wrap(card)),
            );
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_progress_travels_across_the_track_while_known_progress_stays_at_its_fraction() {
        let mut progress = IndexProgress {
            phase: IndexPhase::ReadingFiles,
            done: 6,
            total: None,
            seconds_left: None,
        };
        assert_eq!(progress_fraction(&progress), None);
        let starting = running_progress(Phase::Running(IndexPhase::Checking), None).unwrap();
        assert_eq!(progress_fraction(&starting), None);
        assert_eq!(starting.phase, IndexPhase::Checking);
        assert!(running_progress(Phase::Battery, Some(progress.clone())).is_none());
        for (t, expected) in [
            (0., -0.3),
            (0.25, 0.025),
            (0.5, 0.35),
            (0.75, 0.675),
            (1., 1.),
        ] {
            assert!((progress_segment_start(t) - expected).abs() < 0.0001);
        }
        progress.total = Some(24);
        assert_eq!(progress_fraction(&progress), Some(0.25));
    }

    #[test]
    fn search_formats_progress_for_the_phase_that_can_use_it() {
        let mut progress = IndexProgress {
            phase: IndexPhase::ReadingFiles,
            done: 999,
            total: Some(1200),
            seconds_left: Some(85),
        };
        assert_eq!(progress_text(&progress).as_deref(), Some("999 of 1,200"));
        progress.phase = IndexPhase::ReadingChats;
        assert_eq!(progress_text(&progress), None);
        progress.phase = IndexPhase::Meaning;
        for (seconds, expected) in [
            (None, None),
            (Some(59), Some("Less Than a Minute Left")),
            (Some(60), Some("About a Minute Left")),
            (Some(61), Some("About 2 Minutes Left")),
        ] {
            progress.seconds_left = seconds;
            assert_eq!(progress_text(&progress).as_deref(), expected);
        }
    }
}
