use super::{Dialog, Mode, listing};
use crate::menus::PopupMenuItem;
use crate::{
    appearance::{self, rgb, theme::Color},
    controls::{Button, ControlFeedback},
    menus::MenuButton,
    places::{Sort, bytes, date, kind_label},
    semantics::{self, Click, Description},
    views::entry_glyph,
};
use accesskit::{Live, NodeId, Role, SortDirection};
use amplefile_core::EntryKind;
use amplefile_desktop::ui::{icons, tokens};
use gpui::{Context, Image, ImageFormat, Render, Window, div, img, prelude::*, px, uniform_list};
use gpui_component::{ActiveTheme, Disableable, Selectable, StyledExt, input::Input};
use std::{cell::OnceCell, path::Path, rc::Rc, sync::Arc};

fn row_id(path: &Path) -> NodeId {
    crate::accessibility::id(("chooser-row", path))
}

fn lockup(dark: bool) -> Option<Arc<Image>> {
    thread_local! {
        static IMAGES: [OnceCell<Option<Arc<Image>>>; 2] = const { [const { OnceCell::new() }; 2] };
    }
    IMAGES.with(|images| {
        images[usize::from(dark)]
            .get_or_init(|| {
                let svg = if dark {
                    include_bytes!("../../../../desktop/assets/brand/amplefile-lockup-dark.svg")
                        .as_slice()
                } else {
                    include_bytes!("../../../../desktop/assets/brand/amplefile-lockup.svg")
                        .as_slice()
                };
                let tree = resvg::usvg::Tree::from_data(svg, &Default::default()).ok()?;
                let scale = 260. / tree.size().width();
                let mut pixels = resvg::tiny_skia::Pixmap::new(
                    260,
                    (tree.size().height() * scale).ceil() as u32,
                )?;
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::from_scale(scale, scale),
                    &mut pixels.as_mut(),
                );
                Some(Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    pixels.encode_png().ok()?,
                )))
            })
            .clone()
    })
}

