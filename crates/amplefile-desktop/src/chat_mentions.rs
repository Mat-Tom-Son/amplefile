use super::*;
use crate::semantics::{Click, Description};
use accesskit::Role;
use amplefile_desktop::ui::MenuSurface;
use amplefile_desktop::ui::tokens::*;
use gpui::{Div, EntityInputHandler, div};
use gpui_component::input::{
    Escape, IndentInline, MoveDown, MoveEnd, MoveHome, MovePageDown, MovePageUp, MoveUp,
};
use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
struct Mention {
    query: String,
    start: usize,
    caret: usize,
}

impl Mention {
    fn at(text: &str, caret: usize) -> Option<Self> {
        let before = text.get(..caret)?;
        let start = before.rfind('@')?;
        let query = &before[start + 1..];
        if before[..start]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace())
            || query.chars().any(char::is_whitespace)
            || query.encode_utf16().count() > 40
        {
            return None;
        }
        Some(Self {
            query: query.into(),
            start,
            caret,
        })
    }

    fn replacement(&self, text: &str, name: &str) -> (Range<usize>, String) {
        let after = &text[self.caret..];
        let word = after
            .find(|c: char| c.is_whitespace() || c == '@')
            .unwrap_or(after.len());
        let mut end = self.caret + word;
        if text[end..].starts_with(' ') {
            end += 1;
        }
        let utf16 = |byte| text[..byte].encode_utf16().count();
        (utf16(self.start)..utf16(end), format!("@{name} "))
    }
}

struct Worker {
    folder: ConnectedFolder,
    name: String,
    normalized: String,
    depth: usize,
}

fn contains(parent: &ConnectedFolder, child: &ConnectedFolder) -> bool {
    child.root != parent.root && child.root.starts_with(&parent.root)
}

fn workers(folders: &[ConnectedFolder], source: Option<&ConnectedFolder>) -> Vec<Worker> {
    let mut inside = Vec::new();
    let mut containing = Vec::new();
    let mut others = Vec::new();
    for f in folders
        .iter()
        .filter(|f| source.is_none_or(|source| f.id != source.id))
    {
        if source.is_some_and(|source| contains(source, f)) {
            inside.push(f);
        } else if source.is_some_and(|source| contains(f, source)) {
            containing.push(f);
        } else {
            others.push(f);
        }
    }
    // Sorting by the chain of names gives alphabetical siblings in depth-first order.
    inside.sort_by_cached_key(|f| {
        let mut ancestors: Vec<_> = folders
            .iter()
            .filter(|p| source.is_some_and(|source| contains(source, p)) && contains(p, f))
            .collect();
        ancestors.sort_by_key(|p| p.root.components().count());
        ancestors
            .into_iter()
            .chain([*f])
            .map(|p| (p.name.to_lowercase(), &p.root))
            .collect::<Vec<_>>()
    });
    containing.sort_by_key(|f| std::cmp::Reverse(f.root.components().count()));
    others.sort_by_cached_key(|f| f.name.to_lowercase());
    inside
        .iter()
        .map(|f| (*f, inside.iter().filter(|p| contains(p, f)).count()))
        .chain(containing.into_iter().chain(others).map(|f| (f, 0)))
        .map(|(folder, depth)| {
            let name = qualified_name(folder, folders);
            Worker {
                folder: folder.clone(),
                normalized: name.to_lowercase(),
                name,
                depth,
            }
        })
        .collect()
}

fn qualified_name(folder: &ConnectedFolder, folders: &[ConnectedFolder]) -> String {
    let normalized = folder.name.to_lowercase();
    let rivals: Vec<_> = folders
        .iter()
        .filter(|f| f.id != folder.id && f.name.to_lowercase() == normalized)
        .collect();
    if rivals.is_empty() {
        return folder.name.clone();
    }
    let prefix = |f: &ConnectedFolder, count| {
        let mut parts: Vec<_> = f
            .root
            .parent()
            .into_iter()
            .flat_map(Path::iter)
            .rev()
            .filter_map(|part| part.to_str())
            .filter(|part| *part != "/")
            .take(count)
            .collect();
        parts.reverse();
        parts.join("/")
    };
    let mut label = folder.name.clone();
    for depth in 1..folder.root.components().count() {
        let parents = prefix(folder, depth);
        label = format!("{parents}/{}", folder.name);
        if rivals
            .iter()
            .all(|f| prefix(f, depth).to_lowercase() != parents.to_lowercase())
        {
            break;
        }
    }
    label
}

