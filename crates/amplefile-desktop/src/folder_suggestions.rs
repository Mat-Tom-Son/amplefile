use crate::{ConnectedFolder, FileManager, chat::PanelTab, preferences};
use amplefile_host::{FolderSuggestions, HostClient};
use gpui::{App, Context, Global, Window};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const FOLDER_SUGGESTIONS_FILE: &str = "native-window/folder-suggestions.json";
const MAX_AGE_MS: u64 = 24 * 60 * 60 * 1000;
const MAX_DISMISSED_PER_LOCATION: usize = 50;

#[derive(Clone, PartialEq, Eq)]
struct Location {
    folder: String,
    root: PathBuf,
    path: PathBuf,
}

impl Location {
    fn matches(&self, folder: &ConnectedFolder, path: &Path) -> bool {
        self.folder == folder.id && self.root == folder.root && self.path == path
    }

    fn key(&self) -> String {
        location_key(&self.folder, &self.path)
    }
}

fn location_key(folder_id: &str, relative: &Path) -> String {
    format!("{folder_id}::{}", relative.to_string_lossy())
}

fn normalize_prompt(label: &str) -> String {
    label.trim().trim_end_matches('.').to_lowercase()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct SavedLocationSuggestions {
    #[serde(default)]
    suggestions: Vec<String>,
    #[serde(default)]
    dismissed_prompts: Vec<String>,
    #[serde(default)]
    fingerprint: String,
    #[serde(default)]
    updated_at_ms: u64,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct SavedAutomationPrefs {
    #[serde(default)]
    hidden_templates: BTreeSet<String>,
    #[serde(default)]
    hide_generate_button: bool,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct PersistedSuggestions {
    #[serde(default)]
    locations: BTreeMap<String, SavedLocationSuggestions>,
    #[serde(default)]
    automations: BTreeMap<String, SavedAutomationPrefs>,
}

impl PersistedSuggestions {
    fn load(state: &Path) -> Self {
        preferences::read(&state.join(FOLDER_SUGGESTIONS_FILE))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save(&self, state: &Path) {
        let _ = preferences::write(&state.join(FOLDER_SUGGESTIONS_FILE), self);
    }

    fn visible_suggestions(&self, key: &str) -> Vec<String> {
        let Some(entry) = self.locations.get(key) else {
            return Vec::new();
        };
        filter_dismissed(&entry.suggestions, &entry.dismissed_prompts)
    }

    fn dismissed_for(&self, key: &str) -> Vec<String> {
        self.locations
            .get(key)
            .map(|entry| entry.dismissed_prompts.clone())
            .unwrap_or_default()
    }

    fn dismiss_prompt(&mut self, key: &str, label: &str) {
        let trimmed = label.trim();
        let norm = normalize_prompt(trimmed);
        if norm.is_empty() {
            return;
        }
        let entry = self.locations.entry(key.to_owned()).or_default();
        if !entry
            .dismissed_prompts
            .iter()
            .any(|existing| normalize_prompt(existing) == norm)
        {
            entry.dismissed_prompts.push(trimmed.to_owned());
            if entry.dismissed_prompts.len() > MAX_DISMISSED_PER_LOCATION {
                let overflow = entry.dismissed_prompts.len() - MAX_DISMISSED_PER_LOCATION;
                entry.dismissed_prompts.drain(..overflow);
            }
        }
        entry
            .suggestions
            .retain(|existing| normalize_prompt(existing) != norm);
    }

    fn record_suggestions(&mut self, key: &str, suggestions: Vec<String>, fingerprint: String) {
        let entry = self.locations.entry(key.to_owned()).or_default();
        entry.suggestions = filter_dismissed(&suggestions, &entry.dismissed_prompts);
        entry.fingerprint = fingerprint;
        entry.updated_at_ms = now_ms();
    }
}

fn filter_dismissed(items: &[String], dismissed: &[String]) -> Vec<String> {
    if dismissed.is_empty() {
        return items.to_vec();
    }
    let blocked: HashSet<String> = dismissed.iter().map(|s| normalize_prompt(s)).collect();
    items
        .iter()
        .filter(|s| !blocked.contains(&normalize_prompt(s)))
        .cloned()
        .collect()
}

#[derive(Default)]
struct CompletedSuggestions {
    recent: VecDeque<(Location, FolderSuggestions)>,
    loaded_state: Option<PathBuf>,
    persisted: PersistedSuggestions,
    model_epoch: u64,
    refreshed_epoch: BTreeMap<String, u64>,
}
impl Global for CompletedSuggestions {}

impl CompletedSuggestions {
    fn ensure_loaded(&mut self, state: &Path) {
        if self.loaded_state.as_deref() != Some(state) {
            self.persisted = PersistedSuggestions::load(state);
            self.loaded_state = Some(state.to_path_buf());
        }
    }

    fn get(&self, folder: &ConnectedFolder, path: &Path) -> Option<&FolderSuggestions> {
        self.recent
            .iter()
            .find(|(key, _)| key.matches(folder, path))
            .map(|(_, answer)| answer)
    }

    fn store(&mut self, location: Location, answer: FolderSuggestions) {
        self.recent.retain(|(key, _)| key != &location);
        self.recent.truncate(63);
        self.recent.push_front((location, answer));
    }
}

pub(super) fn model_settings_changed(cx: &mut App) {
    let store = cx.default_global::<CompletedSuggestions>();
    store.recent.clear();
    store.model_epoch = store.model_epoch.saturating_add(1);
}

pub(super) struct Reading {
    location: Location,
    fingerprint: String,
    cancel: Arc<AtomicBool>,
    answer: FolderSuggestions,
}
impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

fn fnv1a_update(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

impl FileManager {
    fn suggestion_scope(&self) -> Option<(&ConnectedFolder, &Path)> {
        let folder = self.nav.folder.as_ref()?;
        Some((folder, self.nav.path.strip_prefix(&folder.root).ok()?))
    }

    fn folder_context_fingerprint(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for entry in self.browser.entries.iter().take(64) {
            fnv1a_update(&mut hash, entry.name.as_bytes());
            fnv1a_update(&mut hash, &[0xff]);
            if let Some(size) = entry.size_bytes {
                fnv1a_update(&mut hash, &size.to_le_bytes());
            }
            if let Some(modified) = entry.modified
                && let Ok(dur) = modified.duration_since(UNIX_EPOCH)
            {
                fnv1a_update(&mut hash, &dur.as_secs().to_le_bytes());
            }
        }
        fnv1a_update(&mut hash, &(self.chat.chats.len() as u64).to_le_bytes());
        if let Some(first) = self.chat.chats.first() {
            fnv1a_update(&mut hash, first.id.as_bytes());
        }
        format!("{hash:016x}")
    }

    pub(super) fn completed_suggestions<'a>(&self, cx: &'a App) -> Option<&'a FolderSuggestions> {
        let (folder, relative) = self.suggestion_scope()?;
        cx.try_global::<CompletedSuggestions>()?
            .get(folder, relative)
    }

    pub(super) fn refresh_folder_suggestions(&mut self, cx: &mut Context<Self>) {
        let panel = &mut self.inspector.folder_panel;
        if self.agent
            || (self.chat.tab != PanelTab::Info && panel.suggestion_read.is_none())
            || std::mem::replace(&mut panel.suggestion_update_queued, true)
        {
            return;
        }
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |view, cx| {
                view.inspector.folder_panel.suggestion_update_queued = false;
                view.update_folder_suggestions(cx);
            });
        });
    }

    fn update_folder_suggestions(&mut self, cx: &mut Context<Self>) {
        let eligible = self.nav.front_tab
            && self.inspector.visible
            && self.nav.special.is_none()
            && self.chat.tab == PanelTab::Info
            && self.browser.selected.is_empty()
            && self.chat.refs.items.is_empty()
            && !self.chat.has_message
            && !self.search.has_query
            && self.chrome.tour.step.is_none();
        let Some((folder, relative)) = eligible.then(|| self.suggestion_scope()).flatten() else {
            self.inspector.folder_panel.suggestion_read = None;
            return;
        };
        let folder_id = folder.id.clone();
        let folder_root = folder.root.clone();
        let relative = relative.to_owned();
        let key = location_key(&folder_id, &relative);
        let fingerprint = self.folder_context_fingerprint();

        let (warm_suggestions, dismissed, needs_refresh, current_epoch) = {
            let store = cx.default_global::<CompletedSuggestions>();
            store.ensure_loaded(&self.state);
            let warm = store.persisted.visible_suggestions(&key);
            let dismissed = store.persisted.dismissed_for(&key);
            let saved = store.persisted.locations.get(&key);
            let stale_age =
                saved.is_none_or(|entry| now_ms().saturating_sub(entry.updated_at_ms) > MAX_AGE_MS);
            let changed_context = saved.is_none_or(|entry| entry.fingerprint != fingerprint);
            let epoch_stale = store.refreshed_epoch.get(&key).copied() != Some(store.model_epoch);
            let needs_refresh = warm.is_empty() || changed_context || stale_age || epoch_stale;
            (warm, dismissed, needs_refresh, store.model_epoch)
        };

        let same_reading = self
            .inspector
            .folder_panel
            .suggestion_read
            .as_ref()
            .is_some_and(|s| {
                s.location.folder == folder_id
                    && s.location.root == folder_root
                    && s.location.path == relative
                    && s.fingerprint == fingerprint
            });
        if same_reading {
            return;
        }

        let warm = !warm_suggestions.is_empty();
        let initial_answer = FolderSuggestions {
            suggestions: warm_suggestions,
            template_ids: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let location = Location {
            folder: folder_id.clone(),
            root: folder_root,
            path: relative.clone(),
        };
        self.inspector.folder_panel.suggestion_read = Some(Reading {
            location: location.clone(),
            fingerprint: fingerprint.clone(),
            cancel: cancel.clone(),
            answer: initial_answer,
        });
        if warm {
            cx.notify();
        }
        if !needs_refresh {
            return;
        }
        let state = self.state.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |manager, cx| {
            executor
                .timer(Duration::from_millis(if warm { 300 } else { 600 }))
                .await;
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let stop = cancel.clone();
            let state_bg = state.clone();
            let result = executor
                .spawn(async move {
                    HostClient::launch(&state_bg)?
                        .folder_suggestions(folder_id, relative, dismissed, &stop)
                })
                .await;
            let _ = manager.update(cx, |view, cx| {
                let matches = view
                    .inspector
                    .folder_panel
                    .suggestion_read
                    .as_ref()
                    .is_some_and(|read| Arc::ptr_eq(&cancel, &read.cancel));
                if !matches {
                    return;
                }
                match result {
                    Ok(answer) if !answer.suggestions.is_empty() => {
                        let filtered = {
                            let store = cx.default_global::<CompletedSuggestions>();
                            store.ensure_loaded(&view.state);
                            store.persisted.record_suggestions(
                                &key,
                                answer.suggestions.clone(),
                                fingerprint.clone(),
                            );
                            store.persisted.save(&view.state);
                            store.refreshed_epoch.insert(key.clone(), current_epoch);
                            let visible = store.persisted.visible_suggestions(&key);
                            let updated = FolderSuggestions {
                                suggestions: visible,
                                template_ids: answer.template_ids,
                            };
                            store.store(location.clone(), updated.clone());
                            updated
                        };
                        if let Some(read) = view.inspector.folder_panel.suggestion_read.as_mut()
                            && read.answer != filtered
                        {
                            read.answer = filtered;
                            cx.notify();
                        }
                    }
                    Ok(_) | Err(_) if !warm => {
                        view.inspector.folder_panel.suggestion_read = None;
                    }
                    Ok(_) | Err(_) => {}
                }
            });
        })
        .detach();
    }

    pub(super) fn dismiss_suggested_prompt(&mut self, label: String, cx: &mut Context<Self>) {
        let Some((folder, relative)) = self.suggestion_scope() else {
            return;
        };
        let key = location_key(&folder.id, relative);
        let remaining = {
            let store = cx.default_global::<CompletedSuggestions>();
            store.ensure_loaded(&self.state);
            store.persisted.dismiss_prompt(&key, &label);
            store.persisted.save(&self.state);
            store.persisted.visible_suggestions(&key)
        };
        if let Some(read) = self.inspector.folder_panel.suggestion_read.as_mut()
            && read.location.key() == key
        {
            read.answer.suggestions = remaining;
        }
        cx.notify();
    }

    pub(super) fn suggested_requests(&self, cx: &App) -> Vec<String> {
        let (count, first) = self.reference_summary();
        if count > 1 {
            return vec!["Summarize each".into(), "Put these in a folder".into()];
        }
        if let Some((_, folder)) = first {
            return if folder {
                vec!["What’s in here?".into(), "Organize this folder".into()]
            } else {
                vec!["Summarize".into(), "Suggest a name".into()]
            };
        }
        let dismissed = self
            .suggestion_scope()
            .and_then(|(folder, relative)| {
                let key = location_key(&folder.id, relative);
                cx.try_global::<CompletedSuggestions>()
                    .map(|store| store.persisted.dismissed_for(&key))
            })
            .unwrap_or_default();
        if self.browser.selected.is_empty()
            && let Some(read) = &self.inspector.folder_panel.suggestion_read
            && !read.answer.suggestions.is_empty()
        {
            let filtered = filter_dismissed(&read.answer.suggestions, &dismissed);
            if !filtered.is_empty() {
                return filtered;
            }
        }
        let defaults = vec!["What’s in here?".into(), "Organize this folder".into()];
        filter_dismissed(&defaults, &dismissed)
    }

    fn automation_prefs(&self, cx: &App) -> SavedAutomationPrefs {
        let Some(folder) = self.nav.folder.as_ref() else {
            return SavedAutomationPrefs::default();
        };
        cx.try_global::<CompletedSuggestions>()
            .and_then(|store| store.persisted.automations.get(&folder.id))
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn ensure_suggestion_prefs_loaded(&self, cx: &mut App) {
        cx.default_global::<CompletedSuggestions>()
            .ensure_loaded(&self.state);
    }

    pub(super) fn is_automation_hidden(&self, template_id: &str, cx: &App) -> bool {
        self.automation_prefs(cx)
            .hidden_templates
            .contains(template_id)
    }

    pub(super) fn has_hidden_automations(&self, cx: &App) -> bool {
        !self.automation_prefs(cx).hidden_templates.is_empty()
    }

    pub(super) fn hide_generate_automations(&self, cx: &App) -> bool {
        self.automation_prefs(cx).hide_generate_button
    }

    pub(super) fn toggle_automation_visibility(
        &mut self,
        template_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(folder_id) = self.nav.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        let store = cx.default_global::<CompletedSuggestions>();
        store.ensure_loaded(&self.state);
        let prefs = store.persisted.automations.entry(folder_id).or_default();
        if !prefs.hidden_templates.remove(&template_id) {
            prefs.hidden_templates.insert(template_id);
        }
        store.persisted.save(&self.state);
        cx.notify();
    }

    pub(super) fn hide_automation_template(&mut self, template_id: String, cx: &mut Context<Self>) {
        let Some(folder_id) = self.nav.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        let store = cx.default_global::<CompletedSuggestions>();
        store.ensure_loaded(&self.state);
        let prefs = store.persisted.automations.entry(folder_id).or_default();
        prefs.hidden_templates.insert(template_id);
        store.persisted.save(&self.state);
        cx.notify();
    }

    pub(super) fn restore_all_automations(&mut self, cx: &mut Context<Self>) {
        let Some(folder_id) = self.nav.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        let store = cx.default_global::<CompletedSuggestions>();
        store.ensure_loaded(&self.state);
        if let Some(prefs) = store.persisted.automations.get_mut(&folder_id) {
            prefs.hidden_templates.clear();
            store.persisted.save(&self.state);
        }
        cx.notify();
    }

    pub(super) fn toggle_generate_automations_button(&mut self, cx: &mut Context<Self>) {
        let Some(folder_id) = self.nav.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        let store = cx.default_global::<CompletedSuggestions>();
        store.ensure_loaded(&self.state);
        let prefs = store.persisted.automations.entry(folder_id).or_default();
        prefs.hide_generate_button = !prefs.hide_generate_button;
        store.persisted.save(&self.state);
        cx.notify();
    }

    pub(super) fn generate_automation_ideas(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.send_suggestion(
            "Look at the files in this folder and suggest 2 or 3 practical custom Automations I could set up here. Explain what each one would watch for and do, then ask which one I would like to create.".into(),
            w,
            cx,
        );
    }

    pub(super) fn suggested_automations(&self, cx: &App) -> Vec<&Value> {
        let rows = &self.inspector.folder_panel.templates;
        let hidden = self.automation_prefs(cx).hidden_templates;
        let mut shown: Vec<_> = rows.iter().filter(|t| t["existing"] == true).collect();
        shown.extend(rows.iter().filter(|row| {
            if row["existing"] == true {
                return false;
            }
            let template_id = row["templateId"].as_str().unwrap_or_default();
            !hidden.contains(template_id)
        }));
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_suggestions_filter_dismissed_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let key = location_key("folder-1", Path::new(""));
        let mut store = PersistedSuggestions::default();
        store.record_suggestions(
            &key,
            vec!["Sort installers".into(), "Review wallpapers".into()],
            "abc123".into(),
        );
        store.dismiss_prompt(&key, "Review wallpapers.");
        store
            .automations
            .entry("folder-1".into())
            .or_default()
            .hidden_templates
            .insert("weekly-tidy".into());
        store
            .automations
            .entry("folder-1".into())
            .or_default()
            .hide_generate_button = true;
        store.save(dir.path());

        let loaded = PersistedSuggestions::load(dir.path());
        assert_eq!(loaded.visible_suggestions(&key), vec!["Sort installers"]);
        assert_eq!(loaded.dismissed_for(&key), vec!["Review wallpapers."]);
        let prefs = loaded.automations.get("folder-1").unwrap();
        assert!(prefs.hidden_templates.contains("weekly-tidy"));
        assert!(prefs.hide_generate_button);
    }
}
