use super::{Placement, *};
use crate::appearance::theme::Color;
use crate::menus::{PopupMenu, PopupMenuItem};
use crate::semantics;
use crate::{controls::Button, dialog::FileDialog};
use accesskit::Role;
use amplefile_core::{ConflictChoice, ConflictPolicy, InsideChoice};
use amplefile_desktop::ui::{icons, tokens};
use chrono::{DateTime, Local};
use gpui::{KeyBinding, actions};
use gpui_component::{ActiveTheme, Selectable, StyledExt, h_flex, v_flex};
use serde::Deserialize;

actions!(transfer_conflicts, [KeepBoth]);

pub(crate) fn bind(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("enter", KeepBoth, Some("TransferConflict"))]);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    kind: String,
    size_bytes: Option<u64>,
    modified_at: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Conflict {
    key: String,
    name: String,
    source: Item,
    existing: Item,
    can_merge: bool,
    inside_clashes: Option<usize>,
}

#[derive(Deserialize)]
struct Review {
    token: String,
    conflicts: Vec<Conflict>,
}

#[derive(Default)]
struct Decisions {
    cursor: usize,
    all: bool,
    inside: InsideChoice,
    policy: ConflictPolicy,
}

impl Decisions {
    fn answer(&mut self, conflict: &Conflict, choice: ConflictChoice, count: usize) -> bool {
        self.policy.items.insert(conflict.key.clone(), choice);
        if choice == ConflictChoice::Merge {
            self.policy
                .inside_items
                .insert(conflict.key.clone(), self.inside);
            if self.all {
                self.policy.inside = Some(self.inside);
            }
        }
        if self.all {
            self.policy.apply = Some(choice);
        }
        self.cursor += 1;
        self.inside = InsideChoice::KeepBoth;
        self.all || self.cursor == count
    }
}

struct Conflicts {
    placement: Option<Placement>,
    destination_name: String,
    review: Review,
    decisions: Decisions,
    manager: WeakEntity<FileManager>,
    focus: FocusHandle,
}

impl Conflicts {
    fn answer(&mut self, choice: ConflictChoice, w: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.review.conflicts.get(self.decisions.cursor) else {
            return;
        };
        if self
            .decisions
            .answer(current, choice, self.review.conflicts.len())
        {
            self.finish(w, cx);
        } else {
            self.focus.focus(w);
            cx.notify();
        }
    }

    fn finish(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(placement) = self.placement.take() else {
            return;
        };
        let manager = self.manager.clone();
        crate::dialog::close(w, cx);
        let policy = match serde_json::to_value(&self.decisions.policy) {
            Ok(policy) => policy,
            Err(error) => {
                let _ = manager.update(cx, |m, cx| {
                    m.error = Some(error.to_string());
                    cx.notify();
                });
                return;
            }
        };
        let selection = placement.clipboard().cloned();
        let moved = placement.moved_selection();
        let action = placement.place(&self.review.token, Some(policy));
        if let Some(expected) = selection {
            let read = crate::file_clipboard::read(cx);
            w.spawn(cx, async move |w| {
                let selected = read.await;
                let _ = w.update(|w, cx| {
                    manager.update(cx, |m, cx| {
                        match selected {
                            Ok(current) if current.still_matches(&expected) => {
                                m.window_action_for_selection(action, moved, w, cx)
                            }
                            Ok(_) => m.error = Some("The clipboard changed. Paste again.".into()),
                            Err(e) => m.error = Some(e.to_string()),
                        }
                        cx.notify();
                    })
                });
            })
            .detach();
        } else {
            let _ = manager.update(cx, |m, cx| m.window_action(action, w, cx));
        }
    }
}

const CHOICES: [(ConflictChoice, &str); 4] = [
    (ConflictChoice::KeepBoth, "Keep Both"),
    (ConflictChoice::Skip, "Skip"),
    (ConflictChoice::Replace, "Replace"),
    (ConflictChoice::Merge, "Merge"),
];
const INSIDE: [(InsideChoice, &str); 3] = [
    (InsideChoice::KeepBoth, "Keep Both"),
    (InsideChoice::Skip, "Skip"),
    (InsideChoice::Replace, "Replace"),
];

fn hint(choice: ConflictChoice, folder: bool) -> &'static str {
    match choice {
        ConflictChoice::KeepBoth => "Keep both: the new item gets a name with “copy”.",
        ConflictChoice::Skip => "Leave the item that is already there, and don’t bring this one.",
        ConflictChoice::Merge => {
            "Put the folder’s items into the folder that is already there. Items inside with the same name follow the choice above."
        }
        ConflictChoice::Replace if folder => {
            "Replace the folder that is already there, and everything in it."
        }
        ConflictChoice::Replace => "Replace the item that is already there.",
    }
}

