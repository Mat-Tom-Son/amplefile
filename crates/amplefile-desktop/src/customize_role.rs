use super::*;
use crate::{
    semantics,
    views::{caption, column, row},
};
use amplefile_desktop::ui::{icons, tokens};

const ROLE_NOTE: &str = "What this folder is for. Other Workers and the AmpleFile Agent read it to decide what to send here. It’s saved in the folder, so it goes wherever the folder goes.";
const LISTS: [&str; 3] = ["Ask It For", "Produces", "Accepts"];
const PURPOSE_LIMIT: usize = 280;
const ENTRY_LIMIT: usize = 140;
const LIST_LIMIT: usize = 8;

pub(super) struct Draft {
    purpose: Entity<InputState>,
    entries: [Vec<Entity<InputState>>; 3],
}

fn field(
    value: String,
    placeholder: &'static str,
    limit: usize,
    w: &mut Window,
    cx: &mut Context<Customize>,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        InputState::new(w, cx)
            .default_value(value)
            .placeholder(placeholder)
            .validate(move |text, _| text.encode_utf16().count() <= limit)
    });
    cx.observe(&input, |_, _, cx| cx.notify()).detach();
    input
}

impl Draft {
    fn new(role: &RoleFields, w: &mut Window, cx: &mut Context<Customize>) -> Self {
        Self {
            purpose: field(
                role.purpose.clone().unwrap_or_default(),
                "What is this folder for?",
                PURPOSE_LIMIT,
                w,
                cx,
            ),
            entries: [&role.ask_for, &role.produces, &role.accepts].map(|list| {
                list.iter()
                    .flatten()
                    .cloned()
                    .map(|text| field(text, "", ENTRY_LIMIT, w, cx))
                    .collect()
            }),
        }
    }

    pub(super) fn fields(&self, cx: &App) -> RoleFields {
        let values = |index: usize| {
            self.entries[index]
                .iter()
                .map(|input| input.read(cx).value().trim().to_owned())
                .filter(|text| !text.is_empty())
                .collect()
        };
        RoleFields {
            purpose: Some(self.purpose.read(cx).value().trim().to_owned()),
            ask_for: Some(values(0)),
            produces: Some(values(1)),
            accepts: Some(values(2)),
        }
    }

    pub(super) fn has_focused_field(&self, w: &Window, cx: &App) -> bool {
        std::iter::once(&self.purpose)
            .chain(self.entries.iter().flatten())
            .any(|input| input.read(cx).focus_handle(cx).is_focused(w))
    }
}

pub(super) fn info_note(id: &'static str, label: &'static str, text: &'static str) -> Button {
    Button::new(id)
        .compact()
        .ghost()
        .child(icons::glyph("info", tokens::SMALL_ICON))
        .tooltip(text)
        .accessible_as(accesskit::Role::Button, label)
        .accessible_properties(move |node| node.set_description(text))
}

