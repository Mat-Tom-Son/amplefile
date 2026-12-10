use super::*;
use crate::appearance::theme::Color;
use crate::{appearance::rgb, controls::ControlFeedback};
use amplefile_desktop::ui::tokens::*;
use gpui::{Div, EntityInputHandler, div};
use gpui_component::input::{Escape, IndentInline, MoveDown, MoveUp};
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
    matches
        .into_iter()
        .take(6)
        .map(|(_, worker)| worker)
        .collect()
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

#[derive(Default)]
pub(super) struct Menu {
    mention: Option<Mention>,
    dismissed: bool,
    selected: usize,
    options: Vec<usize>,
    pub(super) draft_addresses_worker: bool,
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
        if self.mention_options().len() > 0 {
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
        let targets: HashMap<_, _> = self
            .mention_options()
            .map(|worker| (worker.folder.id.clone(), worker.folder.root.clone()))
            .collect();
        let purposes = &mut self.chat.role_purposes;
        purposes
            .targets
            .retain(|id, (root, _)| targets.get(id) == Some(root));
        purposes
            .names
            .retain(|id, _| purposes.targets.contains_key(id));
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

    pub(super) fn worker_mentions(&self, cx: &Context<Self>) -> Option<Div> {
        let options = self.mention_options();
        if options.len() == 0 {
            return None;
        }
        let selected = self.chat.mentions.selected.min(options.len() - 1);
        Some(
            div()
                .flex()
                .flex_col()
                .p(SPACE_4)
                .rounded(RADIUS_MENU)
                .bg(rgb(Color::Button))
                .border_1()
                .border_color(rgb(Color::ButtonHover))
                .children(options.enumerate().map(|(index, worker)| {
                    let purpose = self
                        .chat
                        .role_purposes
                        .names
                        .get(&worker.folder.id)
                        .cloned();
                    div()
                        .id(("worker-mention", index))
                        .flex()
                        .items_center()
                        .gap(SPACE_8)
                        .min_h(if purpose.is_some() {
                            AGENT_HEADER_HEIGHT
                        } else {
                            TITLE_ROW_HEIGHT
                        })
                        .pl(SPACE_8 + NAV_INDENT * worker.depth as f32)
                        .pr(SPACE_8)
                        .rounded(RADIUS_COMPACT)
                        .control_feedback()
                        .when(index == selected, |row| row.bg(rgb(Color::ButtonHover)))
                        .child(
                            gpui::svg()
                                .path("folder")
                                .size(SPACE_14)
                                .text_color(rgb(Color::TextMuted))
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(div().truncate().child(worker.name.clone()))
                                .when_some(purpose, |text, purpose| {
                                    text.child(crate::views::caption(purpose).truncate())
                                }),
                        )
                        .on_hover(cx.listener(move |v, inside: &bool, _, cx| {
                            if *inside {
                                v.chat.mentions.selected = index;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            v.chat.mentions.selected = index;
                            v.choose_worker(w, cx);
                        }))
                })),
        )
    }

    pub(super) fn mention_keys(&self, input: Div, cx: &Context<Self>) -> Div {
        input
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

    fn move_worker(&mut self, direction: isize, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let len = self.mention_options().len();
        if len > 0 {
            self.chat.mentions.selected = (self.chat.mentions.selected as isize + direction)
                .rem_euclid(len as isize) as usize;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