fn matching(workers: &[Worker], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let mut matches: Vec<_> = workers
        .iter()
        .enumerate()
        .filter_map(|(index, worker)| {
            let name = &worker.normalized;
            let rank = if name.starts_with(&query) {
                0
            } else if name
                .split(|c: char| c.is_whitespace() || "._/-".contains(c))
                .any(|word| word.starts_with(&query))
            {
                1
            } else if name.contains(&query) {
                2
            } else {
                return None;
            };
            Some((rank, index))
        })
        .collect();
    matches.sort_by_key(|(rank, _)| *rank);
    matches.into_iter().map(|(_, worker)| worker).collect()
}

fn addressed(text: &str, workers: &[Worker]) -> Vec<String> {
    if !text.contains('@') {
        return Vec::new();
    }
    let lower = text.to_lowercase();
    let mut by_length: Vec<_> = workers.iter().collect();
    by_length.sort_by_key(|worker| std::cmp::Reverse(worker.name.encode_utf16().count()));
    let mut claimed: Vec<Range<usize>> = Vec::new();
    let mut found = BTreeSet::new();
    for worker in by_length {
        let token = format!("@{}", worker.normalized);
        for (start, _) in lower.match_indices(&token) {
            let end = start + token.len();
            let starts_word = lower[..start]
                .chars()
                .next_back()
                .is_none_or(|c| c.is_whitespace() || "([{\"'".contains(c));
            let ends_word = lower[end..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || ".,;:!?)]}\"'".contains(c));
            if starts_word && ends_word && !claimed.iter().any(|r| start < r.end && end > r.start) {
                claimed.push(start..end);
                found.insert(&worker.folder.id);
            }
        }
    }
    workers
        .iter()
        .filter(|w| found.contains(&w.folder.id))
        .take(8)
        .map(|w| w.folder.id.clone())
        .collect()
}

#[derive(PartialEq, Eq)]
struct RegistryVersion {
    source: String,
    folders: Vec<(String, String, PathBuf)>,
}

#[derive(Default)]
pub(super) struct WorkerRegistry {
    version: Option<RegistryVersion>,
    workers: Vec<Worker>,
}

// This is the height of the menu, not a limit on matching Workers.
const VISIBLE_ROWS: usize = 6;

#[derive(Default)]
pub(super) struct Menu {
    mention: Option<Mention>,
    dismissed: bool,
    selected: usize,
    options: Vec<usize>,
    scroll: gpui::ScrollHandle,
    pointer: Option<gpui::Point<gpui::Pixels>>,
    measure: std::cell::Cell<bool>,
    pub(super) draft_addresses_worker: bool,
}

#[derive(Copy, Clone)]
enum Page {
    First,
    Last,
    Previous,
    Next,
}

impl Menu {
    // Descriptions arrive asynchronously and can change the height of any
    // row above the selection. Keyboard navigation keeps its target in view,
    // while wheel navigation follows the new row beneath the pointer.
    fn reflow(&self) {
        if self.pointer.is_none() {
            self.scroll.scroll_to_item(self.selected);
        }
        self.measure.set(true);
    }

    fn page_target(&self, page: Page) -> Option<usize> {
        let last = self.options.len().checked_sub(1)?;
        let step = self
            .scroll
            .bottom_item()
            .saturating_sub(self.scroll.top_item())
            .max(1);
        Some(match page {
            Page::First => 0,
            Page::Last => last,
            Page::Previous => self.selected.saturating_sub(step),
            Page::Next => (self.selected + step).min(last),
        })
    }

    // Wheel events can move a new row under a stationary pointer without
    // firing mouse-move. Keep the highlight and the target of Return in sync.
    fn row_under_pointer(&self, position: gpui::Point<gpui::Pixels>) -> Option<usize> {
        let scroll = &self.scroll;
        if !scroll.bounds().contains(&position) {
            return None;
        }
        let y = position.y - scroll.offset().y;
        (scroll.top_item()..=scroll.bottom_item()).find(|&i| {
            scroll
                .bounds_for_item(i)
                .is_some_and(|row| row.top() <= y && y < row.bottom())
        })
    }
}

