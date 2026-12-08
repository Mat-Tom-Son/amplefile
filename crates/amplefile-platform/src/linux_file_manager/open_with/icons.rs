use super::{Desktop, read_only, read_text, setting};
use std::{
    collections::HashSet,
    env,
    path::{Component, Path, PathBuf},
    process::Command,
};

const GROUP: &str = "Icon Theme";

pub(super) struct Theme {
    bases: Vec<PathBuf>,
    themes: Vec<(String, String)>,
    pixmaps: Vec<PathBuf>,
}

fn component(s: &str) -> bool {
    matches!(
        Path::new(s).components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(_)]
    ) && !s.contains('/')
}

fn names(s: Option<&str>) -> impl Iterator<Item = &str> {
    s.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

impl Theme {
    pub(super) fn current(desktop: &Desktop) -> Self {
        let bases: Vec<_> = std::iter::once(desktop.home.join(".icons"))
            .chain(desktop.data.iter().map(|dir| dir.join("icons")))
            .collect();
        let gtk = desktop.config.iter().find_map(|dir| {
            ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"]
                .into_iter()
                .find_map(|name| {
                    let text = read_text(&dir.join(name), 1024 * 1024)?;
                    setting(&text, "Settings", "gtk-icon-theme-name").map(str::to_owned)
                })
        });
        let current = env::var("XDG_ICON_THEME")
            .ok()
            .or_else(|| {
                let mut command = Command::new("gsettings");
                command.args(["get", "org.gnome.desktop.interface", "icon-theme"]);
                read_only(command).map(|s| s.trim().trim_matches('\'').to_owned())
            })
            .filter(|name| component(name))
            .or(gtk)
            .unwrap_or_else(|| "hicolor".into());
        let mut theme = Self {
            bases,
            themes: Vec::new(),
            pixmaps: desktop.data.iter().map(|dir| dir.join("pixmaps")).collect(),
        };
        let mut visited = HashSet::new();
        theme.load(&current, &mut visited);
        theme.load("hicolor", &mut visited);
        theme
    }

    fn load(&mut self, name: &str, visited: &mut HashSet<String>) {
        if !component(name) || visited.len() >= 32 || !visited.insert(name.into()) {
            return;
        }
        if let Some(index) = self
            .bases
            .iter()
            .find_map(|dir| read_text(&dir.join(name).join("index.theme"), 1024 * 1024))
        {
            let parents: Vec<_> = names(setting(&index, GROUP, "Inherits"))
                .map(str::to_owned)
                .collect();
            self.themes.push((name.into(), index));
            for parent in parents.iter().filter(|p| p.as_str() != "hicolor") {
                self.load(parent, visited);
            }
        }
    }

    pub(super) fn icon(&self, icon: &str) -> Option<PathBuf> {
        let path = Path::new(icon);
        let formats = ["png", "svg", "xpm"];
        if path.is_absolute() {
            return (path.is_file()
                && path
                    .extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(|v| formats.contains(&v)))
            .then(|| path.into());
        }
        if !component(icon) {
            return None;
        }
        let files = formats.map(|ext| format!("{icon}.{ext}"));
        let find = |dir: &Path| {
            files
                .iter()
                .map(|file| dir.join(file))
                .find(|p| p.is_file())
        };
        for (theme, index) in &self.themes {
            let directories = names(setting(index, GROUP, "Directories")).chain(names(setting(
                index,
                GROUP,
                "ScaledDirectories",
            )));
            let mut ranked: Vec<_> = directories
                .filter(|path| {
                    Path::new(path)
                        .components()
                        .all(|c| matches!(c, Component::Normal(_)))
                })
                .map(|directory| {
                    let number = |key, fallback: i32| {
                        setting(index, directory, key)
                            .and_then(|v| v.parse::<i32>().ok())
                            .filter(|v| (0..=8192).contains(v))
                            .unwrap_or(fallback)
                    };
                    let size = number("Size", 16);
                    let scale = number("Scale", 1);
                    let (min, max) = match setting(index, directory, "Type") {
                        Some("Fixed") => (size, size),
                        Some("Scalable") => (number("MinSize", size), number("MaxSize", size)),
                        _ => {
                            let threshold = number("Threshold", 2);
                            (size - threshold, size + threshold)
                        }
                    };
                    let distance = (min * scale - 16).max(16 - max * scale).max(0);
                    ((scale != 1 || distance != 0, distance), directory)
                })
                .collect();
            ranked.sort_by_key(|(rank, _)| *rank);
            for (_, directory) in ranked {
                if let Some(path) = self
                    .bases
                    .iter()
                    .find_map(|dir| find(&dir.join(theme).join(directory)))
                {
                    return Some(path);
                }
            }
        }
        self.bases
            .iter()
            .chain(&self.pixmaps)
            .find_map(|dir| find(dir))
    }
}