fn grouped_count(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn inside_caption(conflict: &Conflict) -> Option<String> {
    if !conflict.can_merge || conflict.inside_clashes == Some(0) {
        return None;
    }
    Some(match conflict.inside_clashes {
        None => "Items inside with the same names, if merged:".into(),
        Some(1) => "1 item inside with the same name, if merged:".into(),
        Some(count) => format!(
            "{} items inside with the same name, if merged:",
            grouped_count(count)
        ),
    })
}

fn item_line(item: &Item, now: DateTime<Local>) -> String {
    let kind = match item.kind.as_str() {
        "file" => "A file",
        "folder" => "A folder",
        "link" => "A link",
        _ => "An item",
    };
    let size = item
        .size_bytes
        .filter(|_| item.kind != "link")
        .map_or_else(String::new, |size| {
            if size < 1000 {
                format!(", {size} {}", if size == 1 { "byte" } else { "bytes" })
            } else {
                format!(", {}", decimal_bytes(size))
            }
        });
    let date = DateTime::parse_from_rfc3339(&item.modified_at)
        .map(|date| places::friendly_date(date.with_timezone(&Local), now))
        .unwrap_or_else(|_| "--".to_owned());
    format!("{kind}{size}, modified {date}")
}

fn decimal_bytes(size: u64) -> String {
    let mut value = size as f64 / 1000.;
    let mut units = ["KB", "MB", "GB", "TB"].into_iter().peekable();
    while let Some(unit) = units.next() {
        if value < 1000. || units.peek().is_none() {
            return if value >= 100. {
                format!("{:.0} {unit}", value.round())
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1000.;
    }
    format!("{size} bytes")
}

impl Render for Conflicts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(conflict) = self.review.conflicts.get(self.decisions.cursor) else {
            return div().into_any_element();
        };
        let Some(placement) = &self.placement else {
            return div().into_any_element();
        };
        let folder = conflict.existing.kind == "folder";
        let verb = match placement {
            Placement::Transfer { cut: false, .. } => "Copying",
            Placement::Transfer { cut: true, .. } => "Moving",
            Placement::Extract(_) => "From Archive",
        };
        let now = Local::now();
        let item = |title, file| {
            h_flex()
                .gap_2()
                .justify_between()
                .child(title)
                .child(item_line(file, now))
        };
        let remaining = self.review.conflicts.len() - self.decisions.cursor;
        let heading = format!(
            "“{}” already exists in {}",
            conflict.name, self.destination_name
        );
        let detail = if folder {
            "Replace removes the existing folder and everything in it."
        } else {
            "Keep Both gives the incoming item a new name."
        };
        let mut body = v_flex()
            .gap(px(12.))
            .px(px(20.))
            .pt(px(18.))
            .pb(px(20.))
            .text_size(px(crate::appearance::text_size()))
            .bg(crate::appearance::rgb(Color::Card))
            .rounded(crate::appearance::theme::DIALOG_RADIUS)
            .text_color(crate::appearance::rgb(Color::Text))
            .child(semantics::text(
                "conflict-item",
                heading.clone(),
                div().font_semibold().child(heading.clone()),
            ))
            .child(
                div()
                    .text_color(crate::appearance::rgb(Color::TextMuted))
                    .child(detail),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(item("Existing Item", &conflict.existing))
                    .child(item(verb, &conflict.source)),
            );

        if let Some(caption) = inside_caption(conflict) {
            let selected = INSIDE
                .iter()
                .find(|(choice, _)| *choice == self.decisions.inside)
                .map_or("Keep Both", |(_, label)| *label);
            let view = cx.weak_entity();
            body = body.child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(caption.clone())
                    .child(
                        Button::new("inside-conflicts")
                            .compact()
                            .label(selected)
                            .child(icons::glyph("chevron-down", tokens::SPACE_12))
                            .dropdown_menu(caption, move |mut menu: PopupMenu, _, _| {
                                for (choice, label) in INSIDE {
                                    let view = view.clone();
                                    menu = menu.entry(PopupMenuItem::new(label).on_click(
                                        move |_, _, cx| {
                                            let _ = view.update(cx, |s, cx| {
                                                s.decisions.inside = choice;
                                                cx.notify();
                                            });
                                        },
                                    ));
                                }
                                menu
                            }),
                    ),
            );
        }

        if remaining > 1 {
            body = body.child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("apply-conflicts")
                            .accessible_as(
                                Role::CheckBox,
                                format!("Apply to all {remaining} items with the same name"),
                            )
                            .compact()
                            .selected(self.decisions.all)
                            .child(icons::glyph(
                                if self.decisions.all {
                                    "checkbox-checked"
                                } else {
                                    "checkbox-unchecked"
                                },
                                tokens::ICON,
                            ))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.decisions.all = !s.decisions.all;
                                cx.notify();
                            })),
                    )
                    .child(format!("Apply to all {remaining} items with the same name")),
            );
        }

        let mut footer = h_flex()
            .gap_2()
            .child(
                Button::new("stop-transfer")
                    .accessible()
                    .compact()
                    .label("Stop")
                    .on_click(|_, w, cx| crate::dialog::close(w, cx)),
            )
            .child(div().flex_1());
        for (choice, label) in CHOICES {
            if choice == ConflictChoice::Merge && !conflict.can_merge {
                continue;
            }
            let primary = choice == ConflictChoice::KeepBoth;
            let button = Button::new(label)
                .accessible()
                .compact()
                .label(label)
                .tooltip(hint(choice, folder))
                .when(primary, |button| {
                    button.primary().accessible_focus(self.focus.clone())
                })
                .on_click(cx.listener(move |s, _, w, cx| s.answer(choice, w, cx)));
            footer = footer.child(
                div()
                    .id(label)
                    .when(primary, |d| {
                        d.key_context("TransferConflict")
                            .track_focus(&self.focus)
                            .rounded(px(6.))
                            .focus(|style| style.border_1().border_color(cx.theme().ring))
                            .on_action(cx.listener(|s, _: &KeepBoth, w, cx| {
                                s.answer(ConflictChoice::KeepBoth, w, cx);
                                cx.stop_propagation();
                            }))
                    })
                    .child(button),
            );
        }
        semantics::Description::new("transfer-conflict", Role::Dialog, heading)
            .properties(|node| node.set_description(detail))
            .modal()
            .wrap(div().child(body.child(footer)))
            .into_any_element()
    }
}

