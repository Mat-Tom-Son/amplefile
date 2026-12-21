use super::*;
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_CANDIDATES: usize = 32;
const EXTENSIONS: &str = "csv c cc cpp cs css doc docm docx dot dotm dotx gif htm html h hpp ini java js jsx jpeg jpg json kt log md markdown pdf png ps1 py potx ppt pptm pptx rtf rb rs scss sh sql svg svelte swift toml ts tsx txt vue webp xls xlsb xlsm xlsx xml yaml yml";

pub(super) fn candidate(value: &str, spaces: bool) -> Option<String> {
    let value = value.trim().trim_start_matches('<').trim_end_matches('>');
    // Only explicit links and inline code can describe an absolute target.
    // Do not accept an authority or normalize a parent component away.
    let absolute = spaces && (value.starts_with("file:///") || value.starts_with('/'));
    let value = if absolute {
        value
            .strip_prefix("file://")
            .unwrap_or(value)
            .strip_prefix('/')?
    } else {
        value
    };
    let value = value.replace('\\', "/");
    let decoded = percent_encoding::percent_decode_str(&value)
        .decode_utf8()
        .ok()?;
    let mut path = if absolute {
        decoded.as_ref()
    } else {
        decoded.strip_prefix("./").unwrap_or(&decoded)
    };
    if let Some((base, fragment)) = path.rsplit_once('#')
        && !fragment.is_empty()
        && fragment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    {
        path = base;
    }
    for _ in 0..2 {
        if let Some((base, line)) = path.rsplit_once(':')
            && !line.is_empty()
            && line.bytes().all(|b| b.is_ascii_digit())
        {
            path = base;
        } else {
            break;
        }
    }
    path = path.trim_end_matches('/');
    if path.is_empty()
        || path.starts_with('~')
        || path.contains('\0')
        || path.contains(':')
        || !spaces && path.chars().any(char::is_whitespace)
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || amplefile_core::is_reserved_path(Path::new(path))
    {
        return None;
    }
    if !path.contains('/') {
        let ext = Path::new(path).extension()?.to_str()?;
        if !EXTENSIONS
            .split_whitespace()
            .any(|e| e.eq_ignore_ascii_case(ext))
        {
            return None;
        }
    }
    Some(if absolute {
        format!("/{path}")
    } else {
        path.into()
    })
}

// Absolute paths must never take the unique-basename fallback. The same
// ownership, visibility and symlink checks run here and again at click time.
fn resolve(
    state: &Path,
    scope: &ConnectedFolder,
    names: &[String],
    cancelled: &AtomicBool,
) -> amplefile_core::CoreResult<HashMap<String, PathBuf>> {
    let (absolute, relative): (Vec<_>, Vec<_>) = names
        .iter()
        .take(MAX_CANDIDATES)
        .cloned()
        .partition(|name| Path::new(name).is_absolute());
    let mut results = amplefile_core::resolve_chat_file_links(state, scope, &relative, cancelled)?;
    let exact = absolute
        .iter()
        .filter_map(|name| {
            let path = Path::new(name).strip_prefix(&scope.root).ok()?;
            (!path.as_os_str().is_empty()).then_some((name, path.to_str()?.to_owned()))
        })
        .collect::<Vec<_>>();
    if !exact.is_empty() && !cancelled.load(Ordering::Relaxed) {
        let paths = exact
            .iter()
            .map(|(_, path)| path.clone())
            .collect::<Vec<_>>();
        let valid = amplefile_core::exact_chat_files(state, scope, &paths)?;
        for (name, path) in exact {
            if valid.contains(&path) {
                results.insert(name.clone(), path.into());
            }
        }
    }
    Ok(results)
}