impl Dialog {
    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let sidebar = div()
            .id("picker-sidebar")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .flex()
            .flex_col()
            .gap_5()
            .px_3()
            .py_5()
            .border_r_1()
            .border_color(rgb(Color::Border))
            .bg(rgb(Color::Sidebar))
            .children(lockup(cx.theme().is_dark()).map(|image| {
                Description::new("chooser-lockup", Role::Image, "AmpleFile")
                    .wrap(img(image).ml_1().w(px(130.)).h(px(24.)))
            }))
            .children(
                self.places
                    .iter()
                    .filter(|(_, places)| !places.is_empty())
                    .map(|(label, places)| {
                        let group = div()
                            .flex()
                            .flex_col()
                            .child(div().px_2().py_2().text_sm().font_semibold().child(*label))
                            .children(places.iter().enumerate().map(|(i, place)| {
                                let path = place.path.clone();
                                Button::new(("place", i))
                                    .label(place.label.clone())
                                    .accessible()
                                    .ghost()
                                    .compact()
                                    .w_full()
                                    .justify_start()
                                    .selected(self.folder == path)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.navigate(path.clone(), w, cx)
                                    }))
                            }));
                        Description::new(*label, Role::Group, *label).wrap(group)
                    }),
            );
        Description::new("picker-places", Role::Navigation, "Sidebar").wrap(sidebar)
    }

    fn input_header(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .p_3()
            .child(
                Button::new("parent")
                    .child(icons::glyph("arrow-up", tokens::SMALL_ICON))
                    .accessible_as(Role::Button, "Parent folder")
                    .tooltip("Parent folder")
                    .disabled(!self.loaded || self.folder.parent().is_none())
                    .on_click(cx.listener(|this, _, w, cx| {
                        if let Some(parent) = this.folder.parent() {
                            this.navigate(parent.to_owned(), w, cx);
                        }
                    })),
            )
            .child(semantics::input(
                "picker-path",
                "Folder path",
                &self.location,
                cx,
                Input::new(&self.location).flex_1(),
            ))
            .child(
                Button::new("hidden")
                    .accessible_as(Role::CheckBox, "Hidden files")
                    .selected(self.hidden)
                    .ghost()
                    .compact()
                    .child(icons::glyph(
                        if self.hidden {
                            "checkbox-checked"
                        } else {
                            "checkbox-unchecked"
                        },
                        tokens::ICON,
                    ))
                    .child("Hidden files")
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.hidden = !this.hidden;
                        this.list(None, w, cx);
                    })),
            )
    }

    fn headings(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let columns = [
            ("Name", Sort::Name),
            ("Date Modified", Sort::Modified),
            ("Size", Sort::Size),
            ("Kind", Sort::Kind),
        ];
        let headings = div()
            .flex()
            .items_center()
            .px_3()
            .h(px(25.))
            .flex_shrink_0()
            .bg(rgb(Color::Stripe))
            .children(
                columns
                    .into_iter()
                    .filter(|(_, key)| !compact || matches!(key, Sort::Name | Sort::Size))
                    .enumerate()
                    .map(|(index, (label, key))| {
                        let current = self.sort == key;
                        let descending = self.descending;
                        Description::new(label, Role::ColumnHeader, label)
                            .properties(|node| {
                                node.set_column_index(index);
                                if current {
                                    node.set_sort_direction(if descending {
                                        SortDirection::Descending
                                    } else {
                                        SortDirection::Ascending
                                    });
                                }
                            })
                            .press(
                                column(div(), key)
                                    .id(label)
                                    .truncate()
                                    .control_feedback()
                                    .flex()
                                    .items_center()
                                    .gap(tokens::SPACE_4)
                                    .child(label)
                                    .when(current, |header| {
                                        header.child(icons::glyph(
                                            if descending {
                                                "chevron-down"
                                            } else {
                                                "chevron-up"
                                            },
                                            tokens::SPACE_12,
                                        ))
                                    }),
                                cx.listener(move |this, _, _, cx| {
                                    this.descending =
                                        key.next_descending(this.sort, this.descending);
                                    this.sort = key;
                                    key.apply(&mut this.entries, this.descending);
                                    cx.notify();
                                }),
                            )
                    }),
            );
        Description::new("picker-headings", Role::Row, "Column Headers")
            .properties(|node| node.set_row_index(0))
            .wrap(headings)
    }

    fn files(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let items = uniform_list(
            "picker-files",
            self.entries.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let entry = &this.entries[i];
                        let directory = entry.kind == EntryKind::Folder;
                        let chosen = this.selected.names.contains(&entry.name);
                        let path = entry.path.clone();
                        let click: Click =
                            Rc::new(cx.listener(move |this, event: &gpui::ClickEvent, w, cx| {
                                let Some(index) =
                                    listing::Selection::row_index(&this.entries, &path)
                                else {
                                    return;
                                };
                                let modifiers = event.modifiers();
                                this.focus.focus(w);
                                let directory = this
                                    .choose(
                                        index,
                                        modifiers.shift,
                                        modifiers.control || modifiers.platform,
                                        w,
                                        cx,
                                    )
                                    .is_some_and(|entry| entry.kind == EntryKind::Folder);
                                if event.click_count() > 1 {
                                    if directory {
                                        this.navigate(path.clone(), w, cx);
                                    } else if this.request.mode == Mode::Open {
                                        this.accept(false, w, cx);
                                    }
                                }
                            }));
                        let kind = kind_label(entry);
                        let modified = entry.modified.map(date).unwrap_or_default();
                        let size = entry.size_bytes.map(bytes).unwrap_or_else(|| "--".into());
                        let key = row_id(&entry.path);
                        Description::new(("picker-item", key.0), Role::Row, entry.name.clone())
                            .identified_by(key)
                            .properties(|node| {
                                node.set_selected(chosen);
                                node.set_row_index(i + 1);
                                node.set_description(format!("{kind}, {modified}, {size}"));
                                node.set_position_in_set(i + 1);
                                node.set_size_of_set(this.entries.len());
                            })
                            .click(click.clone())
                            .wrap(
                                div()
                                    .id(("file", key.0))
                                    .w_full()
                                    .h(px(26.))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .rounded_sm()
                                    .when(i % 2 == 1, |d| d.bg(rgb(Color::Stripe)))
                                    .map(|d| {
                                        if chosen {
                                            d.filled_feedback(rgb(Color::SelectedOutline))
                                        } else {
                                            d.control_feedback()
                                        }
                                    })
                                    .child(cell(
                                        "name",
                                        &entry.name,
                                        0,
                                        column(div(), Sort::Name)
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(entry_glyph(&entry.path, directory, 18.))
                                            .child(div().truncate().child(entry.name.clone())),
                                    ))
                                    .when(!compact, |d| {
                                        d.child(cell(
                                            "modified",
                                            &modified,
                                            1,
                                            column(div(), Sort::Modified)
                                                .truncate()
                                                .child(modified.clone()),
                                        ))
                                    })
                                    .child(cell(
                                        "size",
                                        &size,
                                        if compact { 1 } else { 2 },
                                        column(div(), Sort::Size).truncate().child(size.clone()),
                                    ))
                                    .when(!compact, |d| {
                                        d.child(cell(
                                            "kind",
                                            &kind,
                                            3,
                                            column(div(), Sort::Kind)
                                                .truncate()
                                                .child(kind.clone()),
                                        ))
                                    })
                                    .on_click(move |event, w, cx| click(event, w, cx)),
                            )
                    })
                    .collect()
            }),
        )
        .track_scroll(self.scroll.clone())
        .flex_1()
        .min_h_0();
        let status = if self.loaded {
            "No matching items"
        } else {
            "Loading…"
        };
        Description::new("picker-items", Role::Grid, "Folder contents")
            .focused_with(self.focus.clone())
            .properties(|node| {
                node.set_row_count(self.entries.len() + 1);
                node.set_column_count(if compact { 2 } else { 4 });
                if let Some(name) = &self.selected.cursor {
                    node.set_active_descendant(row_id(&self.folder.join(name)));
                }
                if !self.loaded && self.error.is_none() {
                    node.set_busy();
                }
                if self.request.multiple {
                    node.set_multiselectable();
                }
            })
            .wrap(
                div()
                    .id("picker-list")
                    .size_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .track_focus(&self.focus)
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(Color::AccentText)))
                    .child(self.headings(compact, cx))
                    .when(self.entries.is_empty() && self.error.is_none(), |d| {
                        d.child(
                            Description::new("listing-status", Role::Status, status)
                                .properties(|node| node.set_live(Live::Polite))
                                .wrap(
                                    div()
                                        .px_5()
                                        .py_3()
                                        .text_color(rgb(Color::TextMuted))
                                        .child(status),
                                ),
                        )
                    })
                    .child(items),
            )
    }

    fn footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut footer = div()
            .min_h(px(66.))
            .flex_shrink_0()
            .justify_center()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(rgb(Color::Border))
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    Description::new("picker-error", Role::Alert, error.clone())
                        .properties(|node| node.set_live(Live::Assertive))
                        .wrap(div().child(error)),
                )
            })
            .when(self.request.mode == Mode::Save, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child("File name")
                        .child(semantics::input(
                            "picker-name",
                            "File name",
                            &self.name,
                            cx,
                            Input::new(&self.name).flex_1(),
                        )),
                )
            });
        if !self.request.files.is_empty() {
            let names = self.request.files.join(", ");
            footer = footer.child(semantics::text(
                "batch-names",
                names.clone(),
                div().truncate().child(names),
            ));
        }
        let mut actions = div().flex().flex_wrap().items_center().gap_2();
        if let Some((label, _)) = self.request.filters.get(self.filter) {
            let filters: Vec<_> = self
                .request
                .filters
                .iter()
                .map(|(label, _)| label.clone())
                .collect();
            let current = self.filter;
            let dialog = cx.weak_entity();
            actions = actions.child(
                MenuButton::select(
                    "filter",
                    "File type",
                    label.clone(),
                    self.focus.clone(),
                    move |mut menu, _, _| {
                        for (index, label) in filters.iter().enumerate() {
                            let dialog = dialog.clone();
                            menu = menu.entry(
                                PopupMenuItem::new(label.clone())
                                    .radio(index == current)
                                    .on_click(move |_, w, cx| {
                                        let _ = dialog.update(cx, |this, cx| {
                                            this.filter = index;
                                            this.list(None, w, cx);
                                        });
                                    }),
                            );
                        }
                        menu
                    },
                )
                .in_dropdowns(&self.dropdowns),
            );
        }
        for (i, (_, label, items, _)) in self.request.choices.iter().enumerate() {
            if items.is_empty() {
                let checked = self.choices[i] == "true";
                actions = actions.child(
                    Button::new(("choice", i))
                        .ghost()
                        .compact()
                        .accessible_as(Role::CheckBox, label.clone())
                        .selected(checked)
                        .child(icons::glyph(
                            if checked {
                                "checkbox-checked"
                            } else {
                                "checkbox-unchecked"
                            },
                            tokens::ICON,
                        ))
                        .child(label.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choices[i] = (!checked).to_string();
                            cx.notify();
                        })),
                );
            } else {
                let items = items.clone();
                let current = self.choices[i].clone();
                let selected = items
                    .iter()
                    .find(|(value, _)| value == &current)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_default();
                let dialog = cx.weak_entity();
                actions = actions.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(label.clone())
                        .child(
                            MenuButton::select(
                                ("choice", i),
                                label.clone(),
                                selected,
                                self.focus.clone(),
                                move |mut menu, _, _| {
                                    for (value, title) in &items {
                                        let dialog = dialog.clone();
                                        let selected = *value == current;
                                        let value = value.clone();
                                        menu = menu.entry(
                                            PopupMenuItem::new(title.clone())
                                                .radio(selected)
                                                .on_click(move |_, _, cx| {
                                                    let _ = dialog.update(cx, |this, cx| {
                                                        this.choices[i] = value.clone();
                                                        cx.notify();
                                                    });
                                                }),
                                        );
                                    }
                                    menu
                                },
                            )
                            .in_dropdowns(&self.dropdowns),
                        ),
                );
            }
        }
        footer.child(
            actions
                .child(div().flex_1())
                .child(
                    Button::new("cancel")
                        .accessible()
                        .label("Cancel")
                        .on_click(|_, w, _| w.remove_window()),
                )
                .child(
                    Button::new("accept")
                        .accessible()
                        .primary()
                        .label(self.request.accept_label.clone())
                        .disabled(!self.can_accept(cx))
                        .on_click(cx.listener(|this, _, w, cx| this.accept(false, w, cx))),
                ),
        )
    }

    fn replace_confirmation(&self, name: &str, cx: &Context<Self>) -> impl IntoElement {
        let title = format!("Replace “{name}”?");
        let cancel: Click = Rc::new(cx.listener(|this, _, w, cx| this.dismiss_replace(w, cx)));
        let replace: Click = Rc::new(cx.listener(|this, _, w, cx| this.accept(true, w, cx)));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .bg(appearance::modal_backdrop())
            .child(
                Description::new("replace", Role::Dialog, title.clone())
                    .modal()
                    .wrap(
                        div()
                            .id("replace-card")
                            .tab_group()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_5()
                            .rounded_md()
                            .bg(rgb(Color::Card))
                            .border_1()
                            .border_color(rgb(Color::Border))
                            .child(div().font_semibold().child(title))
                            .child(semantics::text(
                                "replace-detail",
                                "Saving will replace the existing file.",
                                div().child("Saving will replace the existing file."),
                            ))
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        Description::new("cancel-replace", Role::Button, "Cancel")
                                            .focused_with(self.cancel_replace.clone())
                                            .click(cancel.clone())
                                            .wrap(
                                                div()
                                                    .id("cancel-replace-button")
                                                    .track_focus(&self.cancel_replace)
                                                    .tab_stop(true)
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_2()
                                                    .child("Cancel")
                                                    .focus(|s| {
                                                        s.border_1()
                                                            .border_color(rgb(Color::AccentText))
                                                    })
                                                    .on_click(move |e, w, cx| cancel(e, w, cx)),
                                            ),
                                    )
                                    .child(
                                        Description::new(
                                            "confirm-replace",
                                            Role::Button,
                                            "Replace",
                                        )
                                        .focused_with(self.confirm_replace.clone())
                                        .click(replace.clone())
                                        .wrap(
                                            div()
                                                .id("confirm-replace-button")
                                                .track_focus(&self.confirm_replace)
                                                .tab_stop(true)
                                                .rounded_md()
                                                .px_3()
                                                .py_2()
                                                .bg(rgb(Color::ActiveSelection))
                                                .text_color(gpui::rgb(appearance::selection_text()))
                                                .child("Replace")
                                                .focus(|s| {
                                                    s.border_1()
                                                        .border_color(rgb(Color::AccentText))
                                                })
                                                .on_click(move |e, w, cx| replace(e, w, cx)),
                                        ),
                                    ),
                            ),
                    ),
            )
    }
}