pub(super) fn open(
    placement: Placement,
    destination_name: String,
    review: Value,
    manager: WeakEntity<FileManager>,
    w: &mut Window,
    cx: &mut App,
) -> serde_json::Result<()> {
    let review = serde_json::from_value::<Review>(review)?;
    let view = cx.new(|cx| Conflicts {
        placement: Some(placement),
        destination_name,
        review,
        decisions: Decisions::default(),
        manager,
        focus: cx.focus_handle(),
    });
    FileDialog::new("File Conflict", {
        let view = view.clone();
        move || view.clone()
    })
    .custom_sheet(520.)
    .show(w, cx);
    w.defer(cx, move |w, cx| view.read(cx).focus.focus(w));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_keep_earlier_answers_and_apply_merge_to_remaining_conflicts() {
        let mut review: Review = serde_json::from_value(serde_json::json!({
            "token":"fixture", "conflicts":[
                {"key":"one","name":"one","source":{"kind":"file","modifiedAt":""},"existing":{"kind":"file","modifiedAt":""},"canMerge":false},
                {"key":"two","name":"two","source":{"kind":"folder","modifiedAt":""},"existing":{"kind":"folder","modifiedAt":""},"canMerge":true,"insideClashes":null},
                {"key":"three","name":"three","source":{"kind":"folder","modifiedAt":""},"existing":{"kind":"folder","modifiedAt":""},"canMerge":true,"insideClashes":0}
            ]
        })).unwrap();
        let mut decisions = Decisions::default();
        assert!(!decisions.answer(&review.conflicts[0], ConflictChoice::Skip, 3));
        assert_eq!(decisions.cursor, 1);
        assert_eq!(
            inside_caption(&review.conflicts[1]).as_deref(),
            Some("Items inside with the same names, if merged:")
        );
        assert!(inside_caption(&review.conflicts[2]).is_none());
        review.conflicts[2].inside_clashes = Some(12345);
        assert_eq!(
            inside_caption(&review.conflicts[2]).as_deref(),
            Some("12,345 items inside with the same name, if merged:")
        );
        decisions.all = true;
        decisions.inside = InsideChoice::Replace;
        assert!(decisions.answer(&review.conflicts[1], ConflictChoice::Merge, 3));
        assert_eq!(decisions.policy.items["one"], ConflictChoice::Skip);
        assert_eq!(decisions.policy.apply, Some(ConflictChoice::Merge));
        assert_eq!(decisions.policy.inside, Some(InsideChoice::Replace));
    }
}
