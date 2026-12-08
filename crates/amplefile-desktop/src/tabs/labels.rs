use std::path::{Path, PathBuf};

fn parents(path: &Path) -> Vec<String> {
    path.parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .filter_map(|parent| parent.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

pub(super) fn tab_label(index: usize, names: &[String], paths: &[Option<PathBuf>]) -> String {
    let name = &names[index];
    let Some(path) = &paths[index] else {
        return name.clone();
    };
    let ancestors = parents(path);
    let unique_depth = names
        .iter()
        .enumerate()
        .filter(|(other, label)| {
            *label == name && paths[*other].as_ref().is_some_and(|p| p != path)
        })
        .filter_map(|(other, _)| paths[other].as_deref())
        .map(|other| {
            ancestors
                .iter()
                .zip(parents(other))
                .take_while(|(left, right)| *left == right)
                .count()
                + 1
        })
        .max()
        .unwrap_or_default();
    if unique_depth == 0 {
        return name.clone();
    }
    let qualifier = ancestors
        .iter()
        .take(unique_depth)
        .rev()
        .cloned()
        .collect::<Vec<_>>();
    if qualifier.is_empty() {
        name.clone()
    } else {
        format!("{name} — {}", qualifier.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_named_tabs_use_the_minimum_ancestry_that_distinguishes_their_paths() {
        let paths = [
            "/Lab/Notes",
            "/Work/Notes",
            "/Other/Lab/Notes",
            "/Lab/Notes",
        ]
        .map(|path| Some(PathBuf::from(path)));
        let names = [
            "Notes".into(),
            "Notes".into(),
            "Notes".into(),
            "Notes".into(),
        ];
        assert_eq!(tab_label(0, &names, &paths[..],), "Notes — Lab");
        assert_eq!(tab_label(1, &names, &paths[..],), "Notes — Work");
        assert_eq!(tab_label(2, &names, &paths[..],), "Notes — Other/Lab");
        assert_eq!(tab_label(3, &names, &paths[..],), "Notes — Lab");
        assert_eq!(tab_label(0, &names[..2], &paths[..2]), "Notes — Lab");
    }
}
