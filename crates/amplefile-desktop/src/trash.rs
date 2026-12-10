//! The system Trash is a location in a file tab. Its selection holds opaque
//! Trash IDs, so a file command can never act on a discarded item's old path.
use super::*;
use amplefile_host::{HostClient, WindowAction};
use amplefile_platform::system_trash::{Listing, PurgeResult, TrashItem};
use gpui::{Global, Task};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, io};

actions!(system_trash, [OpenTrashTab, DeleteFromTrash]);
#[derive(Default)]
struct TrashChanged;
impl Global for TrashChanged {}

pub fn observe(window: &Window, cx: &mut Context<FileManager>) {
    cx.default_global::<TrashChanged>();
    cx.observe_global_in::<TrashChanged>(window, |v, w, cx| {
        if v.nav.is_trash() && v.nav.front_tab {
            v.read_trash(w, cx);
        }
    })
    .detach();
}
pub fn changed(cx: &mut App) {
    cx.set_global(TrashChanged);
}

#[derive(Copy, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Column {
    Name,
    Location,
    #[default]
    Deleted,
    Size,
}
impl Column {
    pub const ALL: [Self; 4] = [Self::Name, Self::Location, Self::Deleted, Self::Size];
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Location => "Original Location",
            Self::Deleted => "Date Deleted",
            Self::Size => "Size",
        }
    }
    fn compare(
        self,
        a: &TrashItem,
        b: &TrashItem,
        ascending: bool,
        collator: &places::NameCollation,
    ) -> Ordering {
        fn cmp<T: Ord>(a: Option<T>, b: Option<T>, ascending: bool) -> Ordering {
            match (a, b) {
                (Some(a), Some(b)) => {
                    if ascending {
                        a.cmp(&b)
                    } else {
                        b.cmp(&a)
                    }
                }
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        }
        let order = match self {
            Self::Name => {
                let order = collator.compare(&a.name, &b.name);
                if ascending { order } else { order.reverse() }
            }
            Self::Location => {
                let order = collator.compare(&location_text(a), &location_text(b));
                if ascending { order } else { order.reverse() }
            }
            Self::Deleted => cmp(a.deleted_at, b.deleted_at, ascending),
            Self::Size => cmp(a.size_bytes, b.size_bytes, ascending),
        };
        order
            .then_with(|| collator.compare(&a.name, &b.name))
            .then_with(|| a.id.cmp(&b.id))
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedTrash {
    pub selected: BTreeSet<String>,
    cursor: Option<String>,
    anchor: Option<String>,
    pub sort: Column,
    pub ascending: bool,
}
#[derive(Default)]
pub struct TrashState {
    pub list: Option<Listing>,
    pub saved: SavedTrash,
    pub visible: Vec<usize>,
    pub busy: Option<&'static str>,
    pub last_click: Option<String>,
    completed: Option<(PurgeResult, bool)>,
}
impl TrashState {
    pub fn leave(&mut self) {
        self.list = None;
        self.visible.clear();
        self.saved = Default::default();
        self.last_click = None;
        self.completed = None;
    }
    pub fn filter(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        self.visible.clear();
        let Some(list) = &self.list else {
            return;
        };
        self.visible
            .extend(list.items.iter().enumerate().filter_map(|(i, item)| {
                (query.is_empty() || item.name.to_lowercase().contains(&query)).then_some(i)
            }));
        let collator = places::collator();
        self.visible.sort_by(|&a, &b| {
            self.saved.sort.compare(
                &list.items[a],
                &list.items[b],
                self.saved.ascending,
                &collator,
            )
        });
        let ids: std::collections::HashSet<_> = self
            .visible
            .iter()
            .map(|&i| list.items[i].id.as_str())
            .collect();
        self.saved.selected.retain(|id| ids.contains(id.as_str()));
        self.saved.anchor = self
            .saved
            .anchor
            .take()
            .filter(|id| ids.contains(id.as_str()));
        self.saved.cursor = self
            .saved
            .cursor
            .take()
            .filter(|id| ids.contains(id.as_str()));
    }
    pub fn item(&self, row: usize) -> Option<&TrashItem> {
        self.list.as_ref()?.items.get(*self.visible.get(row)?)
    }
    pub fn chosen(&self) -> impl Iterator<Item = &TrashItem> {
        self.visible
            .iter()
            .filter_map(|&idx| self.list.as_ref()?.items.get(idx))
            .filter(|item| self.saved.selected.contains(&item.id))
    }
    pub fn can_restore(&self) -> bool {
        self.list.as_ref().is_some_and(|l| l.put_back_available)
            && !self.saved.selected.is_empty()
            && self.chosen().all(|i| i.original_path.is_some())
    }
    pub fn select_all(&mut self) {
        let Some(list) = &self.list else { return };
        self.saved.selected = self
            .visible
            .iter()
            .map(|&i| list.items[i].id.clone())
            .collect();
        self.saved.anchor = self.visible.first().map(|&i| list.items[i].id.clone());
        self.saved.cursor = self.visible.last().map(|&i| list.items[i].id.clone());
    }
    pub fn clear_selection(&mut self) {
        self.saved.selected.clear();
        self.saved.anchor = None;
        self.saved.cursor = None;
    }
    fn position(&self, id: Option<&String>) -> Option<usize> {
        let id = id?;
        let list = self.list.as_ref()?;
        self.visible.iter().position(|&i| &list.items[i].id == id)
    }
    pub fn cursor(&self) -> Option<usize> {
        self.position(self.saved.cursor.as_ref())
    }
    pub fn next(&self, delta: isize) -> usize {
        let last = self.visible.len().saturating_sub(1);
        self.cursor().map_or(if delta < 0 { last } else { 0 }, |i| {
            i.saturating_add_signed(delta).min(last)
        })
    }
    fn select(&mut self, index: usize, extend: bool, toggle: bool) {
        let Some((list, id)) = self.list.as_ref().and_then(|list| {
            let item = list.items.get(*self.visible.get(index)?)?;
            Some((list, item.id.clone()))
        }) else {
            return;
        };
        if extend {
            let anchor = self.position(self.saved.anchor.as_ref()).unwrap_or(index);
            if !toggle {
                self.saved.selected.clear();
            }
            for i in &self.visible[index.min(anchor)..=index.max(anchor)] {
                self.saved.selected.insert(list.items[*i].id.clone());
            }
            self.saved.anchor.get_or_insert_with(|| id.clone());
        } else {
            if !toggle {
                self.saved.selected.clear();
            }
            if !toggle || !self.saved.selected.remove(&id) {
                self.saved.selected.insert(id.clone());
            }
            self.saved.anchor = Some(id.clone());
        }
        self.saved.cursor = Some(id);
    }
}
pub fn location_text(item: &TrashItem) -> String {
    item.original_path
        .as_deref()
        .and_then(Path::parent)
        .map_or_else(|| "Unknown".into(), |p| p.display().to_string())
}
pub fn deleted_text(item: &TrashItem) -> String {
    item.deleted_at
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map_or_else(|| "--".into(), |d| places::date(d.into()))
}
pub fn size_text(item: &TrashItem) -> String {
    item.size_bytes.map_or_else(|| "--".into(), places::bytes)
}

pub(super) fn unavailable_trash_notice(volumes: &[String]) -> String {
    let names = volumes
        .iter()
        .take(3)
        .map(|name| format!("“{name}”"))
        .collect::<Vec<_>>()
        .join(", ");
    let more = volumes.len().saturating_sub(3);
    if more > 0 {
        format!("AmpleFile couldn’t check the Trash on {names} and {more} more.")
    } else {
        format!("AmpleFile couldn’t check the Trash on {names}.")
    }
}

fn purge_notice(result: &PurgeResult, empty: bool, remaining: usize) -> String {
    let gone = result.removed.len();
    if empty
        && remaining == 0
        && !result.cancelled
        && result.failed.is_empty()
        && result.not_found.is_empty()
    {
        return "The Trash is empty.".into();
    }
    let mut message = if gone == 0 {
        "Nothing was deleted.".into()
    } else {
        format!("Deleted {} for good.", places::item_count(gone))
    };
    if result.cancelled {
        message = format!("Stopped. {message}");
    }
    if let Some((_, reason)) = result.failed.first() {
        message.push_str(&format!(
            " Couldn’t delete {}. {reason}",
            places::item_count(result.failed.len())
        ));
    }
    if !result.not_found.is_empty() {
        message.push_str(&format!(
            " Already gone: {}.",
            places::item_count(result.not_found.len())
        ));
    }
    if result.cancelled || empty || !result.failed.is_empty() {
        message.push_str(&format!(
            " {} still in the Trash.",
            places::item_count(remaining)
        ));
    }
    message
}

impl FileManager {
    pub fn read_trash(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.nav.load_revision += 1;
        let revision = self.nav.load_revision;
        let state = self.state.clone();
        self.nav.loading = true;
        self.chrome.error = None;
        let read = cx.background_executor().spawn(async move {
            let data = HostClient::launch(&state)?.window_action(WindowAction::ListTrash)?;
            let folders = amplefile_core::Registry::load(&state)?.folders().to_vec();
            Ok::<_, io::Error>((serde_json::from_value::<Listing>(data)?, folders))
        });
        cx.spawn_in(w, async move |view, w| {
            let result = read.await;
            let _ = view.update_in(w, |v, w, cx| {
                if !v.nav.is_trash() || v.nav.load_revision != revision {
                    return;
                }
                v.finish_location_load();
                match result {
                    Ok((listing, folders)) => {
                        if let Some((result, empty)) = v.browser.trash.completed.take() {
                            let partial_empty = empty && !listing.unavailable_volumes.is_empty();
                            let notice = if partial_empty {
                                format!(
                                    "{} {}",
                                    purge_notice(&result, false, listing.total_items),
                                    unavailable_trash_notice(&listing.unavailable_volumes),
                                )
                            } else {
                                purge_notice(&result, empty, listing.total_items)
                            };
                            v.chrome.operation_notice =
                                Some(if result.failed.is_empty() && !partial_empty {
                                    OperationNotice::Success(notice)
                                } else {
                                    OperationNotice::Error(notice)
                                });
                        }
                        v.browser.trash.list = Some(listing);
                        v.replace_folders(folders, cx);
                    }
                    Err(e) => {
                        v.browser.trash.list = None;
                        v.chrome.error = Some(e.to_string());
                    }
                }
                let query = v.search.input.read(cx).value();
                v.browser.trash.filter(&query);
                v.restore_tab(w, cx);
                v.advance_tour_for_location(w, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    pub fn select_trash(
        &mut self,
        index: usize,
        extend: bool,
        toggle: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.browser.trash.item(index).is_none() {
            return;
        }
        let upward = self.browser.trash.cursor().is_some_and(|old| index < old);
        self.browser.trash.select(index, extend, toggle);
        self.focus.focus(w);
        self.browser.scroll.scroll_to_item(
            index,
            if upward {
                ScrollStrategy::Top
            } else {
                ScrollStrategy::Bottom
            },
        );
        cx.notify()
    }
    pub fn sort_trash(&mut self, column: Column, cx: &mut Context<Self>) {
        self.browser.trash.saved.ascending = if column == self.browser.trash.saved.sort {
            !self.browser.trash.saved.ascending
        } else {
            matches!(column, Column::Name | Column::Location)
        };
        self.browser.trash.saved.sort = column;
        self.browser
            .trash
            .filter(&self.search.input.read(cx).value());
        cx.notify()
    }
    pub fn put_back(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.browser.trash.busy.is_some() || !self.browser.trash.can_restore() {
            return;
        }
        let ids: Vec<_> = self.browser.trash.chosen().map(|i| i.id.clone()).collect();
        let state = self.state.clone();
        self.browser.trash.busy = Some("Putting back…");
        self.chrome.operation_notice = None;
        let work = cx.background_executor().spawn(async move {
            let mut paths = Vec::new();
            let result = (|| -> io::Result<()> {
                let host = HostClient::launch(&state)?;
                for id in ids {
                    let item = host.window_action(WindowAction::PutBack { id })?;
                    let path = item["path"]
                        .as_str()
                        .ok_or_else(|| io::Error::other("Put Back returned no destination."))?;
                    paths.push(PathBuf::from(path));
                    if item["sourceRetained"] == true || item["partlyRemoved"] == true {
                        return Err(io::Error::other(
                            item["note"]
                                .as_str()
                                .unwrap_or("Some of the item remains in Trash."),
                        ));
                    }
                }
                Ok(())
            })();
            (paths, result)
        });
        cx.spawn_in(w, async move |view, w| {
            let (mut paths, result) = work.await;
            let _ = view.update_in(w, |v, _, cx| {
                v.browser.trash.busy = None;
                if v.nav.is_trash() {
                    let notice = match result {
                        Err(e) => OperationNotice::Error(e.to_string()),
                        Ok(()) if paths.len() == 1 => OperationNotice::Success(format!(
                            "Put back “{}”.",
                            places::folder_name(&paths[0])
                        )),
                        Ok(()) => OperationNotice::Success(format!(
                            "Put back {}.",
                            places::item_count(paths.len())
                        )),
                    };
                    v.show_operation_notice(notice, paths.pop(), cx);
                }
                changed(cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub fn show_put_back(&mut self, path: &Path, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = path.parent() {
            self.arrive_at_path(
                crate::path_entry::Destination {
                    folder: parent.to_owned(),
                    selected: Some(path.to_owned()),
                },
                w,
                cx,
            );
        }
    }
    pub fn confirm_trash_delete(&self, w: &mut Window, cx: &mut Context<Self>) {
        if self.browser.trash.busy.is_some() {
            return;
        }
        let chosen: Vec<_> = self.browser.trash.chosen().collect();
        if chosen.is_empty() {
            return;
        }
        let subject = if chosen.len() == 1 {
            format!("“{}”", chosen[0].name)
        } else {
            places::item_count(chosen.len())
        };
        let body = if chosen.len() == 1 {
            format!("{subject} will be deleted from the Trash for good. You can’t undo this.")
        } else {
            let mut examples = chosen
                .iter()
                .take(3)
                .map(|i| format!("“{}”", i.name))
                .collect::<Vec<_>>();
            if chosen.len() > 3 {
                examples.push("and more".into());
            }
            format!(
                "These {subject} ({}) will be deleted from the Trash for good. You can’t undo this.",
                examples.join(", ")
            )
        };
        self.confirm_trash(
            format!("Delete {subject} Immediately?"),
            body,
            "Delete Immediately",
            WindowAction::DeleteTrashItems {
                ids: chosen.iter().map(|i| i.id.clone()).collect(),
            },
            w,
            cx,
        )
    }
    pub fn confirm_empty_trash(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = &self.browser.trash.list else {
            return;
        };
        if self.browser.trash.busy.is_some() || (l.total_items == 0 && l.stray_records == 0) {
            return;
        }
        let known: u64 = l
            .items
            .iter()
            .filter_map(|i| i.size_bytes)
            .fold(0, u64::saturating_add);
        let unknown = l.truncated || l.items.iter().any(|i| i.size_bytes.is_none());
        let size = if unknown {
            format!("at least {}", places::bytes(known))
        } else {
            places::bytes(known)
        };
        let summary = format!(
            "{}{}, {}",
            places::item_count(l.total_items),
            if l.stray_records > 0 {
                format!(" and {} orphaned Trash records", l.stray_records)
            } else {
                String::new()
            },
            size
        );
        let mut body = if l.unavailable_volumes.is_empty() {
            format!(
                "Everything in the Trash ({summary}) will be deleted for good, including items on connected drives."
            )
        } else {
            format!(
                "AmpleFile found {summary}. Empty Trash deletes items for good from every drive AmpleFile can check. {}",
                unavailable_trash_notice(&l.unavailable_volumes),
            )
        };
        body.push_str(" You can’t undo this.");
        self.confirm_trash(
            "Empty the Trash?".into(),
            body,
            "Empty Trash",
            WindowAction::EmptyTrash {
                token: l.empty_token.clone(),
            },
            w,
            cx,
        )
    }
    fn confirm_trash(
        &self,
        title: String,
        body: String,
        accept: &'static str,
        action: WindowAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let v = cx.weak_entity();
        crate::dialog::FileDialog::message(title, body)
            .confirm(
                accept,
                gpui_component::button::ButtonVariant::Danger,
                move |w, cx| {
                    let _ = v.update(cx, |v, cx| {
                        if v.nav.is_trash() && v.browser.trash.busy.is_none() {
                            v.purge_trash(action.clone(), w, cx);
                        }
                    });
                    true
                },
            )
            .show(w, cx);
    }
    fn purge_trash(&mut self, action: WindowAction, w: &Window, cx: &mut Context<Self>) {
        let empty = matches!(action, WindowAction::EmptyTrash { .. });
        let title = if empty {
            "Emptying the Trash"
        } else {
            "Deleting"
        };
        let Some(jobs) = self.browser.name_editor.jobs.clone() else {
            return;
        };
        self.browser.trash.busy = Some(if empty {
            "Emptying the Trash…"
        } else {
            "Deleting…"
        });
        self.chrome.operation_notice = None;
        let work: Task<io::Result<serde_json::Value>> =
            jobs.update(cx, |jobs, cx| jobs.run(title, action, cx));
        cx.spawn_in(w, async move |view, w| {
            let result = work
                .await
                .and_then(|v| Ok(serde_json::from_value::<PurgeResult>(v)?));
            let _ = view.update_in(w, |v, _, cx| {
                v.browser.trash.busy = None;
                if v.nav.is_trash() {
                    match result {
                        Ok(r) => v.browser.trash.completed = Some((r, empty)),
                        Err(e) => {
                            v.chrome.operation_notice = Some(OperationNotice::Error(e.to_string()))
                        }
                    }
                }
                changed(cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(id: &str, name: &str, size: Option<u64>) -> TrashItem {
        TrashItem {
            id: id.into(),
            name: name.into(),
            original_path: Some(PathBuf::from("/test").join(name)),
            deleted_at: None,
            size_bytes: size,
            directory: size.is_none(),
        }
    }

    #[test]
    fn sorting_and_filtering_address_ids_even_when_a_name_is_reused() {
        let mut t = TrashState {
            list: Some(Listing {
                items: vec![
                    fixture("a", "Notes", Some(5)),
                    fixture("b", "Notes", None),
                    fixture("c", "Keys", Some(9)),
                ],
                put_back_available: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        t.saved.sort = Column::Size;
        t.filter("");
        assert_eq!(t.item(0).unwrap().id, "c");
        assert_eq!(t.item(2).unwrap().id, "b");
        t.select(1, false, false);
        t.select(2, true, false);
        assert_eq!(
            t.chosen().map(|item| item.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        t.list.as_mut().unwrap().items[0] = fixture("replacement", "Notes", Some(5));
        t.filter("NOTES");
        assert_eq!(
            t.chosen().map(|item| item.id.as_str()).collect::<Vec<_>>(),
            ["b"]
        );
        t.filter("keys");
        assert!(t.saved.selected.is_empty());
        t.select_all();
        assert_eq!(t.chosen().next().unwrap().id, "c");
    }

    #[test]
    fn empty_stop_and_errors_report_the_new_listing() {
        let mut result = PurgeResult {
            removed: vec!["a".into()],
            ..Default::default()
        };
        assert_eq!(purge_notice(&result, true, 0), "The Trash is empty.");
        assert!(purge_notice(&result, true, 1).contains("1 item still in the Trash"));
        result.cancelled = true;
        assert!(purge_notice(&result, true, 2).starts_with("Stopped. Deleted 1 item"));
        result.cancelled = false;
        result
            .failed
            .push(("b".into(), "Drive disconnected.".into()));
        let message = purge_notice(&result, false, 3);
        for fact in [
            "Deleted 1 item",
            "Couldn’t delete 1 item",
            "Drive disconnected",
            "3 items still in the Trash",
        ] {
            assert!(message.contains(fact));
        }
    }
}
