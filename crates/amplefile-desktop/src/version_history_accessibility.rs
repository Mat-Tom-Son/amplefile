use super::*;
use crate::history_comparison::{DIFF_VIEW_ROWS, ROW_HEIGHT, TEXT_VIEW_ROWS, TextSource};
use crate::version_history::{
    HistoryDialog, RESTORE_DETAIL, VersionHistory, source_label, version_date,
};
use amplefile_core::EntryKind;
use gpui::{EntityId, SharedString};

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) enum Control {
    Close,
    AcceptRestore,
    Back,
    RetryVersions,
    Compare(String),
    Restore(String),
    Undo,
    Target(Option<String>),
    CompareAgain,
    Technical,
    Text(TextSource),
    DiffPage(usize),
    TextPage(TextSource, usize),
}

pub(super) fn selected_file(view: &FileManager) -> Option<&Path> {
    if view.selected.len() != 1 {
        return None;
    }
    let path = view.selected.first()?;
    let entry = view.entries.get(view.cursor?)?;
    if &entry.path != path || entry.kind != EntryKind::File {
        return None;
    }
    view.version_history_folder(path)?;
    Some(path)
}

pub(super) fn dialog(
    owner: EntityId,
    history: HistoryDialog,
    title: SharedString,
    tree: &mut Contents,
    window: &mut Node,
    cx: &App,
) {
    let mut dialog = Node::new(Role::Dialog);
    dialog.set_label(title.as_str());
    dialog.set_modal();
    match history {
        HistoryDialog::Versions(view) => {
            if let Some(view) = view.upgrade() {
                let history = view.read(cx);
                tree.text(
                    &mut dialog,
                    "versions-path",
                    history.path.display().to_string(),
                );
                if let Some(error) = &history.error {
                    tree.text(&mut dialog, "versions-error", error.clone());
                }
                if let Some(notice) = &history.notice {
                    tree.text(&mut dialog, "versions-notice", notice.clone());
                    if history.undo.is_some() && !history.busy {
                        button(owner, tree, &mut dialog, "Undo", Control::Undo);
                    }
                }
                if let Some(version) = &history.comparison_version {
                    comparison(owner, history, version, tree, &mut dialog);
                } else {
                    versions(owner, history, tree, &mut dialog);
                }
                if !history.busy {
                    button(
                        owner,
                        tree,
                        &mut dialog,
                        "Close Version History",
                        Control::Close,
                    );
                }
            }
        }
        HistoryDialog::Restore(_) => {
            tree.text(&mut dialog, "restore-version-detail", RESTORE_DETAIL);
            button(owner, tree, &mut dialog, "Cancel", Control::Close);
            button(owner, tree, &mut dialog, "Restore", Control::AcceptRestore);
        }
    }
    let key = id(("version-dialog", title.as_str()));
    tree.focus = key;
    window.push_child(key);
    tree.rows.push((key, dialog));
}

fn versions(owner: EntityId, history: &VersionHistory, tree: &mut Contents, dialog: &mut Node) {
    let versions = match &history.versions {
        None => return tree.text(dialog, "version-list-status", "Loading versions"),
        Some(Err(error)) => {
            tree.text(
                dialog,
                "version-list-status",
                format!("Couldn’t load versions. {error}"),
            );
            return button(owner, tree, dialog, "Try Again", Control::RetryVersions);
        }
        Some(Ok(versions)) if versions.is_empty() => {
            return tree.text(dialog, "version-list-status", "No saved versions.");
        }
        Some(Ok(versions)) => versions,
    };
    for version in versions {
        let date = version_date(version);
        let checkpoint = &version.checkpoint_id;
        tree.text(
            dialog,
            ("history-version", checkpoint),
            format!(
                "{date} · {} · {}",
                places::bytes(version.size_bytes),
                source_label(version)
            ),
        );
        if !history.busy {
            button(
                owner,
                tree,
                dialog,
                format!("Compare version from {date}"),
                Control::Compare(checkpoint.clone()),
            );
            button(
                owner,
                tree,
                dialog,
                format!("Restore version from {date}"),
                Control::Restore(checkpoint.clone()),
            );
        }
    }
}

