use super::*;
use gpui_component::input::Paste;

impl FileManager {
    pub(super) fn capture_agent_paste(
        &mut self,
        _: &Paste,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.chat.input.read(cx).focus_handle(cx).is_focused(w)
            || !self.chat.input.read(cx).value().trim().is_empty()
        {
            return;
        }
        if let Some(link) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .and_then(|text| lone_link(&text))
        {
            cx.stop_propagation();
            self.stage_agent_references(vec![link], cx);
        }
    }

    pub(super) fn drop_agent_paths(
        &mut self,
        paths: &[PathBuf],
        links: &[String],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let references = paths
            .iter()
            .map(|path| {
                path.to_str().map(str::to_owned).ok_or_else(|| {
                    std::io::Error::other("This filename cannot be sent to the harness.")
                })
            })
            .collect::<std::io::Result<Vec<_>>>();
        match references {
            Ok(mut paths) => {
                let room = 1000usize.saturating_sub(paths.len());
                paths.extend(links.iter().filter_map(|link| lone_link(link)).take(room));
                if self.stage_agent_references(paths, cx) {
                    self.chat.input.update(cx, |input, cx| input.focus(w, cx));
                }
            }
            Err(error) => {
                self.chat.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    pub(super) fn drop_agent_text(&mut self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        let links = text.lines().filter_map(lone_link).take(1000).collect();
        if self.stage_agent_references(links, cx) {
            self.chat.input.update(cx, |input, cx| input.focus(w, cx));
        }
    }

    fn stage_agent_references(&mut self, references: Vec<String>, cx: &mut Context<Self>) -> bool {
        if self.agent_send_pending()
            || self.chat.id.is_empty()
            || self.chat.child.is_some()
            || references.is_empty()
        {
            return false;
        }
        self.check_agent_references(
            super::session::PendingReferences {
                id: Uuid::new_v4(),
                chat: self.chat.id.clone(),
                items: references,
            },
            cx,
        );
        true
    }

    pub(super) fn check_agent_references(
        &mut self,
        pending: super::session::PendingReferences,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.clone();
        let key = (SCOPE.to_owned(), pending.chat.clone());
        let id = pending.id;
        let items = pending.items.clone();
        self.chat.agent_state.pending_references.push(pending);
        self.update_agent_reference_checks();
        let read = cx
            .background_executor()
            .spawn(async move { amplefile_engine::agent_references(&state, &items) });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                view.chat
                    .agent_state
                    .pending_references
                    .retain(|pending| pending.id != id);
                if view.chat.id == key.1 && view.chat.child.is_none() {
                    view.update_agent_reference_checks();
                    match result {
                        Ok(references) => merge(&mut view.chat.refs.items, references),
                        Err(error) => view.chat.error = Some(error.to_string()),
                    }
                    view.schedule_draft_write(cx);
                    cx.notify();
                } else if let Ok(references) = result
                    && (view.chat.chats.iter().any(|chat| chat.id == key.1)
                        || view.chat.agent_state.new_chat.as_ref() == Some(&key.1))
                {
                    let draft = view
                        .chat
                        .drafts
                        .by_chat
                        .entry(key.clone())
                        .or_insert_with(|| {
                            crate::chat_drafts::read(&view.state, &key).unwrap_or_default()
                        });
                    merge(&mut draft.items, references);
                    let draft_added = !draft.items.is_empty()
                        && view.chat.agent_state.drafts_present.insert(key.1.clone());
                    if let Err(error) = crate::chat_drafts::write(&view.state, &key, Some(draft)) {
                        eprintln!("Could not save the AmpleFile Agent draft: {error}");
                    }
                    if draft_added {
                        view.invalidate_agent_history(cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
}

fn merge(items: &mut Vec<String>, references: Vec<amplefile_engine::Attachment>) {
    for reference in references {
        if items.len() == 1000 {
            break;
        }
        if !items.contains(&reference.target) {
            items.push(reference.target);
        }
    }
}

fn lone_link(text: &str) -> Option<String> {
    let text = text.trim();
    if text.chars().any(char::is_whitespace) || text.len() > 4096 {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::lone_link;

    #[test]
    fn lone_links_stage_without_capturing_pasted_instructions() {
        for (text, expected) in [
            (
                " https://example.com/a?x=1#h\n",
                Some("https://example.com/a?x=1#h"),
            ),
            ("http://localhost:3100", Some("http://localhost:3100")),
            ("Read https://example.com", None),
            ("https://example.com\nhttps://example.org", None),
            ("file:///home/mat/example.txt", None),
            ("www.example.com", None),
        ] {
            assert_eq!(lone_link(text).as_deref(), expected);
        }
    }
}
