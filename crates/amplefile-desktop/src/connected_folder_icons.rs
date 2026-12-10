//! The release's Connected Folder symbol catalog, including legacy names.
pub(super) use amplefile_core::folder_icons::{Icon, groups, resolve};
use amplefile_core::folder_icons::{icon_by_name, icons};
use gpui::{IntoElement, Pixels, Styled, svg};

pub(super) const PAGE_SIZE: usize = 96;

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
        return icons().iter().collect();
    }
    let mut results: Vec<_> = icons()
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

pub(super) fn glyph(
    name: &str,
    filled: bool,
    size: impl Into<Pixels>,
    color: gpui::Rgba,
) -> impl IntoElement {
    let style = if filled { "filled" } else { "regular" };
    svg()
        .path(format!("connected-folder-icons/{style}/{name}"))
        .size(size.into())
        .flex_shrink_0()
        .text_color(color)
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
        for style in ["regular", "filled"] {
            let icons = ["leaf", "cat", "rocket", "document-pdf"].map(|name| {
                let name = resolve(name).unwrap();
                asset(&format!("connected-folder-icons/{style}/{name}")).unwrap()
            });
            assert_eq!(
                icons.iter().collect::<std::collections::HashSet<_>>().len(),
                4
            );
            for svg in icons {
                assert!(resvg::usvg::Tree::from_data(&svg, &Default::default()).is_ok());
            }
        }
    }
}
