use super::*;
use amplefile_engine::{HarnessModels, ModelChoice};
use amplefile_host::HostClient;
use gpui_component::input::{InputEvent, InputState};

pub struct ModelPicker {
    pub open: bool,
    pub loading: bool,
    pub worker_scope: bool,
    pub catalog: Vec<HarnessModels>,
    pub selected: Option<ModelChoice>,
    pub saved_key: Option<(String, String)>,
    pub filter: Entity<InputState>,
    pub error: Option<String>,
}
impl ModelPicker {
    pub fn new(window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search Models"));
        cx.subscribe_in(&filter, window, |_, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        Self {
            open: false,
            loading: false,
            worker_scope: false,
            catalog: vec![],
            selected: None,
            saved_key: None,
            filter,
            error: None,
        }
    }
    pub fn reset(&mut self) {
        self.open = false;
        self.loading = false;
        self.selected = None;
        self.saved_key = None;
        self.error = None;
        self.worker_scope = false;
    }
}
impl FileManager {
    pub fn read_saved_model(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        let key = (scope, self.chat.id.clone());
        if !force && self.chat.models.saved_key.as_ref() == Some(&key) {
            return;
        }
        self.chat.models.saved_key = Some(key.clone());
        let state = self.state.clone();
        let (scope, chat) = key.clone();
        let read = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.saved_model(Some(&scope), Some(&chat))
        });
        cx.spawn(async move |this, cx| {
            if let Ok(choice) = read.await {
                let _ = this.update(cx, |this, cx| {
                    if this.chat.models.saved_key.as_ref() == Some(&key) {
                        this.chat.models.selected = choice;
                        cx.notify()
                    }
                });
            }
        })
        .detach();
    }

    pub fn show_models(&mut self, refresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        if self.chat.models.open && !refresh {
            self.chat.models.open = false;
            cx.notify();
            return;
        }
        self.chat.models.open = true;
        self.chat.models.loading = true;
        self.chat.models.error = None;
        self.chat.models.filter.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx)
        });
        let chat = self.chat.id.clone();
        let state = self.state.clone();
        let generation = self.chat.generation;
        let work = cx.background_executor().spawn(async move {
            let client = HostClient::launch(&state)?;
            Ok::<_, std::io::Error>((
                client.model_catalog(refresh)?,
                client.resolve_model(Some(&scope), Some(&chat)),
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat.generation != generation {
                    return;
                }
                let picker = &mut this.chat.models;
                picker.loading = false;
                match result {
                    Ok((catalog, selected)) => {
                        picker.catalog = catalog;
                        match selected {
                            Ok(c) => picker.selected = Some(c),
                            Err(e) => picker.error = Some(e.to_string()),
                        }
                    }
                    Err(e) => picker.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub fn choose_model(&mut self, choice: ModelChoice, cx: &mut Context<Self>) {
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        if self.chat.models.loading {
            return;
        }
        let generation = self.chat.generation;
        let state = self.state.clone();
        let current = self.chat.id.clone();
        let chat = (!self.chat.models.worker_scope).then(|| current.clone());
        self.chat.models.loading = true;
        let work = cx.background_executor().spawn(async move {
            let client = HostClient::launch(&state)?;
            client.choose_model(Some(&scope), chat.as_deref(), Some(choice.clone()))?;
            client.resolve_model(Some(&scope), Some(&current))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat.generation != generation {
                    return;
                }
                let picker = &mut this.chat.models;
                picker.loading = false;
                match result {
                    Ok(choice) => {
                        picker.selected = Some(choice);
                        picker.open = false;
                        picker.error = None
                    }
                    Err(e) => picker.error = Some(e.to_string()),
                };
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