#[derive(Default)]
pub(super) struct RolePurposes {
    names: HashMap<String, String>,
    targets: HashMap<String, (PathBuf, gpui::Task<()>)>,
}

impl FileManager {
    pub(super) fn agent_escape_in_composer(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self.chat.input.clone();
        let input = view.update(cx, |input, cx| input.marked_text_range(w, cx));
        if input.is_some() {
            return true;
        }
        if self.worker_mentions_open() {
            self.dismiss_worker_mentions(cx);
            return true;
        }
        self.chat.models.open || self.chat.models.context_open
    }

    pub(super) fn addressed_workers(&self, text: &str) -> Vec<String> {
        if !self.agent && self.nav.folder.is_none() {
            return Vec::new();
        }
        addressed(text, &self.chat.worker_registry.workers)
    }

    pub(super) fn refresh_worker_registry(&mut self, window: &Window, cx: &mut Context<Self>) {
        let source = self.nav.folder.as_ref();
        let version = (self.agent || source.is_some()).then(|| RegistryVersion {
            source: source.map_or_else(|| crate::agent::SCOPE.into(), |source| source.id.clone()),
            folders: self
                .sidebar
                .folders
                .iter()
                .map(|folder| (folder.id.clone(), folder.name.clone(), folder.root.clone()))
                .collect(),
        });
        if self.chat.worker_registry.version == version {
            return;
        }
        self.chat.worker_registry.version = version;
        self.chat.role_purposes = RolePurposes::default();
        self.chat.worker_registry.workers = if self.agent || source.is_some() {
            workers(&self.sidebar.folders, source)
        } else {
            Vec::new()
        };
        if self.refresh_draft_addressing(cx) {
            self.invalidate_composer_hint(cx);
        }
        self.update_mention_options(cx);
        self.refresh_worker_mentions(window, cx);
    }

    pub(super) fn refresh_draft_addressing(&mut self, cx: &App) -> bool {
        let text = self.chat.input.read(cx).value();
        let addressed = !self.addressed_workers(&text).is_empty();
        std::mem::replace(&mut self.chat.mentions.draft_addresses_worker, addressed) != addressed
    }

    pub(super) fn refresh_worker_mentions(&mut self, window: &Window, cx: &mut Context<Self>) {
        let input = self.chat.input.read(cx);
        let mention = if (self.agent || self.nav.folder.is_some())
            && input.focus_handle(cx).is_focused(window)
        {
            Mention::at(&input.value(), input.cursor())
        } else {
            None
        };
        if self.chat.mentions.mention != mention {
            self.chat.mentions.mention = mention;
            self.chat.mentions.dismissed = false;
            self.chat.mentions.selected = 0;
            self.update_mention_options(cx);
            cx.notify();
        }
    }

    pub(super) fn dismiss_worker_mentions(&mut self, cx: &mut Context<Self>) {
        if self.chat.mentions.mention.is_some() {
            self.chat.mentions.dismissed = true;
            self.chat.role_purposes = RolePurposes::default();
            cx.notify();
        }
    }

    fn update_mention_options(&mut self, cx: &mut Context<Self>) {
        let menu = &mut self.chat.mentions;
        menu.options = menu.mention.as_ref().map_or_else(Vec::new, |mention| {
            matching(&self.chat.worker_registry.workers, &mention.query)
        });
        menu.scroll = gpui::ScrollHandle::new();
        menu.selected = 0;
        menu.pointer = None;
        menu.reflow();
        self.watch_visible_purposes(cx);
        let purposes = &mut self.chat.role_purposes;
        purposes
            .names
            .retain(|id, _| purposes.targets.contains_key(id));
    }

