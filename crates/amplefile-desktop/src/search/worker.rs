//! Send an Ask Worker search to its pinned Connected Folder.
use super::*;

impl FileManager {
    pub(super) fn worker_for_search(&self) -> Option<&ConnectedFolder> {
        if self.nav.special.is_some() {
            return None;
        }
        self.nav.folder.as_ref().or_else(|| {
            if self.search.scope != Scope::AllConnectedFolders {
                return None;
            }
            let active = self.nav.active_connected_folder.borrow();
            self.sidebar
                .folders
                .iter()
                .find(|folder| Some(&folder.id) == active.as_ref())
                .or_else(|| self.sidebar.folders.first())
        })
    }

    pub(super) fn ask_to_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.input.read(cx).value();
        let query = query.trim();
        if query.is_empty() {
            return;
        }
        let Some(folder) = self.worker_for_search() else {
            return;
        };
        let folder_id = folder.id.clone();
        let root = folder.root.clone();
        let context = if self.search.scope == Scope::AllConnectedFolders {
            "here".into()
        } else {
            self.nav
                .path
                .strip_prefix(&folder.root)
                .ok()
                .filter(|path| !path.as_os_str().is_empty())
                .map_or_else(|| "here".into(), |path| format!("in {}", path.display()))
        };
        let mut prompt = format!(
            "Find this for me: “{query}”. Look through the files {context} (names and contents, including subfolders) and tell me which files match, with their paths."
        );
        if self.search.scope == Scope::AllConnectedFolders {
            prompt.push_str(" If it might be in another Connected Folder, say which.");
        }
        self.end_search(w, cx);
        if self
            .nav
            .folder
            .as_ref()
            .is_some_and(|folder| folder.id == folder_id)
        {
            self.start_worker_search(prompt, w, cx);
        } else {
            if self.nav.path == root && self.nav.special.is_none() {
                if !self.nav.loading {
                    self.load(w, cx);
                }
            } else {
                self.go(root, w, cx);
            }
            self.search.pending_worker_search = Some(PendingWorkerSearch {
                revision: self.nav.load_revision,
                folder: folder_id,
                prompt,
            });
        }
    }

    pub(crate) fn finish_worker_search(
        &mut self,
        revision: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pending) = self.search.pending_worker_search.take()
            && let Some(prompt) = pending.into_prompt(
                revision,
                self.nav.folder.as_ref().map(|folder| folder.id.as_str()),
                self.nav.front_tab,
            )
        {
            self.start_worker_search(prompt, w, cx);
        }
    }

    fn start_worker_search(&mut self, prompt: String, w: &mut Window, cx: &mut Context<Self>) {
        self.stash_draft(cx);
        self.chat.clear_conversation(w, cx);
        self.chat.id = format!("conversation-{}", Uuid::new_v4());
        self.inspector.visible = true;
        self.enter_chat(w, cx);
        self.send_suggestion(prompt, w, cx);
    }
}
