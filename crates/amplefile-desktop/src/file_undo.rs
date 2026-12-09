//! Two bounded stacks belong to each file window and are shared by its tabs.
use super::*;
use serde_json::Value;
use std::collections::VecDeque;
#[derive(Clone)]
pub(super) struct Change {
    pub label: String,
    pub token: Option<Uuid>,
}
impl Change {
    pub fn from_result(v: &Value) -> Option<Self> {
        let inverse = &v["fileUndo"];
        if let Some(detail) = inverse["unavailable"].as_str() {
            return Some(Self {
                label: detail.into(),
                token: None,
            });
        }
        Some(Self {
            label: inverse["label"].as_str()?.into(),
            token: Some(Uuid::parse_str(inverse["token"].as_str()?).ok()?),
        })
    }
}
#[derive(Default)]
pub struct Stacks {
    undo: VecDeque<Change>,
    redo: VecDeque<Change>,
    pending: usize,
    reversing: bool,
}
fn push(stack: &mut VecDeque<Change>, change: Change) {
    if stack.len() == 50 {
        stack.pop_front();
    }
    stack.push_back(change);
}
impl Stacks {
    pub fn idle(&self) -> bool {
        self.pending == 0 && !self.reversing
    }

    pub fn begin(&mut self) -> bool {
        if self.reversing {
            return false;
        }
        self.pending += 1;
        true
    }
    pub fn finish(&mut self, v: Option<&Value>) {
        self.pending = self.pending.saturating_sub(1);
        if let Some(next) = v.and_then(Change::from_result) {
            self.redo.clear();
            push(&mut self.undo, next);
        }
    }
    pub fn external_restore(&mut self, result: Option<&Value>, consumed: Option<Uuid>, redo: bool) {
        self.pending = self.pending.saturating_sub(1);
        if let Some(next) = result.and_then(Change::from_result) {
            if result.is_some_and(|value| value["retry"] == true) {
                if let Some(token) = consumed
                    && let Some(previous) = self
                        .undo
                        .iter_mut()
                        .find(|change| change.token == Some(token))
                {
                    *previous = next;
                }
                return;
            }
            if redo {
                if let Some(token) = consumed {
                    self.undo.retain(|change| change.token != Some(token));
                }
                push(&mut self.redo, next);
            } else {
                self.redo.clear();
                push(&mut self.undo, next);
            }
        }
    }
    pub fn take(&mut self, redo: bool) -> Result<(Uuid, String), String> {
        if self.pending != 0 || self.reversing {
            return Err("A file operation is still running.".into());
        }
        let stack = if redo { &mut self.redo } else { &mut self.undo };
        let c = stack.pop_back().ok_or_else(|| {
            if redo {
                "Nothing to redo".to_string()
            } else {
                "Nothing to undo".to_string()
            }
        })?;
        let Some(token) = c.token else {
            return Err(c.label);
        };
        self.reversing = true;
        Ok((token, c.label))
    }
    pub fn reversed(&mut self, redo: bool, v: Option<&Value>) {
        self.reversing = false;
        if let Some((v, change)) = v.and_then(|v| Some((v, Change::from_result(v)?))) {
            let undo = if v["retry"] == true { !redo } else { redo };
            push(if undo { &mut self.undo } else { &mut self.redo }, change);
        }
    }
}