    // Watch only the visible rows and a little overscan. A long registry
    // must not turn typing "@" into a filesystem watch on every folder.
    fn watch_visible_purposes(&mut self, cx: &mut Context<Self>) {
        let menu = &self.chat.mentions;
        let start = menu.scroll.top_item().saturating_sub(1);
        let stop = (menu.scroll.bottom_item() + 2).max(VISIBLE_ROWS + 1);
        let targets: HashMap<_, _> = self
            .mention_options()
            .enumerate()
            .filter(|(i, _)| (start..stop).contains(i) || *i == menu.selected)
            .map(|(_, worker)| worker)
            .map(|worker| (worker.folder.id.clone(), worker.folder.root.clone()))
            .collect();
        let purposes = &mut self.chat.role_purposes;
        purposes
            .targets
            .retain(|id, (root, _)| targets.get(id) == Some(root));
        // Retain measured text for this list while off-screen. Dropping
        // the watches is enough. Shrinking rows would shift the viewport.
        let generation = self.chat.generation;
        for (id, root) in targets {
            if purposes.targets.contains_key(&id) {
                continue;
            }
            let path = root.clone();
            let target = id.clone();
            let task = cx.spawn(async move |view, cx| {
                let watch_root = root.clone();
                // Subscribe first so an atomic replacement during the read is also observed.
                let watch = cx
                    .background_executor()
                    .spawn(async move { crate::folder_watch::Subscription::role(&watch_root).ok() })
                    .await;
                loop {
                    let root = root.clone();
                    let purpose = cx
                        .background_executor()
                        .spawn(
                            async move { amplefile_core::read_role_purpose(&root).ok().flatten() },
                        )
                        .await;
                    let update = view.update(cx, |v, cx| {
                        if v.chat.generation != generation {
                            return false;
                        }
                        let names = &mut v.chat.role_purposes.names;
                        if names.get(&id) != purpose.as_ref() {
                            match purpose {
                                Some(name) => {
                                    names.insert(id.clone(), name);
                                }
                                None => {
                                    names.remove(&id);
                                }
                            }
                            v.chat.mentions.reflow();
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(update, Ok(true))
                        || !matches!(&watch, Some(watch) if watch.changed_children().await.is_ok())
                    {
                        break;
                    }
                }
            });
            purposes.targets.insert(target, (path, task));
        }
    }

    fn measured_worker_menu(&mut self, cx: &mut Context<Self>) {
        let menu = &mut self.chat.mentions;
        if menu.dismissed || menu.options.is_empty() || menu.measure.get() {
            return;
        }
        if let Some(position) = menu.pointer
            && let Some(index) = menu.row_under_pointer(position)
            && index != menu.selected
        {
            menu.selected = index;
            cx.notify();
        }
        self.watch_visible_purposes(cx);
    }

    pub(super) fn worker_mentions_open(&self) -> bool {
        self.mention_options().len() > 0
    }

    fn mention_options(&self) -> impl ExactSizeIterator<Item = &Worker> {
        let menu = &self.chat.mentions;
        let options = if menu.dismissed {
            &[]
        } else {
            menu.options.as_slice()
        };
        options
            .iter()
            .map(|&index| &self.chat.worker_registry.workers[index])
    }

    pub(super) fn choose_worker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut options = self.mention_options();
        let Some(worker) = options.nth(
            self.chat
                .mentions
                .selected
                .min(options.len().saturating_sub(1)),
        ) else {
            return;
        };
        let input = self.chat.input.read(cx);
        let value = input.value();
        let Some(mention) = Mention::at(&value, input.cursor()) else {
            return;
        };
        let (range, replacement) = mention.replacement(&value, &worker.name);
        drop(options);
        self.chat.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.replace_text_in_range(Some(range), &replacement, window, cx);
        });
        self.chat.mentions = Menu::default();
        self.refresh_draft_addressing(cx);
        self.chat.role_purposes = RolePurposes::default();
        cx.notify();
    }

    pub(super) fn describe_worker_mentions(&self, node: &mut accesskit::Node) {
        let menu = &self.chat.mentions;
        if let Some(active) = self.mention_options().nth(menu.selected) {
            node.set_auto_complete(accesskit::AutoComplete::List);
            node.set_expanded(true);
            node.set_controls(vec![crate::accessibility::id("worker-mentions")]);
            node.set_active_descendant(crate::accessibility::id(("mention", &active.folder.id)));
        }
    }

