use crate::{ConnectedFolder, FileManager, chat::PanelTab, preferences};
use amplefile_host::{FolderSuggestions, HostClient};
use gpui::{App, Context, Global, Window};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};

const FOLDER_SUGGESTIONS_FILE: &str = "native-window/folder-suggestions.json";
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
}

fn location_key(folder_id: &str, relative: &Path) -> String {
    format!("{folder_id}::{}", relative.to_string_lossy())
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn prompt_id(label: &str) -> String {
    digest(&label.trim().trim_end_matches('.').to_lowercase())
}

fn remember_dismissal(items: &mut VecDeque<String>, item: String) {
    if !items.contains(&item) {
        items.push_back(item);
        if items.len() > MAX_DISMISSED_PER_LOCATION {
            items.pop_front();
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyLocation {
    #[serde(default)]
    dismissed_prompts: Vec<String>,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct SavedAutomationPrefs {
    #[serde(default)]
    hidden_templates: BTreeSet<String>,
    #[serde(default)]
    hide_generate_button: bool,
    #[serde(default)]
    shown_templates: BTreeSet<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuggestionPreferences {
    // Older profiles mixed generated text with user preferences. Read only
    // dismissals and rewrite the file even if the folder is no longer connected.
    #[serde(default, skip_serializing)]
    locations: Option<BTreeMap<String, LegacyLocation>>,
    #[serde(default)]
    dismissed_ids: BTreeMap<String, VecDeque<String>>,
    #[serde(default)]
    automations: BTreeMap<String, SavedAutomationPrefs>,
}

impl SuggestionPreferences {
    fn load(state: &Path) -> Self {
        // Old files accumulated answers without a size limit. Stream past them
        // so even a file larger than the usual preferences limit is migrated.
        let mut prefs: Self = match std::fs::File::open(state.join(FOLDER_SUGGESTIONS_FILE))
            .and_then(|file| Ok(serde_json::from_reader(std::io::BufReader::new(file))?))
        {
            Ok(prefs) => prefs,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                eprintln!("Could not read suggestion preferences: {err}");
                return Self::default();
            }
        };
        if let Some(locations) = prefs.locations.take() {
            for (key, location) in locations {
                for label in location.dismissed_prompts {
                    prefs.dismiss_prompt(&key, &label);
                }
            }
            prefs.save(state);
        }
        prefs
    }

    fn save(&self, state: &Path) {
        if let Err(err) = preferences::write(&state.join(FOLDER_SUGGESTIONS_FILE), self) {
            eprintln!("Could not save suggestion preferences: {err}");
        }
    }

    fn dismissed(&self, key: &str, label: &str) -> bool {
        self.dismissed_ids
            .get(&digest(key))
            .is_some_and(|ids| ids.contains(&prompt_id(label)))
    }

    fn dismiss_prompt(&mut self, key: &str, label: &str) {
        let ids = self.dismissed_ids.entry(digest(key)).or_default();
        remember_dismissal(ids, prompt_id(label));
    }
}

#[derive(Default)]
struct CompletedSuggestions {
    recent: VecDeque<(Location, FolderSuggestions)>,
    // Only this session's dismissals can guide the next generation. Older
    // dismissals are filtered locally by their hashes.
    dismissed: BTreeMap<String, VecDeque<String>>,
    persisted: SuggestionPreferences,
}
impl Global for CompletedSuggestions {}

impl CompletedSuggestions {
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

pub(super) fn initialize(state: &Path, cx: &mut App) {
    cx.set_global(CompletedSuggestions {
        persisted: SuggestionPreferences::load(state),
        ..Default::default()
    });
}

pub(super) fn model_settings_changed(cx: &mut App) {
    let store = cx.default_global::<CompletedSuggestions>();
    store.recent.clear();
    store.dismissed.clear();
}

pub(super) struct Reading {
    location: Location,
    fingerprint: String,
    cancel: Arc<AtomicBool>,
}
impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

fn draft_is_empty(text: &str, has_references: bool, checking: usize) -> bool {
    text.is_empty() && !has_references && checking == 0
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

    fn completed_suggestions<'a>(&self, cx: &'a App) -> Option<&'a FolderSuggestions> {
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

        let warm = self.completed_suggestions(cx).is_some();
        let dismissed = cx
            .try_global::<CompletedSuggestions>()
            .and_then(|store| store.dismissed.get(&key))
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let location = Location {
            folder: folder_id.clone(),
            root: folder_root,
            path: relative.clone(),
        };
        self.inspector.folder_panel.suggestion_read = Some(Reading {
            location: location.clone(),
            fingerprint,
            cancel: cancel.clone(),
        });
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
                let store = cx.default_global::<CompletedSuggestions>();
                let answer = result.unwrap_or_default();
                if answer == FolderSuggestions::default() {
                    store.recent.retain(|(key, _)| key != &location);
                    view.inspector.folder_panel.suggestion_read = None;
                } else {
                    store.store(location, answer);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn dismiss_suggested_prompt(&mut self, label: String, cx: &mut Context<Self>) {
        let Some((folder, relative)) = self.suggestion_scope() else {
            return;
        };
        let key = location_key(&folder.id, relative);
        let store = cx.default_global::<CompletedSuggestions>();
        store.persisted.dismiss_prompt(&key, &label);
        remember_dismissal(store.dismissed.entry(key).or_default(), label);
        store.persisted.save(&self.state);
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
        let defaults = vec!["What’s in here?".into(), "Organize this folder".into()];
        let Some((folder, relative)) = self.suggestion_scope() else {
            return defaults;
        };
        let Some(store) = cx.try_global::<CompletedSuggestions>() else {
            return defaults;
        };
        let key = location_key(&folder.id, relative);
        let visible = |label: &String| !store.persisted.dismissed(&key, label);
        if self.browser.selected.is_empty()
            && let Some(answer) = store.get(folder, relative)
        {
            let filtered: Vec<_> = answer
                .suggestions
                .iter()
                .filter(|s| visible(s))
                .cloned()
                .collect();
            if !filtered.is_empty() {
                return filtered;
            }
        }
        defaults.into_iter().filter(visible).collect()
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

    pub(super) fn hide_generate_automations(&self, cx: &App) -> bool {
        self.automation_prefs(cx).hide_generate_button
    }

    pub(super) fn set_automation_visibility(
        &mut self,
        template_id: String,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.nav.folder.as_ref() else {
            return;
        };
        let store = cx.default_global::<CompletedSuggestions>();
        let prefs = store
            .persisted
            .automations
            .entry(folder.id.clone())
            .or_default();
        prefs.set_visible(template_id, visible);
        store.persisted.save(&self.state);
        cx.notify();
    }

    pub(super) fn restore_all_automations(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.nav.folder.as_ref() else {
            return;
        };
        let store = cx.default_global::<CompletedSuggestions>();
        let prefs = store
            .persisted
            .automations
            .entry(folder.id.clone())
            .or_default();
        prefs.hidden_templates.clear();
        prefs.shown_templates.extend(
            self.inspector
                .folder_panel
                .templates
                .iter()
                .filter(|row| row["existing"] != true)
                .filter_map(|row| row["templateId"].as_str().map(str::to_owned)),
        );
        store.persisted.save(&self.state);
        cx.notify();
    }

    pub(super) fn toggle_generate_automations_button(&mut self, cx: &mut Context<Self>) {
        let Some(folder_id) = self.nav.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        let store = cx.default_global::<CompletedSuggestions>();
        let prefs = store.persisted.automations.entry(folder_id).or_default();
        prefs.hide_generate_button = !prefs.hide_generate_button;
        store.persisted.save(&self.state);
        cx.notify();
    }

    pub(super) fn can_generate_automation_ideas(&self, cx: &App) -> bool {
        self.chat.tab == PanelTab::Info
            && !self.chat.busy
            && self.chat.running().is_none()
            && draft_is_empty(
                &self.chat.input.read(cx).value(),
                self.has_references(),
                self.chat.refs.checking,
            )
    }

    pub(super) fn generate_automation_ideas(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_generate_automation_ideas(cx) {
            return;
        }
        self.send_suggestion(
            "Look at the files in this folder and suggest 2 or 3 practical custom Automations I could set up here. Explain what each one would watch for and do, then ask which one I would like to create.".into(),
            w,
            cx,
        );
    }

    pub(super) fn suggested_automations(&self, cx: &App) -> Vec<&Value> {
        let ids = self
            .completed_suggestions(cx)
            .and_then(|a| a.template_ids.as_deref());
        self.automation_prefs(cx)
            .visible_rows(&self.inspector.folder_panel.templates, ids)
    }
}

impl SavedAutomationPrefs {
    fn set_visible(&mut self, template_id: String, visible: bool) {
        if visible {
            self.hidden_templates.remove(&template_id);
            self.shown_templates.insert(template_id);
        } else {
            self.shown_templates.remove(&template_id);
            self.hidden_templates.insert(template_id);
        }
    }

    fn visible_rows<'a>(&self, rows: &'a [Value], ids: Option<&[String]>) -> Vec<&'a Value> {
        let mut shown: Vec<_> = rows.iter().filter(|row| row["existing"] == true).collect();
        let available = rows.iter().filter(|row| {
            row["existing"] != true
                && row["templateId"]
                    .as_str()
                    .is_some_and(|id| !self.hidden_templates.contains(id))
        });
        if let Some(ids) = ids {
            // The host has already validated and deduplicated the ranked IDs.
            for id in ids {
                if let Some(row) = available.clone().find(|row| row["templateId"] == *id) {
                    shown.push(row);
                }
            }
            shown.extend(available.filter(|row| {
                row["templateId"].as_str().is_some_and(|id| {
                    self.shown_templates.contains(id) && !ids.iter().any(|ranked| ranked == id)
                })
            }));
        } else {
            shown.extend(available);
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn generate_ideas_requires_an_empty_draft_and_no_pending_attachments() {
        assert!(draft_is_empty("", false, 0));
        assert!(!draft_is_empty("my unsent draft", false, 0));
        assert!(!draft_is_empty("  ", false, 0));
        assert!(!draft_is_empty("", true, 0));
        assert!(!draft_is_empty("", false, 1));
    }

    #[test]
    fn startup_strips_legacy_answers_and_keeps_preferences_without_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FOLDER_SUGGESTIONS_FILE);
        preferences::write(
            &path,
            &json!({
                "locations": {
                    "disconnected::Private": {
                        "suggestions": ["Read private notes"],
                        "dismissedPrompts": ["Plan a trip."],
                        "fingerprint": "abc"
                    },
                    "other::": {"suggestions": ["x".repeat(1_048_576)]}
                },
                "automations": {"disconnected": {
                    "hiddenTemplates": ["weekly-tidy"], "hideGenerateButton": true
                }}
            }),
        )
        .unwrap();
        let mut prefs = SuggestionPreferences::load(dir.path());
        let key = "disconnected::Private";
        let migrated: Value = preferences::read(&path).unwrap().unwrap();
        assert!(migrated.get("locations").is_none());
        assert!(prefs.dismissed(key, "plan a trip"));
        assert!(!prefs.dismissed("other::", "Plan a trip."));
        prefs.dismiss_prompt(key, "Review notes");
        prefs.save(dir.path());
        let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
        for private in ["private", "plan a trip", "review notes"] {
            assert!(!text.contains(private));
        }
        let restored = SuggestionPreferences::load(dir.path());
        assert!(restored.dismissed(key, "Review notes"));
        assert!(restored.dismissed(key, "PLAN A TRIP"));
        let options = &restored.automations["disconnected"];
        assert!(options.hidden_templates.contains("weekly-tidy"));
        assert!(options.hide_generate_button);
    }

    #[test]
    fn existing_automations_precede_ranked_templates_and_manual_choices_win() {
        let rows = [
            json!({"templateId":"a","existing":false}),
            json!({"templateId":"b","existing":false}),
            json!({"templateId":"c","existing":false}),
            json!({"templateId":"old","existing":true}),
        ];
        let mut prefs = SavedAutomationPrefs::default();
        let ranked = ["b".to_owned(), "old".to_owned(), "a".to_owned()];
        assert_eq!(
            prefs.visible_rows(&rows, Some(&ranked)),
            [&rows[3], &rows[1], &rows[0]]
        );
        assert_eq!(prefs.visible_rows(&rows, Some(&[])), [&rows[3]]);
        assert_eq!(
            prefs.visible_rows(&rows, None),
            [&rows[3], &rows[0], &rows[1], &rows[2]]
        );
        prefs.set_visible("b".into(), false);
        prefs.set_visible("c".into(), true);
        assert_eq!(
            prefs.visible_rows(&rows, Some(&ranked)),
            [&rows[3], &rows[0], &rows[2]]
        );
        assert_eq!(prefs.visible_rows(&rows, Some(&[])), [&rows[3], &rows[2]]);
        assert_eq!(
            prefs.visible_rows(&rows, None),
            [&rows[3], &rows[0], &rows[2]]
        );
    }
}