pub(super) fn mentions(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut found = vec![];
    for token in text.split_whitespace() {
        // split_whitespace returns slices borrowed from this text.
        let start = token.as_ptr() as usize - text.as_ptr() as usize;
        let trimmed = token.trim_start_matches(['(', '[', '{', '"', '\'', '`', '<']);
        let core = trimmed.trim_end_matches([
            ')', ']', '}', '.', ',', ';', ':', '!', '?', '"', '\'', '`', '>',
        ]);
        if let Some(path) = candidate(core, false) {
            let at = start + token.len() - trimmed.len();
            found.push((at..at + core.len(), path));
        }
    }
    found
}
pub(crate) struct FileLinks {
    scope: ConnectedFolder,
    state: PathBuf,
    generation: u64,
    manager: gpui::WeakEntity<FileManager>,
    known: HashSet<String>,
    queue: VecDeque<String>,
    resolved: HashMap<String, PathBuf>,
    working: bool,
    cancelled: Arc<AtomicBool>,
}
impl Drop for FileLinks {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
impl FileLinks {
    pub(super) fn target(&self, path: &str) -> Option<&PathBuf> {
        self.resolved.get(path)
    }
    pub(super) fn request(&mut self, paths: impl Iterator<Item = String>, cx: &mut Context<Self>) {
        for path in paths.take(MAX_CANDIDATES) {
            if self.known.insert(path.clone()) {
                self.queue.push_back(path);
            }
        }
        if self.working || self.queue.is_empty() {
            return;
        }
        self.working = true;
        cx.spawn(async move |this, cx| {
            loop {
                let work = this.update(cx, |s, cx| {
                    if s.queue.is_empty() {
                        s.working = false;
                        return None;
                    }
                    let n = s.queue.len().min(MAX_CANDIDATES);
                    let names = s.queue.drain(..n).collect::<Vec<_>>();
                    let (state, scope, cancelled) =
                        (s.state.clone(), s.scope.clone(), s.cancelled.clone());
                    Some(
                        cx.background_executor()
                            .spawn(async move { resolve(&state, &scope, &names, &cancelled) }),
                    )
                });
                let Ok(Some(work)) = work else { break };
                if let Ok(results) = work.await
                    && !results.is_empty()
                {
                    let _ = this.update(cx, |s, cx| {
                        s.resolved.extend(results);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
    pub(super) fn reveal(
        &self,
        name: String,
        expected: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (state, scope, cancelled, manager, generation) = (
            self.state.clone(),
            self.scope.clone(),
            self.cancelled.clone(),
            self.manager.clone(),
            self.generation,
        );
        cx.spawn_in(w, async move |this, w| {
            let folder_id = scope.id.clone();
            let valid = w
                .background_executor()
                .spawn(async move {
                    resolve(&state, &scope, std::slice::from_ref(&name), &cancelled)
                        .ok()
                        .and_then(|mut paths| paths.remove(&name))
                })
                .await;
            if valid.as_ref() != Some(&expected) {
                let _ = this.update(w, |s, cx| {
                    s.resolved.retain(|_, p| p != &expected);
                    cx.notify();
                });
                return;
            }
            let _ = manager.update_in(w, |v, w, cx| {
                if v.chat.generation == generation
                    && v.nav.folder.as_ref().is_some_and(|f| f.id == folder_id)
                {
                    v.reveal_inspected_file(&expected, w, cx);
                }
            });
        })
        .detach();
    }
}
impl FileManager {
    pub(super) fn reply_file_links(&mut self, cx: &mut Context<Self>) -> Option<Entity<FileLinks>> {
        if self.agent {
            return None;
        }
        let folder = self.nav.folder.as_ref()?;
        if let Some(links) = &self.chat.file_links
            && links.read(cx).generation == self.chat.generation
            && links.read(cx).scope.id == folder.id
        {
            return Some(links.clone());
        }
        let manager = cx.weak_entity();
        let links = cx.new(|_| FileLinks {
            scope: folder.clone(),
            state: self.state.clone(),
            generation: self.chat.generation,
            manager,
            known: Default::default(),
            queue: Default::default(),
            resolved: Default::default(),
            working: false,
            cancelled: Default::default(),
        });
        self.chat.file_links = Some(links.clone());
        Some(links)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_file_urls_are_exact_and_bound_to_the_current_folder() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("state");
        let root = temp.path().join("Stock Check");
        std::fs::create_dir_all(root.join("sub"))?;
        let folder = amplefile_core::Registry::connect(&state, &root)?;
        let root = folder.root.clone();
        std::fs::write(root.join("stock.txt"), "ready")?;
        std::fs::write(root.join("sub/other.txt"), "held")?;
        let outside = temp.path().join("stock.txt");
        std::fs::write(&outside, "outside")?;
        std::os::unix::fs::symlink(&outside, root.join("alias.txt"))?;
        let path = |file: &Path| {
            candidate(url::Url::from_file_path(file).unwrap().as_str(), true).unwrap()
        };
        let stock = path(&root.join("stock.txt"));
        let names = vec![
            stock.clone(),
            path(&root.join("alias.txt")),
            path(&outside),
            path(&root.join("other.txt")),
        ];
        let cancelled = AtomicBool::new(false);
        assert_eq!(
            resolve(&state, &folder, &names, &cancelled)?,
            HashMap::from([(stock, PathBuf::from("stock.txt"))])
        );
        std::fs::remove_file(root.join("stock.txt"))?;
        assert!(resolve(&state, &folder, &names, &cancelled)?.is_empty());
        for bad in [
            "file://host/stock.txt",
            "file:///a/%2e%2e/stock.txt",
            "file:////a/stock.txt",
            "file:///a/.amplefile/stock.txt",
        ] {
            assert_eq!(candidate(bad, true), None, "{bad}");
        }
        Ok(())
    }
    #[test]
    fn matches_release_style_markdown_and_prose_candidates() {
        assert_eq!(
            candidate("./reports/Plan%20Notes.md#L3C2", true).as_deref(),
            Some("reports/Plan Notes.md")
        );
        assert_eq!(
            candidate("items.md:8:1", false).as_deref(),
            Some("items.md")
        );
        for value in [
            "https://example.org/items.md",
            "../../items.md",
            "%2E%2E/items.md",
            "~",
            "/etc/file.md",
            "x/.amplefile/chat.md",
            "word",
            "1.2",
            "bare words.md",
        ] {
            assert_eq!(candidate(value, false), None, "{value}");
        }
        let text = "This folder has (notes.md), then src/über.rs:7.";
        let matches = mentions(text);
        assert_eq!(
            matches
                .iter()
                .map(|(r, a)| (&text[r.clone()], a.as_str()))
                .collect::<Vec<_>>(),
            vec![("notes.md", "notes.md"), ("src/über.rs:7", "src/über.rs")]
        );
    }
}
