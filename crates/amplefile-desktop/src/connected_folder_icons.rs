//! The release's Connected Folder symbol catalog, including legacy names.
use gpui::{IntoElement, Styled, px, svg};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

pub(super) const PAGE_SIZE: usize = 96;

#[derive(Deserialize)]
pub(super) struct Icon {
    pub name: String,
    pub label: String,
    aliases: Vec<String>,
    keywords: Vec<String>,
    regular: Vec<String>,
    filled: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct Group {
    pub id: String,
    pub label: String,
    names: Vec<String>,
}

#[derive(Deserialize)]
struct Catalog {
    groups: Vec<Group>,
    icons: Vec<Icon>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/connected-folder-icons.json"))
            .expect("The bundled Connected Folder icon catalog is valid")
    })
}

pub(super) fn groups() -> &'static [Group] {
    &catalog().groups
}

fn names() -> &'static HashMap<&'static str, &'static Icon> {
    static NAMES: OnceLock<HashMap<&'static str, &'static Icon>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = HashMap::new();
        for icon in &catalog().icons {
            names.insert(icon.name.as_str(), icon);
            for alias in &icon.aliases {
                names.insert(alias.as_str(), icon);
            }
        }
        names
    })
}

pub(super) fn resolve(name: &str) -> Option<&'static str> {
    names()
        .get(name.trim().to_ascii_lowercase().as_str())
        .map(|icon| icon.name.as_str())
}

fn icon_by_name(name: &str) -> Option<&'static Icon> {
    catalog().icons.iter().find(|icon| icon.name == name)
}

pub(super) fn search(query: &str, group: &str) -> Vec<&'static Icon> {
    let query = query.to_lowercase();
    let tokens: Vec<_> = query.split_whitespace().collect();
    if tokens.is_empty() {
        if let Some(group) = groups().iter().find(|g| g.id == group && group != "all") {
            return group
                .names
                .iter()
                .filter_map(|name| icon_by_name(name))
                .collect();
        }
        return catalog().icons.iter().collect();
    }
    let mut results: Vec<_> = catalog()
        .icons
        .iter()
        .filter_map(|icon| {
            let values: Vec<_> = [&icon.name, &icon.label]
                .into_iter()
                .chain(&icon.aliases)
                .chain(&icon.keywords)
                .map(|s| s.to_lowercase())
                .collect();
            let words: Vec<_> = values
                .iter()
                .flat_map(|word| word.split(|c: char| !c.is_ascii_alphanumeric()))
                .filter(|word| !word.is_empty())
                .collect();
            let score: Option<usize> = tokens
                .iter()
                .map(|token| {
                    let token = *token;
                    if values.iter().any(|v| v == token) || words.contains(&token) {
                        Some(0)
                    } else if values
                        .iter()
                        .map(String::as_str)
                        .chain(words.iter().copied())
                        .any(|v| v.starts_with(token))
                    {
                        Some(1)
                    } else {
                        values.iter().any(|v| v.contains(token)).then_some(2)
                    }
                })
                .sum();
            score.map(|score| (score, icon))
        })
        .collect();
    results.sort_by_key(|(score, _)| *score);
    results.into_iter().map(|(_, icon)| icon).collect()
}

pub(super) fn glyph(name: &str, filled: bool, size: f32, color: u32) -> impl IntoElement {
    let style = if filled { "filled" } else { "regular" };
    svg()
        .path(format!("connected-folder-icons/{style}/{name}"))
        .size(px(size))
        .flex_shrink_0()
        .text_color(crate::appearance::rgb(color))
}

pub(super) fn asset(path: &str) -> Option<Vec<u8>> {
    let (style, name) = path
        .strip_prefix("connected-folder-icons/")?
        .split_once('/')?;
    let icon = icon_by_name(name)?;
    let paths = if style == "filled" {
        &icon.filled
    } else {
        &icon.regular
    };
    let mut svg = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">"#);
    for path in paths {
        svg.push_str(&format!(r#"<path d="{path}"/>"#));
    }
    svg.push_str("</svg>");
    Some(svg.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_icon_search_ranks_names_and_matches_all_words() {
        let names = |query: &str, group: &str| {
            search(query, group)
                .into_iter()
                .map(|icon| icon.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            &names("", "popular")[..4],
            ["folder", "briefcase", "notebook", "star"]
        );
        assert_eq!(names("", "all").len(), 223);
        assert_eq!(names("  GIT   branch ", "nature")[0], "branch");
        assert_eq!(names("pouring coffee", "all"), Vec::<&str>::new());
        assert!(names("cafe", "all").contains(&"coffee"));
        assert_eq!(resolve(" archive-restore "), Some("archive"));
        assert!(asset("connected-folder-icons/filled/coffee").is_some());
    }
}
