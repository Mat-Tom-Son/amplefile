//! Load and publish a folder snapshot for the current navigation revision.
use super::*;

impl FileManager {
    pub(crate) fn load(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.browser.close_menus();
        self.watch_folder(false, window, cx);
        #[cfg(not(target_os = "linux"))]
        drives::DriveInventory::refresh(cx);
        if self.nav.is_trash() {
            self.read_trash(window, cx);
            return;
        }
        if self.nav.special.is_some() {
            self.read_recent(window, cx);
            return;
        }
        self.nav.load_revision += 1;
        let ticket = self.nav.load_revision;
        let (path, state, hidden) = (
            self.nav.path.clone(),
            self.state.clone(),
            self.browser.hidden,
        );
        self.nav.loading = true;
        self.chrome.error = None;
        let watching = self.nav.watch.as_ref().map(|watch| watch.ready.clone());
        let measured_sizes = self.inspector.item_info.measured_folder_sizes();
        let read = cx.background_executor().spawn(async move {
            if let Some(watching) = watching {
                let _ = watching.recv().await;
            }
            let mut snapshot = FolderSnapshot::read(&path, &state, hidden)?;
            snapshot.view.sort.apply_with_sizes(
                &mut snapshot.entries,
                snapshot.view.descending,
                &measured_sizes,
            );
            let entries = file_list::Listing::folder(std::mem::take(&mut snapshot.entries));
            Ok::<_, std::io::Error>((snapshot, entries))
        });
        cx.spawn_in(window, async move |this, window| {
            let result = read.await;
            let _ = this.update_in(window, |this, window, cx| {
                if this.nav.load_revision != ticket {
                    return;
                }
                this.finish_location_load();
                this.nav.unavailable = result.is_err();
                match result {
                    Ok((snapshot, entries)) => {
                        let previous = this.nav.folder.as_ref().map(|f| &f.id);
                        if previous != snapshot.folder.as_ref().map(|f| &f.id) {
                            #[cfg(target_os = "linux")]
                            if this.nav.front_tab
                                && let Some(folder) = &snapshot.folder
                            {
                                application_menu::record_recent(folder, cx);
                            }
                            this.stash_draft(cx);
                            this.chat.reset(window, cx);
                        }
                        this.inspector.folder_panel.setup_offer = snapshot.setup_offer;
                        let old_label = this.nav.place_name();
                        this.nav.folder = snapshot.folder;
                        if this.nav.place_name() != old_label {
                            cx.emit(tabs::TabEvent::Navigated);
                        }
                        this.remember_connected_folder();
                        this.resolve_folder_title(window, cx);
                        this.read_smart_search(cx);
                        this.replace_folders(snapshot.folders, cx);
                        this.reveal_sidebar_parents(cx);
                        this.refresh_worker_registry(window, cx);
                        this.read_sidebar_chats(false, cx);
                        this.read_templates(false, cx);
                        this.refresh_worker_receipt(false, cx);

                        this.browser.icons.clear();
                        this.browser.entries = entries;
                        this.browser.mode = snapshot.view.mode;
                        this.browser.sort = snapshot.view.sort;
                        this.browser.descending = snapshot.view.descending;
                        this.chat.chats = snapshot.chats;
                        this.report_folder_warning(snapshot.warning, cx);
                        if this.nav.restoring.is_some() {
                            this.restore_tab(window, cx);
                        } else {
                            this.browser.reconcile_listing_selection();
                            this.refresh_item_info(cx);
                        }
                        if this.chat.return_to_history
                            && this.chat.tab == chat::PanelTab::Info
                            && this.nav.folder.is_some()
                        {
                            this.show_history(cx);
                        }
                        if let Some(item) = this.nav.reveal_on_load.take()
                            && let Some(index) = this.browser.entries.index(&item)
                        {
                            this.select(index, false, false, window, cx);
                            this.chrome.tour.focus_after_reveal(window);
                            cx.emit(tabs::TabEvent::Navigated);
                        }
                        if let Some((f, id)) = this.inspector.folder_panel.pending.take()
                            && this
                                .nav
                                .folder
                                .as_ref()
                                .is_some_and(|folder| folder.id == f)
                        {
                            this.open_chat(id, window, cx);
                        }
                        if let Some(folder) = &this.nav.folder
                            && this.chat.id.is_empty()
                        {
                            if let Some(saved) = this.chat.drafts.last_chat.get(&folder.id).cloned()
                            {
                                this.restore_chat(saved, window, cx);
                                if this.nav.front_tab {
                                    this.focus.focus(window);
                                }
                            } else {
                                this.restore_folder_composer(window, cx);
                            }
                        }
                        this.finish_worker_search(ticket, window, cx);
                    }
                    Err(error) => {
                        this.search.cancel_worker_search();
                        this.clear_folder_warning();
                        this.browser.entries.clear();
                        this.stash_draft(cx);
                        this.nav.folder = None;
                        this.resolve_folder_title(window, cx);
                        this.chat.reset(window, cx);
                        this.chrome.error = Some(error.to_string());
                    }
                }
                this.refresh_composer_hint(window, cx);
                this.advance_tour_for_location(window, cx);
                this.refresh_folder_suggestions(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