fn comparison(
    owner: EntityId,
    history: &VersionHistory,
    version: &amplefile_core::FileVersion,
    tree: &mut Contents,
    dialog: &mut Node,
) {
    let mut section = Node::new(Role::Group);
    section.set_label("Compare Versions");
    button(owner, tree, &mut section, "Back to Versions", Control::Back);
    tree.text(
        &mut section,
        "version-source",
        format!("Version from {}", version_date(version)),
    );

    let others = history.comparison_targets(version);
    if others.is_empty() {
        tree.text(
            &mut section,
            "compare-current-file",
            "Compared with the current file",
        );
    } else {
        let mut targets = Node::new(Role::RadioGroup);
        targets.set_label("Compare With");
        for (checkpoint, label) in std::iter::once((None, "Current File".to_owned())).chain(others)
        {
            let chosen = checkpoint == history.comparison_target;
            let (key, mut node) = tree.node(
                &mut targets,
                Role::RadioButton,
                label,
                Target::VersionHistory(owner, Control::Target(checkpoint)),
                &[Action::Click],
            );
            node.set_toggled(if chosen {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            });
            tree.rows.push((key, node));
        }
        let key = id("comparison-targets");
        section.push_child(key);
        tree.rows.push((key, targets));
    }

    match &history.comparison_result {
        None => tree.text(&mut section, "compare-status", "Comparing Versions…"),
        Some(Err(error)) => {
            tree.text(&mut section, "compare-status", error.to_string());
            button(
                owner,
                tree,
                &mut section,
                "Try Again",
                Control::CompareAgain,
            );
        }
        Some(Ok(result)) => {
            let saved_target = history.comparison_target.is_some();
            for (i, line) in result.result_lines(saved_target).into_iter().enumerate() {
                tree.text(&mut section, ("comparison-result", i), line);
            }
            button(
                owner,
                tree,
                &mut section,
                "Compare Again",
                Control::CompareAgain,
            );
            let range = visible_rows(&history.diff_scroll, result.row_count(), DIFF_VIEW_ROWS);
            let start = range.start;
            let end = range.end;
            for i in range {
                tree.text(&mut section, ("diff-row", i), result.diff_row(i));
            }
            if start > 0 {
                button(
                    owner,
                    tree,
                    &mut section,
                    "Previous Difference Lines",
                    Control::DiffPage(start.saturating_sub(DIFF_VIEW_ROWS)),
                );
            }
            if end < result.row_count() {
                button(
                    owner,
                    tree,
                    &mut section,
                    "Next Difference Lines",
                    Control::DiffPage(end),
                );
            }
            let (key, mut details) = tree.node(
                &mut section,
                Role::DisclosureTriangle,
                "Technical Details",
                Target::VersionHistory(owner, Control::Technical),
                &[Action::Click],
            );
            details.set_expanded(history.technical);
            tree.rows.push((key, details));
            if history.technical {
                for (i, line) in result.technical_lines(saved_target).into_iter().enumerate() {
                    tree.text(&mut section, ("technical-detail", i), line);
                }
                for (source, label, text) in result.text_sources(saved_target) {
                    let scroll = &history.text_scroll[source as usize];
                    let (key, mut control) = tree.node(
                        &mut section,
                        Role::DisclosureTriangle,
                        label,
                        Target::VersionHistory(owner, Control::Text(source)),
                        &[Action::Click],
                    );
                    control.set_expanded(scroll.is_some());
                    tree.rows.push((key, control));
                    if let Some(scroll) = scroll {
                        let range = visible_rows(scroll, text.row_count(), TEXT_VIEW_ROWS);
                        let start = range.start;
                        let end = range.end;
                        for i in range {
                            tree.text(&mut section, ("history-text-row", source, i), text.row(i));
                        }
                        if start > 0 {
                            button(
                                owner,
                                tree,
                                &mut section,
                                format!("Previous Lines in {label}"),
                                Control::TextPage(source, start.saturating_sub(TEXT_VIEW_ROWS)),
                            );
                        }
                        if end < text.row_count() {
                            button(
                                owner,
                                tree,
                                &mut section,
                                format!("Next Lines in {label}"),
                                Control::TextPage(source, end),
                            );
                        }
                    }
                }
            }
        }
    }
    let key = id("compare-versions");
    dialog.push_child(key);
    tree.rows.push((key, section));
}

fn button(
    owner: EntityId,
    tree: &mut Contents,
    parent: &mut Node,
    label: impl Into<Box<str>>,
    control: Control,
) {
    tree.button(parent, label, Target::VersionHistory(owner, control));
}

fn visible_rows(
    scroll: &UniformListScrollHandle,
    count: usize,
    page: usize,
) -> std::ops::Range<usize> {
    let scroll = scroll.0.borrow();
    let top = scroll
        .deferred_scroll_to_item
        .as_ref()
        .map(|item| item.item_index)
        .unwrap_or_else(|| (-f32::from(scroll.base_handle.offset().y) / ROW_HEIGHT) as usize);
    let start = top.min(count.saturating_sub(page));
    start..(start + page).min(count)
}

pub(super) fn act(owner: EntityId, control: Control, w: &mut Window, cx: &mut App) {
    use Control::*;
    let Some((active, history, _)) = crate::dialog::current_history(w, cx) else {
        return;
    };
    if active != owner {
        return;
    }
    match (history, control) {
        (HistoryDialog::Restore(confirmation), AcceptRestore) => {
            crate::dialog::accept_history(confirmation.entity_id(), w, cx)
        }
        (HistoryDialog::Restore(confirmation), Close) => {
            crate::dialog::close_owned(confirmation.entity_id(), w, cx)
        }
        (HistoryDialog::Versions(view), control) => {
            let _ = view.update(cx, |history, cx| {
                if history.busy {
                    return;
                }
                match control {
                    Close => crate::dialog::close_owned(cx.entity_id(), w, cx),
                    Back => {
                        history.back_to_versions(cx);
                    }
                    RetryVersions => history.read(cx),
                    Compare(ref checkpoint) | Restore(ref checkpoint) => {
                        let found = history
                            .versions
                            .as_ref()
                            .and_then(|result| result.as_ref().ok())
                            .and_then(|versions| {
                                versions
                                    .iter()
                                    .find(|item| &item.checkpoint_id == checkpoint)
                            })
                            .cloned();
                        if let Some(version) = found {
                            if matches!(control, Restore(_)) {
                                history.confirm(&version, w, cx);
                            } else {
                                history.show_comparison(version, cx);
                            }
                        }
                    }
                    Undo => {
                        if let Some(token) = history.undo {
                            history.undo_restore(token, w, cx);
                        }
                    }
                    Target(target) => history.set_comparison_target(target, cx),
                    CompareAgain => history.compare(cx),
                    Technical => history.toggle_technical(cx),
                    DiffPage(index) => {
                        history
                            .diff_scroll
                            .scroll_to_item_strict(index, gpui::ScrollStrategy::Top);
                        cx.notify();
                    }
                    Text(source) => history.toggle_text(source, cx),
                    TextPage(source, index) => {
                        if let Some(scroll) = &history.text_scroll[source as usize] {
                            scroll.scroll_to_item_strict(index, gpui::ScrollStrategy::Top);
                            cx.notify();
                        }
                    }
                    AcceptRestore => {}
                }
            });
        }
        _ => {}
    }
}
