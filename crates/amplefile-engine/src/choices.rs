//! The released machine-local file is shared with the model pickers. Unknown
//! harness IDs must round-trip, including choices for a disconnected folder.
use crate::{Engine, Harness, HarnessModels, ModelInfo, invalid, lock, store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io, os::unix::fs::DirBuilderExt, path::PathBuf};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ModelChoice {
    pub id: Harness,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedChoice {
    pub id: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}
impl SavedChoice {
    fn known(&self) -> Option<ModelChoice> {
        Some(ModelChoice {
            id: self.id.parse().ok()?,
            model: self.model.clone(),
            thinking: self.thinking.clone(),
        })
    }
    fn valid(&self) -> bool {
        !self.id.trim().is_empty()
            && !self.model.trim().is_empty()
            && self.thinking.as_ref().is_none_or(|s| !s.trim().is_empty())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelChoices {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<SavedChoice>,
    pub scopes: BTreeMap<String, SavedChoice>,
    pub chats: BTreeMap<String, SavedChoice>,
    pub reasoning: BTreeMap<String, SavedChoice>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}
fn chat_key(scope: &str, id: &str) -> String {
    let hash = format!(
        "{:x}",
        Sha256::digest(format!("model\n{scope}\n{id}").as_bytes())
    );
    format!(
        "{}-{}-5{}-8{}-{}",
        &hash[..8],
        &hash[8..12],
        &hash[13..16],
        &hash[17..20],
        &hash[20..32]
    )
}
fn find_model<'a>(catalog: &'a [HarnessModels], choice: &ModelChoice) -> Option<&'a ModelInfo> {
    catalog
        .iter()
        .filter(|p| p.ready() && p.status.harness == choice.id)
        .flat_map(|p| &p.models)
        .find(|m| m.id == choice.model || m.aliases.contains(&choice.model))
}
impl ModelChoices {
    fn own(&self, scope: Option<&str>, chat: Option<&str>) -> Option<&SavedChoice> {
        let scope = scope?;
        chat.and_then(|id| self.chats.get(&chat_key(scope, id)))
            .or_else(|| self.scopes.get(scope))
    }
    fn first(catalog: &[HarnessModels]) -> crate::EngineResult<ModelChoice> {
        catalog
            .iter()
            .find(|p| p.ready())
            .map(|p| ModelChoice {
                id: p.status.harness,
                model: p.models[0].id.clone(),
                thinking: None,
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotConnected,
                    "Connect an AI agent app with an available model in Settings.",
                )
            })
            .map_err(Into::into)
    }
    pub fn overrides(&self, scope: &str, chat: Option<&str>) -> bool {
        match chat {
            Some(chat) => self.chats.contains_key(&chat_key(scope, chat)),
            None => self.scopes.contains_key(scope),
        }
    }

    /// Info sends folder excerpts automatically. A missing or unavailable
    /// override must never redirect them to the default or another provider.
    pub fn suggestion_model(&self, scope: &str, catalog: &[HarnessModels]) -> Option<ModelChoice> {
        let mut choice = self
            .own(Some(scope), None)
            .or(self.default.as_ref())?
            .known()?;
        choice.model = find_model(catalog, &choice)?.id.clone();
        Some(choice)
    }

    pub fn resolve(
        &self,
        scope: Option<&str>,
        chat: Option<&str>,
        catalog: &[HarnessModels],
    ) -> crate::EngineResult<ModelChoice> {
        let local = self.own(scope, chat);
        let mut resolved = [local, self.default.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(SavedChoice::known)
            .find(|c| find_model(catalog, c).is_some())
            .map_or_else(|| Self::first(catalog), Ok)?;
        if let Some(pref) = scope
            .and_then(|s| self.reasoning.get(s))
            .and_then(SavedChoice::known)
            && resolved.id == pref.id
            && resolved.model == pref.model
        {
            resolved.thinking = pref.thinking
        }
        if let Some(level) = &resolved.thinking
            && !find_model(catalog, &resolved)
                .and_then(|m| m.reasoning.as_ref())
                .is_some_and(|r| r.levels.contains(level))
        {
            resolved.thinking = None;
        }
        // A saved, undated Claude ID may be an Electron compatibility alias
        // rather than a model the installed CLI can select directly.
        if resolved.id == Harness::ClaudeCode
            && resolved.model.starts_with("claude-")
            && let Some(model) = find_model(catalog, &resolved)
        {
            resolved.model.clone_from(&model.id);
        }
        Ok(resolved)
    }
    pub(crate) fn selected_thinking(
        &self,
        scope: Option<&str>,
        chat: &str,
        harness: Harness,
        model: Option<&str>,
    ) -> Option<String> {
        let model = model?;
        [
            scope.and_then(|s| self.reasoning.get(s)),
            self.own(scope, Some(chat)),
            self.default.as_ref(),
        ]
        .into_iter()
        .flatten()
        .find(|c| c.id == harness.id() && c.model == model)?
        .thinking
        .clone()
    }
}
pub(super) type ChatReasoningKey = (String, String, Harness, String);

impl Engine {
    fn choices_path(&self) -> PathBuf {
        self.inner.store.base.join("engine/harness-choices.json")
    }
    pub fn saved_models(&self) -> crate::EngineResult<ModelChoices> {
        let path = self.choices_path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                serde_json::to_vec(&json!({"version":1,"scopes":{},"reasoning":{},"chats":{}}))?
            }
            Err(e) => return Err(e.into()),
        };
        let parsed = serde_json::from_slice::<ModelChoices>(&bytes);
        match parsed {
            Ok(file)
                if file.version == 1
                    && file
                        .scopes
                        .values()
                        .chain(file.reasoning.values())
                        .chain(file.chats.values())
                        .chain(file.default.iter())
                        .all(SavedChoice::valid) =>
            {
                Ok(file)
            }
            _ => Err(crate::EngineError::with_kind(
                io::ErrorKind::InvalidData,
                format!(
                    "Check or restore the saved model choices at {}.",
                    path.display()
                ),
            )),
        }
    }
    fn write_models(&self, file: &ModelChoices) -> crate::EngineResult<()> {
        let path = self.choices_path();
        fs::DirBuilder::new().recursive(true).mode(0o700).create(
            path.parent()
                .ok_or_else(|| invalid("Missing model choices folder."))?,
        )?;
        let mut data = serde_json::to_vec_pretty(file)?;
        data.push(b'\n');
        store::atomic(&path, &data).map_err(Into::into)
    }
    /// Stored composer selection. Vendor readiness is checked when a turn starts.
    pub fn saved_model(
        &self,
        scope: Option<&str>,
        chat: Option<&str>,
    ) -> crate::EngineResult<Option<ModelChoice>> {
        let file = self.saved_models()?;
        let choice = [file.own(scope, chat), file.default.as_ref()]
            .into_iter()
            .flatten()
            .find_map(SavedChoice::known);
        Ok(choice.map(|mut c| {
            if let Some(preference) = scope
                .and_then(|s| file.reasoning.get(s))
                .and_then(SavedChoice::known)
                && c.id == preference.id
                && c.model == preference.model
            {
                c.thinking = preference.thinking;
            }
            c
        }))
    }
    pub fn resolve_model(
        &self,
        scope: Option<&str>,
        chat_id: Option<&str>,
    ) -> crate::EngineResult<ModelChoice> {
        let catalog = self.model_catalog(false);
        let mut choice = self.saved_models()?.resolve(scope, chat_id, &catalog)?;
        if let Some(level) = chat_id
            .and_then(|chat| self.session_reasoning(scope, chat, choice.id, Some(&choice.model)))
            && find_model(&catalog, &choice)
                .and_then(|m| m.reasoning.as_ref())
                .is_some_and(|r| r.levels.contains(&level))
        {
            choice.thinking = Some(level);
        }
        Ok(choice)
    }
    pub(super) fn session_reasoning(
        &self,
        scope: Option<&str>,
        chat: &str,
        harness: Harness,
        model: Option<&str>,
    ) -> Option<String> {
        lock(&self.inner.chat_reasoning)
            .get(&(scope?.into(), chat.into(), harness, model?.into()))
            .cloned()
    }
    pub fn choose_model(
        &self,
        scope: Option<&str>,
        chat_id: Option<&str>,
        choice: Option<ModelChoice>,
    ) -> crate::EngineResult<()> {
        if scope.is_some_and(str::is_empty)
            || chat_id.is_some_and(|s| !amplefile_core::valid_chat_id(s))
            || (chat_id.is_some() && scope.is_none())
        {
            return Err(
                invalid("Choose a Connected Folder or the AmpleFile Agent for this Chat.").into(),
            );
        }
        let catalog = if choice.is_some() {
            self.model_catalog(false)
        } else {
            vec![]
        };
        if let Some(c) = &choice {
            let m = find_model(&catalog, c).ok_or_else(|| {
                invalid(format!(
                    "{} does not currently offer the model {}.",
                    c.id.label(),
                    c.model
                ))
            })?;
            if let Some(level) = &c.thinking
                && !m
                    .reasoning
                    .as_ref()
                    .is_some_and(|r| r.levels.contains(level))
            {
                return Err(
                    invalid("This model does not offer the selected reasoning level.").into(),
                );
            }
        }
        let _write = lock(&self.inner.choice_writer);
        let mut file = self.saved_models()?;
        let choice = choice
            .map(|c| serde_json::from_value::<SavedChoice>(serde_json::to_value(c)?))
            .transpose()?;
        match (scope, chat_id) {
            (Some(scope), id) => {
                if id.is_none() && file.default.is_none() && choice.is_some() {
                    file.default = Some(serde_json::from_value(serde_json::to_value(
                        ModelChoices::first(&catalog)?,
                    )?)?);
                }
                let (group, key) = match id {
                    Some(id) => (&mut file.chats, chat_key(scope, id)),
                    None => (&mut file.scopes, scope.to_owned()),
                };
                if let Some(c) = choice {
                    group.insert(key, c);
                } else {
                    group.remove(&key);
                }
            }
            (None, None) => {
                file.default = Some(
                    choice.ok_or_else(|| invalid("Choose a harness and model for the default."))?,
                )
            }
            (None, Some(_)) => unreachable!(),
        }
        self.write_models(&file)
    }
    pub fn set_thinking(&self, scope: &str, level: &str) -> crate::EngineResult<ModelChoice> {
        self.set_reasoning(scope, None, None, level)
    }
    /// A folder preference survives restart. A Chat override belongs to this Engine
    /// session and to the exact model used in that Chat.
    pub fn set_reasoning(
        &self,
        scope: &str,
        chat: Option<&str>,
        expected: Option<&ModelChoice>,
        level: &str,
    ) -> crate::EngineResult<ModelChoice> {
        if scope.is_empty() || chat.is_some_and(|id| !amplefile_core::valid_chat_id(id)) {
            return Err(invalid("Choose where this reasoning level applies.").into());
        }
        let catalog = self.model_catalog(false);
        let _write = lock(&self.inner.choice_writer);
        let mut file = self.saved_models()?;
        let mut choice = file.resolve(Some(scope), chat, &catalog)?;
        if expected.is_some_and(|c| c.id != choice.id || c.model != choice.model) {
            return Err(invalid("The model changed. Choose the reasoning level again.").into());
        }
        if !find_model(&catalog, &choice)
            .and_then(|m| m.reasoning.as_ref())
            .is_some_and(|r| r.levels.iter().any(|s| s == level))
        {
            return Err(invalid("This model does not offer the selected reasoning level.").into());
        }
        choice.thinking = Some(level.into());
        if let Some(id) = chat {
            lock(&self.inner.chat_reasoning).insert(
                (scope.into(), id.into(), choice.id, choice.model.clone()),
                level.into(),
            );
            return Ok(choice);
        }
        file.reasoning.insert(
            scope.into(),
            serde_json::from_value(serde_json::to_value(&choice)?)?,
        );
        self.write_models(&file)?;
        Ok(choice)
    }
}