impl Customize {
    pub(super) fn cancel_role_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.busy {
            self.focus.focus(w);
            self.role_draft = None;
            self.notice = None;
            cx.notify();
        }
    }

    pub(super) fn role_section(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let ui = crate::appearance::ui();
        let mut content = column().gap(SPACE_8).child(
            row()
                .gap(SPACE_5)
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Role"))
                .child(info_note("role-note", "About Role", ROLE_NOTE)),
        );
        if let Some(error) = &self.role_error {
            let text = format!("Couldn’t read Role. {error}");
            content = content
                .child(
                    semantics::Description::new("role-error", accesskit::Role::Alert, text.clone())
                        .wrap(caption(text)),
                )
                .child(
                    Button::new("retry-role")
                        .design(ButtonSize::Settings)
                        .label("Try Again")
                        .accessible()
                        .on_click(cx.listener(|view, _, w, cx| view.retry_role(w, cx))),
                );
        } else if let Some(draft) = &self.role_draft {
            let purpose = &draft.purpose;
            let count = purpose.read(cx).value().encode_utf16().count();
            content = content
                .child(
                    row()
                        .justify_between()
                        .child("Purpose")
                        .child(caption(format!("{count} of {PURPOSE_LIMIT}"))),
                )
                .child(semantics::input(
                    "role-purpose",
                    "Purpose",
                    purpose,
                    cx,
                    Field::input(
                        ui,
                        FieldKind::Multiline,
                        Input::new(purpose).disabled(self.busy),
                    ),
                ));
            for (index, label) in LISTS.into_iter().enumerate() {
                let entries = &draft.entries[index];
                content = content.child(label);
                for (i, input) in entries.iter().enumerate() {
                    content = content.child(
                        row()
                            .gap(SPACE_5)
                            .child(div().flex_1().min_w_0().child(semantics::input(
                                ("role-entry", index * LIST_LIMIT + i),
                                format!("{label}, entry {}", i + 1),
                                input,
                                cx,
                                Field::input(
                                    ui,
                                    FieldKind::Customize,
                                    Input::new(input).disabled(self.busy),
                                ),
                            )))
                            .child(
                                Button::new(("remove-role-entry", index * LIST_LIMIT + i))
                                    .design(ButtonSize::Compact)
                                    .compact()
                                    .ghost()
                                    .label("Remove")
                                    .disabled(self.busy)
                                    .accessible_as(
                                        accesskit::Role::Button,
                                        format!("Remove {label} entry {}", i + 1),
                                    )
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if !v.busy
                                            && let Some(draft) = &mut v.role_draft
                                            && i < draft.entries[index].len()
                                        {
                                            draft.entries[index].remove(i);
                                            cx.notify();
                                        }
                                    })),
                            ),
                    );
                }
                content = content.child(
                    Button::new(("add-role-entry", index))
                        .design(ButtonSize::Compact)
                        .compact()
                        .ghost()
                        .label("Add Entry")
                        .disabled(self.busy || entries.len() >= LIST_LIMIT)
                        .accessible_as(accesskit::Role::Button, format!("Add {label} entry"))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            if !v.busy
                                && let Some(draft) = &mut v.role_draft
                                && draft.entries[index].len() < LIST_LIMIT
                            {
                                let entry = field(String::new(), "", ENTRY_LIMIT, w, cx);
                                entry.update(cx, |entry, cx| entry.focus(w, cx));
                                draft.entries[index].push(entry);
                                cx.notify();
                            }
                        })),
                );
            }
            content = content.child(
                row()
                    .gap(SPACE_5)
                    .child(
                        Button::new("cancel-role")
                            .design(ButtonSize::Compact)
                            .label("Cancel")
                            .compact()
                            .accessible()
                            .disabled(self.busy)
                            .on_click(cx.listener(|v, _, w, cx| v.cancel_role_edit(w, cx))),
                    )
                    .child(
                        Button::new("save-role")
                            .design(ButtonSize::Compact)
                            .label(if self.role_saving {
                                "Saving…"
                            } else {
                                "Save"
                            })
                            .compact()
                            .primary()
                            .accessible()
                            .disabled(self.busy)
                            .on_click(cx.listener(|v, _, w, cx| v.save_role(w, cx))),
                    ),
            );
        } else {
            let role = &self.original_role;
            let lists = [&role.ask_for, &role.produces, &role.accepts];
            let purpose = role.purpose.as_deref().filter(|text| !text.is_empty());
            let exists = purpose.is_some()
                || lists
                    .iter()
                    .any(|list| list.as_ref().is_some_and(|list| !list.is_empty()));
            content = content.child(
                row()
                    .gap(SPACE_8)
                    .justify_between()
                    .child(caption(
                        purpose
                            .unwrap_or(if exists {
                                "No purpose yet"
                            } else {
                                "No Role yet."
                            })
                            .to_owned(),
                    ))
                    .child(
                        Button::new("edit-role")
                            .design(ButtonSize::Compact)
                            .label(if exists { "Edit" } else { "Add Role" })
                            .compact()
                            .accessible_as(
                                accesskit::Role::Button,
                                if exists { "Edit Role" } else { "Add Role" },
                            )
                            .disabled(self.busy)
                            .on_click(cx.listener(|v, _, w, cx| {
                                let draft = Draft::new(&v.original_role, w, cx);
                                draft.purpose.update(cx, |input, cx| input.focus(w, cx));
                                v.role_draft = Some(draft);
                                cx.notify();
                            })),
                    ),
            );
            for (label, entries) in LISTS.into_iter().zip(lists) {
                if let Some(entries) = entries.as_ref().filter(|entries| !entries.is_empty()) {
                    content = content
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        .children(entries.iter().map(|entry| caption(entry.clone())));
                }
            }
        }
        semantics::Description::new("role-editor", accesskit::Role::Group, "Role").wrap(content)
    }
}
