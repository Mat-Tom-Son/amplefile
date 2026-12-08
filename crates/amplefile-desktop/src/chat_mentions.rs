use super::*;
use crate::{appearance::rgb, controls::ControlFeedback};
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

struct Worker<'a> {
    folder: &'a ConnectedFolder,
    name: String,
    depth: usize,
}

fn contains(parent: &ConnectedFolder, child: &ConnectedFolder) -> bool {
    child.root != parent.root && child.root.starts_with(&parent.root)
}

fn workers<'a>(folders: &'a [ConnectedFolder], source: &ConnectedFolder) -> Vec<Worker<'a>> {
    let mut inside = Vec::new();
    let mut containing = Vec::new();
    let mut others = Vec::new();
    for f in folders.iter().filter(|f| f.id != source.id) {
        if contains(source, f) {
            inside.push(f);
        } else if contains(f, source) {
            containing.push(f);
        } else {
            others.push(f);
        }
    }
    // Sorting by the chain of names gives alphabetical siblings in depth-first order.
    inside.sort_by_cached_key(|f| {
        let mut ancestors: Vec<_> = folders
            .iter()
            .filter(|p| contains(source, p) && contains(p, f))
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
        .map(|(folder, depth)| Worker {
            folder,
            name: qualified_name(folder, folders),
            depth,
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

fn matching<'a>(workers: Vec<Worker<'a>>, query: &str) -> Vec<Worker<'a>> {
    let query = query.to_lowercase();
    let mut matches: Vec<_> = workers
        .into_iter()
        .filter_map(|worker| {
            let name = worker.name.to_lowercase();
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
            Some((rank, worker))
        })
        .collect();
    matches.sort_by_key(|(rank, _)| *rank);
    matches
        .into_iter()
        .take(6)
        .map(|(_, worker)| worker)
        .collect()
}

fn addressed(text: &str, workers: &[Worker<'_>]) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut by_length: Vec<_> = workers.iter().collect();
    by_length.sort_by_key(|worker| std::cmp::Reverse(worker.name.encode_utf16().count()));
    let mut claimed: Vec<Range<usize>> = Vec::new();
    let mut found = BTreeSet::new();
    for worker in by_length {
        let token = format!("@{}", worker.name.to_lowercase());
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

#[derive(Default)]
pub(super) struct Menu {
    mention: Option<Mention>,
    dismissed: bool,
    selected: usize,
}

#[derive(Default)]
pub(super) struct RolePurposes {
    names: HashMap<String, String>,
    targets: Vec<(String, PathBuf)>,
    observation: Option<gpui::Task<()>>,
}

impl FileManager {
    pub(super) fn addressed_workers(&self, text: &str) -> Vec<String> {
        if !text.contains('@') {
            return Vec::new();
        }
        self.folder
            .as_ref()
            .map_or_else(Vec::new, |f| addressed(text, &workers(&self.folders, f)))
    }

    pub(super) fn refresh_worker_mentions(&mut self, window: &Window, cx: &mut Context<Self>) {
        let input = self.chat.input.read(cx);
        let mention =
            if !self.agent && self.folder.is_some() && input.focus_handle(cx).is_focused(window) {
                Mention::at(&input.value(), input.cursor())
            } else {
                None
            };
        if self.chat.mentions.mention != mention {
            self.chat.mentions = Menu {
                mention,
                ..Menu::default()
            };
            self.observe_mention_roles(cx);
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

    fn observe_mention_roles(&mut self, cx: &mut Context<Self>) {
        let targets = self
            .mention_options()
            .into_iter()
            .map(|w| (w.folder.id.clone(), w.folder.root.clone()))
            .collect::<Vec<_>>();
        let state = &mut self.chat.role_purposes;
        if state.targets == targets {
            return;
        }
        state.targets = targets.clone();
        state.observation = None;
        if targets.is_empty() {
            return;
        }
        // A role may be changed by another Worker or CLI. Read only the
        // visible options and only while the mention menu needs the data.
        state.observation = Some(cx.spawn(async move |view, cx| {
            loop {
                let roots = targets.clone();
                let purposes = cx
                    .background_executor()
                    .spawn(async move {
                        roots
                            .into_iter()
                            .filter_map(|(id, root)| {
                                Some((id, amplefile_core::read_role_purpose(&root).ok()??))
                            })
                            .collect::<HashMap<_, _>>()
                    })
                    .await;
                if view
                    .update(cx, |v, cx| {
                        if v.chat.role_purposes.names != purposes {
                            v.chat.role_purposes.names = purposes;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(750))
                    .await;
            }
        }));
    }

    fn mention_options(&self) -> Vec<Worker<'_>> {
        let (Some(mention), Some(folder)) = (&self.chat.mentions.mention, &self.folder) else {
            return Vec::new();
        };
        if self.chat.mentions.dismissed {
            return Vec::new();
        }
        matching(workers(&self.folders, folder), &mention.query)
    }

    pub(super) fn choose_worker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = self.mention_options();
        if options.is_empty() {
            return;
        }
        let worker = &options[self.chat.mentions.selected.min(options.len() - 1)];
        let input = self.chat.input.read(cx);
        let value = input.value();
        let Some(mention) = Mention::at(&value, input.cursor()) else {
            return;
        };
        let (range, replacement) = mention.replacement(&value, &worker.name);
        self.chat.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.replace_text_in_range(Some(range), &replacement, window, cx);
        });
        self.chat.mentions = Menu::default();
        self.chat.role_purposes = RolePurposes::default();
        cx.notify();
    }

    pub(super) fn worker_mentions(&self, cx: &Context<Self>) -> Option<Div> {
        let options = self.mention_options();
        if options.is_empty() {
            return None;
        }
        let selected = self.chat.mentions.selected.min(options.len() - 1);
        Some(
            div()
                .flex()
                .flex_col()
                .p(px(4.))
                .rounded(px(9.))
                .bg(rgb(0x2e2e33))
                .border_1()
                .border_color(rgb(0x46464c))
                .children(options.into_iter().enumerate().map(|(index, worker)| {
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
                        .gap(px(8.))
                        .min_h(px(if purpose.is_some() { 44. } else { 30. }))
                        .pl(px(8. + worker.depth as f32 * 16.))
                        .pr(px(8.))
                        .rounded(px(6.))
                        .control_feedback()
                        .when(index == selected, |row| row.bg(rgb(0x46464c)))
                        .child(
                            gpui::svg()
                                .path("folder")
                                .size(px(14.))
                                .text_color(rgb(0xaaaab4))
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(div().truncate().child(worker.name))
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
        let options = workers(&folders, &folders[0]);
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