#[test]
fn suggestions_require_a_ready_saved_model_even_when_other_models_are_available() {
    use crate::{HarnessReadiness, HarnessStatus};
    let catalog = [HarnessModels {
        status: HarnessStatus {
            harness: Harness::Codex,
            readiness: HarnessReadiness::Connected,
            detail: None,
        },
        models: vec![ModelInfo {
            id: "fast".into(),
            name: "Fast".into(),
            aliases: vec!["quick".into()],
            group: None,
            sees_images: None,
            reasoning: None,
            context_window: None,
        }],
    }];
    let mut choices: ModelChoices = serde_json::from_value(json!({
        "version": 1, "chats": {}, "reasoning": {},
        "scopes": {
            "unknown": {"id":"unknown", "model":"fast"},
            "unavailable": {"id":"pi", "model":"fixture/small"},
            "missing": {"id":"codex", "model":"retired"}
        }
    }))
    .unwrap();
    assert_eq!(choices.suggestion_model("other", &catalog), None);
    choices.default = Some(serde_json::from_value(json!({"id":"codex","model":"quick"})).unwrap());
    assert_eq!(
        choices.suggestion_model("other", &catalog).unwrap().model,
        "fast"
    );
    for scope in ["unknown", "unavailable", "missing"] {
        assert_eq!(choices.suggestion_model(scope, &catalog), None);
    }
}