    pub(super) fn worker_mentions(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let options = self.mention_options();
        if options.len() == 0 {
            return None;
        }
        let menu = &self.chat.mentions;
        if menu.measure.replace(false) {
            // Read offsets after the list has laid out and clamped any
            // overscroll. The keys and wheel both use this geometry.
            let view = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = view.update(cx, |v, cx| v.measured_worker_menu(cx));
            });
        }
        let ui = crate::appearance::overlay_ui();
        let row_height =
            (ui.metrics.menu_row() + SPACE_4).max(ui.metrics.line(Text::Body) + SPACE_8);
        let described_height =
            (ui.metrics.line(Text::Body) + ui.metrics.line(Text::Caption) + SPACE_8)
                .max(row_height);
        let line = if self.chat.role_purposes.names.is_empty() {
            row_height
        } else {
            described_height
        };
        let rows = (window.viewport_size().height * 0.45 / line)
            .floor()
            .clamp(1., VISIBLE_ROWS as f32);
        let height = line * rows;
        let list = div()
            .id("worker-mention-list")
            .flex()
            .flex_col()
            .min_w_0()
            .max_h(height)
            .overflow_y_scroll()
            .track_scroll(&menu.scroll)
            .on_scroll_wheel(cx.listener(|v, event: &gpui::ScrollWheelEvent, _, cx| {
                let menu = &mut v.chat.mentions;
                menu.pointer = Some(event.position);
                menu.reflow();
                cx.notify();
                cx.stop_propagation();
            }))
            .children(options.enumerate().map(|(index, worker)| {
                let purpose = self.chat.role_purposes.names.get(&worker.folder.id);
                let selected = index == menu.selected;
                let key = crate::accessibility::id(("mention", &worker.folder.id));
                let click: Click = std::rc::Rc::new(cx.listener(move |v, _, w, cx| {
                    v.chat.mentions.selected = index;
                    v.choose_worker(w, cx);
                }));
                let ink = if selected {
                    ui.palette.on_accent
                } else {
                    ui.palette.text
                };
                let secondary = if selected { ink } else { ui.palette.muted };
                Description::new(
                    ("worker-mention", key.0),
                    Role::ListBoxOption,
                    worker.name.clone(),
                )
                .identified_by(key)
                .properties(|node| {
                    node.set_selected(selected);
                    if let Some(purpose) = purpose {
                        node.set_description(purpose.clone());
                    }
                })
                .click(click.clone())
                .wrap(
                    div()
                        .id(("mention-option", key.0))
                        .flex()
                        .flex_shrink_0()
                        .min_h(if purpose.is_some() {
                            described_height
                        } else {
                            row_height
                        })
                        .items_center()
                        .gap(SPACE_8)
                        .pl(SPACE_8 + NAV_INDENT * worker.depth.min(5) as f32)
                        .pr(SPACE_8)
                        .py(SPACE_4)
                        .rounded(RADIUS_SMALL)
                        .when(selected, |row| row.bg(ui.palette.accent))
                        .child(
                            gpui::svg()
                                .path("folder")
                                .size(SPACE_14)
                                .text_color(secondary)
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    ui.folder_label("name", worker.name.clone(), Text::Body)
                                        .w_full()
                                        .text_color(ink),
                                )
                                .when_some(purpose, |text, purpose| {
                                    text.child(
                                        ui.hinted_label("purpose", purpose.clone(), Text::Caption)
                                            .w_full()
                                            .text_color(secondary),
                                    )
                                }),
                        )
                        .on_mouse_move(cx.listener(
                            move |v, event: &gpui::MouseMoveEvent, _, cx| {
                                v.chat.mentions.pointer = Some(event.position);
                                if v.chat.mentions.selected != index {
                                    v.chat.mentions.selected = index;
                                    cx.notify();
                                }
                            },
                        ))
                        .on_click(move |event, w, cx| click(event, w, cx)),
                )
            }));
        Some(
            MenuSurface::frame(div().p(SPACE_4).occlude(), ui).child(
                Description::new("worker-mentions", Role::ListBox, "Workers")
                    .identified_by(crate::accessibility::id("worker-mentions"))
                    .overlay()
                    .wrap(list),
            ),
        )
    }

    pub(super) fn mention_keys(&self, input: Div, cx: &Context<Self>) -> Div {
        input
            .capture_action(
                cx.listener(|v, _: &MoveHome, w, cx| v.page_workers(Page::First, w, cx)),
            )
            .capture_action(cx.listener(|v, _: &MoveEnd, w, cx| v.page_workers(Page::Last, w, cx)))
            .capture_action(
                cx.listener(|v, _: &MovePageUp, w, cx| v.page_workers(Page::Previous, w, cx)),
            )
            .capture_action(
                cx.listener(|v, _: &MovePageDown, w, cx| v.page_workers(Page::Next, w, cx)),
            )
            .capture_action(cx.listener(|v, _: &MoveUp, _, cx| {
                v.move_worker(-1, cx);
            }))
            .capture_action(cx.listener(|v, _: &MoveDown, _, cx| {
                v.move_worker(1, cx);
            }))
            .capture_action(cx.listener(|v, _: &IndentInline, w, cx| {
                cx.stop_propagation();
                v.choose_worker(w, cx);
            }))
            .capture_action(cx.listener(|v, _: &Escape, _, cx| {
                cx.stop_propagation();
                v.dismiss_worker_mentions(cx);
            }))
    }

    fn page_workers(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        // Command-Left/Right and Control-A/E also map to MoveHome/End.
        // Keep those line-editing shortcuts in the composer.
        let mods = w.modifiers();
        if mods.platform || mods.control || mods.shift || mods.alt {
            cx.propagate();
        } else if let Some(index) = self.chat.mentions.page_target(page) {
            cx.stop_propagation();
            self.highlight_worker(index, cx);
        }
    }

    fn move_worker(&mut self, direction: isize, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let len = self.mention_options().len();
        if len > 0 {
            let next = (self.chat.mentions.selected as isize + direction).rem_euclid(len as isize);
            self.highlight_worker(next as usize, cx);
        }
    }

    fn highlight_worker(&mut self, index: usize, cx: &mut Context<Self>) {
        let menu = &mut self.chat.mentions;
        menu.selected = index;
        menu.pointer = None;
        menu.reflow();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_matches_all_workers_including_the_last_page() {
        let mut menu = Menu::default();
        assert_eq!(menu.page_target(Page::Last), None);
        menu.options = (0..17).collect();
        assert_eq!(menu.page_target(Page::Last), Some(16));
        assert_eq!(menu.page_target(Page::Previous), Some(0));
        menu.selected = 16;
        assert_eq!(menu.page_target(Page::Next), Some(16));
        assert_eq!(menu.page_target(Page::First), Some(0));
    }

    #[test]
    fn word_boundaries_and_utf16_replacement_match_the_worker_composer() {
        for (draft, caret) in [
            ("person@Research", 15),
            ("(@Research", 10),
            ("@Research ", 10),
            ("@@Research", 10),
        ] {
            assert!(Mention::at(draft, caret).is_none(), "{draft}");
        }
        let draft = "🛠 @Rese|arch later";
        let caret = draft.find('|').unwrap();
        let text = draft.replace('|', "");
        let mention = Mention::at(&text, caret).unwrap();
        assert_eq!(mention.query, "Rese");
        assert_eq!(
            mention.replacement(&text, "Research Notes"),
            (3..13, "@Research Notes ".into())
        );
    }

    #[test]
    fn nested_workers_and_duplicate_names_route_only_the_addressed_workers() -> std::io::Result<()>
    {
        let scratch = tempfile::tempdir()?;
        let state = scratch.path().join("state");
        let root = scratch.path().join("work");
        let paths = [
            "Workshop",
            "Workshop/Design",
            "Workshop/Design/Assets",
            "Other/Docs",
            "Project/Docs",
            "Research",
            "Research Notes",
        ];
        let folders = paths
            .iter()
            .map(|name| {
                let path = root.join(name);
                std::fs::create_dir_all(&path)?;
                amplefile_core::Registry::connect(&state, &path)
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        let agent = workers(&folders, None);
        assert_eq!(matching(&agent, ""), (0..folders.len()).collect::<Vec<_>>());
        assert_eq!(matching(&agent, "workshop").len(), 1);
        let options = workers(&folders, Some(&folders[0]));
        assert_eq!(
            options
                .iter()
                .map(|w| (w.name.as_str(), w.depth))
                .collect::<Vec<_>>()[..2],
            [("Design", 0), ("Assets", 1)]
        );
        let labels = options.iter().map(|w| w.name.as_str()).collect::<Vec<_>>();
        assert!(labels.contains(&"Other/Docs") && labels.contains(&"Project/Docs"));
        assert_eq!(
            addressed(
                "email follow@Research, (@Research Notes) and @Other/Docs.",
                &options
            ),
            options
                .iter()
                .filter(|w| matches!(w.name.as_str(), "Research Notes" | "Other/Docs"))
                .map(|w| w.folder.id.clone())
                .collect::<Vec<_>>()
        );
        assert!(addressed("Try @Workshop or @Docs.", &options).is_empty());
        Ok(())
    }
}