fn cell(id: &'static str, text: &str, index: usize, element: gpui::Div) -> impl IntoElement {
    Description::new(id, Role::GridCell, text)
        .properties(|node| node.set_column_index(index))
        .wrap(element)
}

fn column(element: gpui::Div, sort: Sort) -> gpui::Div {
    match sort {
        Sort::Name => element.flex_1().min_w_0().pr_2(),
        Sort::Modified => element.w(px(138.)).flex_shrink_0().pr_2(),
        Sort::Size => element.w(px(74.)).text_right().flex_shrink_0().pr_2(),
        Sort::Kind => element.w(px(106.)).flex_shrink_0(),
    }
}

pub(super) struct Sections {
    sidebar: gpui::Entity<Section>,
    header: gpui::Entity<Section>,
    files: gpui::Entity<Section>,
}

impl Sections {
    pub(super) fn new(cx: &mut Context<Dialog>) -> Self {
        let owner = cx.weak_entity();
        Self {
            sidebar: cx.new(|_| Section(owner.clone(), Part::Sidebar)),
            header: cx.new(|_| Section(owner.clone(), Part::Header)),
            files: cx.new(|_| Section(owner, Part::Files)),
        }
    }

    pub(super) fn invalidate(&self, cx: &mut gpui::App) {
        for section in [&self.sidebar, &self.header, &self.files] {
            cx.notify(section.entity_id());
        }
    }
}

#[derive(Clone, Copy)]
enum Part {
    Sidebar,
    Header,
    Files,
}

struct Section(gpui::WeakEntity<Dialog>, Part);

impl Render for Section {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = w.viewport_size().width < px(620.);
        self.0
            .update(cx, |dialog, cx| match self.1 {
                Part::Sidebar => dialog.sidebar(cx).into_any_element(),
                Part::Header => dialog.input_header(cx).into_any_element(),
                Part::Files => dialog.files(compact, cx).into_any_element(),
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl Render for Dialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let plan = self.accessibility.paint_plan(
            w,
            cx,
            semantics::SurfaceLayout {
                dropdown_revision: self.dropdowns.revision(),
                sidebar_scroll: self.sidebar_scroll.offset(),
                listing_scroll: self.scroll.0.borrow().base_handle.offset(),
            },
        );
        // A fresh accessibility snapshot needs every section to paint. Between
        // model changes, GPUI can reuse the sections outside the blinking input.
        let section = |entity: &gpui::Entity<Section>, layout: gpui::Div| {
            let view = gpui::AnyView::from(entity.clone());
            let view = if plan.collects_nodes() {
                view
            } else {
                view.cached(div().size_full().style().clone())
            };
            layout.child(view)
        };
        let body = div()
            .size_full()
            .flex()
            .relative()
            .capture_key_down(cx.listener(Self::key))
            .on_key_down(cx.listener(Self::escape))
            .text_color(rgb(Color::Text))
            .font_family(appearance::interface_family())
            .text_size(px(appearance::text_size()))
            .child(section(
                &self.sections.sidebar,
                div().w(px(179.)).h_full().flex_shrink_0(),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(section(
                        &self.sections.header,
                        div().h(px(56.)).w_full().flex_shrink_0(),
                    ))
                    .child(section(
                        &self.sections.files,
                        div().flex_1().min_h_0().w_full(),
                    ))
                    .child(self.footer(cx)),
            )
            .children(
                self.replace
                    .as_ref()
                    .and_then(|p| p.file_name()?.to_str())
                    .map(|name| self.replace_confirmation(name, cx)),
            );
        self.accessibility.wrap(body, plan)
    }
}
