use super::{Dialog, Mode, Place, PlaceIcon, listing};
use crate::menus::PopupMenuItem;
use crate::{
    appearance::{self, rgb, theme::Color},
    controls::{Button, ControlFeedback},
    menus::MenuButton,
    places::{self, Sort, ViewMode, bytes, friendly_date, kind_label},
    semantics::{self, Click, Description},
    sidebar::layout::SidebarSection,
    views::{BLUE, column as vcolumn, entry_glyph, row as hrow, styled_glyph, with_separator},
};
use accesskit::{Live, NodeId, Role, SortDirection};
use amplefile_core::EntryKind;
use amplefile_desktop::ui::{
    ColumnHeader, EmptyFiles, FileRow, FileTile, IconButton, IconButtonSize, NavRow, NavRowKind,
    PathBar, SectionHeader, ToolGroup, Ui, icons, section_heading_label, tokens::*,
};
use gpui::{
    Context, Div, FontWeight, ObjectFit, Pixels, Render, SharedString, Window, div, img,
    prelude::*, uniform_list,
};
use gpui_component::{Disableable, Placement, Selectable, input::Input};
use std::{path::Path, rc::Rc};

fn row_id(path: &Path) -> NodeId {
    crate::accessibility::id(("chooser-row", path))
}

fn place_glyph(
    icon: &PlaceIcon,
    ui: Ui,
    styles: &std::collections::HashMap<String, crate::folder_panel::FolderStyle>,
) -> gpui::AnyElement {
    match icon {
        PlaceIcon::Standard(kind) => {
            let glyph = match *kind {
                "desktop" => "place-desktop",
                "documents" => "place-documents",
                "downloads" => "place-downloads",
                "pictures" => "place-pictures",
                "home" => "place-home",
                _ => "place-folder",
            };
            icons::glyph(glyph, ICON)
                .text_color(rgb(BLUE))
                .into_any_element()
        }
        PlaceIcon::Drive { ejectable } => icons::glyph(
            if *ejectable {
                "place-removable-drive"
            } else {
                "place-drive"
            },
            ICON,
        )
        .text_color(rgb(BLUE))
        .into_any_element(),
        PlaceIcon::Connected(id) => styled_glyph(
            true,
            true,
            styles.get(id),
            f32::from(ui.metrics.sidebar_folder_icon()),
        )
        .into_any_element(),
    }
}

impl Dialog {
    fn sidebar_section(
        &self,
        ui: Ui,
        section: SidebarSection,
        places: &[Place],
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if places.is_empty() {
            return None;
        }
        let folded = self.sidebar.folded.contains(&section);
        let title = section.title();
        let fold_id = SharedString::from(format!("picker-fold-{}", section.id()));
        let fold_label = if folded {
            format!("Show {title}")
        } else {
            format!("Hide {title}")
        };
        let mut group = vcolumn().w_full().child(SectionHeader::disclosure_named(
            ui,
            title,
            Description::new(fold_id.clone(), Role::Button, fold_label)
                .properties(|node| node.set_expanded(!folded))
                .press(
                    section_heading_label(
                        ui,
                        title,
                        crate::motion::disclosure_chevron(if folded { 0. } else { 1. })
                            .size(SPACE_12)
                            .text_color(ui.palette.subtle),
                        None::<Div>,
                    )
                    .id(fold_id)
                    .file_manager_feedback(None),
                    cx.listener(move |this, _, _, cx| this.toggle_section(section, cx)),
                )
                .inset_focus(),
            None::<Div>,
        ));
        if !folded {
            for place in places {
                let path = place.path.clone();
                let active = !self.is_recents() && self.folder == path;
                let row_key = SharedString::from(format!("picker-place:{}", place.id));
                let glyph = place_glyph(&place.icon, ui, &self.sidebar.styles);
                let row = NavRow::render(
                    ui,
                    row_key.clone(),
                    NavRowKind::Place { depth: 0 },
                    active,
                    glyph,
                    ui.ellipsis(place.label.clone(), Text::Body),
                );
                group = group.child(
                    Description::new(row_key, Role::Button, place.label.clone())
                        .properties(|node| node.set_selected(active))
                        .press(
                            row,
                            cx.listener(move |this, _, w, cx| {
                                this.navigate_path(path.clone(), true, w, cx);
                            }),
                        )
                        .inset_focus(),
                );
            }
        }
        Some(
            Description::new(
                SharedString::from(format!("picker-section-{}", section.id())),
                Role::Group,
                title,
            )
            .wrap(group)
            .into_any_element(),
        )
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let ui = appearance::ui();
        let mut body = vcolumn()
            .id("picker-sidebar")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .px(SIDEBAR_INSET)
            .pt(SIDEBAR_TOP)
            .pb(SPACE_10);
        if self.shows_recents() {
            let active = self.is_recents();
            let recents_row = NavRow::render(
                ui,
                "picker-recent-place",
                NavRowKind::Place { depth: 0 },
                active,
                icons::glyph("place-recents", ICON).text_color(rgb(BLUE)),
                ui.ellipsis("Recents", Text::Body),
            );
            body = body.child(
                Description::new("picker-recents", Role::Button, "Recents")
                    .properties(|node| node.set_selected(active))
                    .press(
                        recents_row,
                        cx.listener(|this, _, w, cx| this.open_recents(true, w, cx)),
                    )
                    .inset_focus(),
            );
        }
        for &section in &self.sidebar.sections {
            let places = match section {
                SidebarSection::Drives => self.sidebar.drives.as_slice(),
                SidebarSection::Standard => self.sidebar.standard.as_slice(),
                SidebarSection::Connected => self.sidebar.connected.as_slice(),
                SidebarSection::Chats => continue,
            };
            body = body.children(self.sidebar_section(ui, section, places, cx));
        }
        let sidebar = vcolumn()
            .size_full()
            .bg(appearance::sidebar_color())
            .map(|pane| with_separator(pane, Placement::Right))
            .child(body);
        Description::new("picker-places", Role::Navigation, "Sidebar").wrap(sidebar)
    }

    fn toolbar_navigation(&self, ui: Ui, cx: &Context<Self>) -> impl IntoElement {
        ToolGroup::render(
            ui,
            [
                (
                    "Back",
                    "back",
                    !self.back.is_empty(),
                    Self::go_back as fn(&mut Self, &mut Window, &mut Context<Self>),
                ),
                (
                    "Forward",
                    "forward",
                    !self.forward.is_empty(),
                    Self::go_forward,
                ),
            ]
            .into_iter()
            .map(|(label, glyph, enabled, navigate)| {
                let control = IconButton::new(ui, glyph, label, glyph)
                    .disabled(!enabled)
                    .build();
                let description = Description::new(label, Role::Button, label);
                if enabled {
                    description
                        .press(
                            control,
                            cx.listener(move |this, _, w, cx| navigate(this, w, cx)),
                        )
                        .into_any_element()
                } else {
                    description
                        .properties(|node| node.set_disabled())
                        .wrap(control)
                        .into_any_element()
                }
            }),
        )
    }

    fn toolbar_view_mode(&self, ui: Ui, cx: &Context<Self>) -> impl IntoElement {
        let icons_selected = self.view_mode == ViewMode::Icons && !self.is_recents();
        let list_selected = !icons_selected;
        ToolGroup::render(
            ui,
            [
                ("Icons", "grid", ViewMode::Icons, icons_selected),
                ("List", "list", ViewMode::List, list_selected),
            ]
            .into_iter()
            .map(|(label, glyph, mode, selected)| {
                let disabled = mode == ViewMode::Icons && self.is_recents();
                let button = IconButton::new(ui, glyph, label, glyph)
                    .selected(selected)
                    .disabled(disabled)
                    .build();
                let desc = Description::new(
                    SharedString::from(format!("picker-view-{glyph}")),
                    Role::Button,
                    format!("{label} view"),
                )
                .properties(|node| {
                    node.set_toggled(selected.into());
                    if disabled {
                        node.set_disabled();
                    }
                });
                if disabled {
                    desc.wrap(button).into_any_element()
                } else {
                    desc.press(
                        button,
                        cx.listener(move |this, _, _, cx| {
                            if this.view_mode != mode {
                                this.view_mode = mode;
                                cx.notify();
                            }
                        }),
                    )
                    .into_any_element()
                }
            }),
        )
    }

    fn input_header(&self, cx: &Context<Self>) -> impl IntoElement {
        let ui = appearance::ui();
        let has_query = !self.search.read(cx).value().is_empty();
        let location_widget = if self.editing_location {
            div()
                .flex_1()
                .min_w_0()
                .child(semantics::input(
                    "picker-path",
                    "Folder path",
                    &self.location,
                    cx,
                    Input::new(&self.location).w_full(),
                ))
                .into_any_element()
        } else if self.is_recents() {
            hrow()
                .flex_1()
                .min_w_0()
                .gap(SPACE_8)
                .px(SPACE_6)
                .child(icons::glyph("place-recents", SPACE_18).text_color(rgb(BLUE)))
                .child(
                    ui.ellipsis("Recents", Text::Title)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .into_any_element()
        } else {
            let trail = listing::breadcrumbs(&self.folder, self.home.as_deref());
            let total = trail.len();
            let mut crumbs = hrow()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .gap(SPACE_2)
                .text_color(ui.palette.muted);
            for (index, (label, path)) in trail.into_iter().enumerate() {
                if index > 0 {
                    crumbs = crumbs.child(PathBar::separator());
                }
                let last = index + 1 == total;
                if last {
                    crumbs = crumbs.child(
                        ui.ellipsis(label, Text::Body)
                            .px(SPACE_4)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(Color::Text)),
                    );
                } else {
                    let target = path.clone();
                    let crumb_id = SharedString::from(format!("picker-crumb-{index}"));
                    crumbs = crumbs.child(
                        Description::new(crumb_id.clone(), Role::Button, label.clone())
                            .press(
                                div()
                                    .id(crumb_id)
                                    .min_w_0()
                                    .px(SPACE_4)
                                    .py(SPACE_2)
                                    .rounded(SPACE_4)
                                    .hover(move |b| {
                                        b.bg(ui.palette.hover).text_color(ui.palette.text)
                                    })
                                    .child(ui.ellipsis(label, Text::Body)),
                                cx.listener(move |this, _, w, cx| {
                                    this.navigate_path(target.clone(), true, w, cx);
                                }),
                            )
                            .inset_focus(),
                    );
                }
            }
            hrow()
                .flex_1()
                .min_w_0()
                .gap(SPACE_4)
                .child(
                    Description::new("picker-edit-path", Role::Button, "Go to folder (Ctrl+L)")
                        .press(
                            PathBar::go_to(ui, "picker-go-to").tooltip(|_, cx| {
                                crate::controls::tooltip("Go to Folder (Ctrl+L)", cx)
                            }),
                            cx.listener(|this, _, w, cx| this.begin_edit_location(w, cx)),
                        )
                        .inset_focus(),
                )
                .child(crumbs)
                .into_any_element()
        };

        let search_box = hrow()
            .w(FILE_PICKER_MODIFIED_WIDTH)
            .flex_shrink_0()
            .gap(SPACE_4)
            .child(semantics::input(
                "picker-search",
                "Filter current folder",
                &self.search,
                cx,
                Input::new(&self.search).flex_1(),
            ))
            .when(has_query, |box_row| {
                box_row.child(
                    Description::new("picker-clear-search", Role::Button, "Clear filter").press(
                        IconButton::new(ui, "picker-clear-filter", "Clear Filter", "close")
                            .size(IconButtonSize::SearchClear)
                            .build(),
                        cx.listener(|this, _, w, cx| this.clear_search(w, cx)),
                    ),
                )
            });

        let new_folder_button = (!self.is_recents()).then(|| {
            ToolGroup::render(
                ui,
                [Description::new(
                    "picker-new-folder",
                    Role::Button,
                    "New Folder (Ctrl+Shift+N)",
                )
                .press(
                    IconButton::new(
                        ui,
                        "picker-new-folder-btn",
                        "New Folder (Ctrl+Shift+N)",
                        "plus",
                    )
                    .selected(self.creating_folder)
                    .build(),
                    cx.listener(|this, _, w, cx| {
                        if this.creating_folder {
                            this.cancel_new_folder(w, cx);
                        } else {
                            this.begin_new_folder(w, cx);
                        }
                    }),
                )],
            )
        });

        let hidden_button = Button::new("hidden")
            .accessible_as(Role::CheckBox, "Hidden files")
            .tooltip("Show Hidden Files (Ctrl+H)")
            .selected(self.hidden)
            .ghost()
            .compact()
            .child(icons::glyph(
                if self.hidden {
                    "checkbox-checked"
                } else {
                    "checkbox-unchecked"
                },
                ICON,
            ))
            .child("Hidden")
            .on_click(cx.listener(|this, _, w, cx| {
                this.hidden = !this.hidden;
                this.list(None, w, cx);
            }));

        hrow()
            .size_full()
            .gap(SPACE_8)
            .pl(SPACE_12)
            .pr(SPACE_14)
            .child(self.toolbar_navigation(ui, cx))
            .child(location_widget)
            .child(search_box)
            .children(new_folder_button)
            .child(self.toolbar_view_mode(ui, cx))
            .child(hidden_button)
    }

    fn new_folder_bar(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.creating_folder {
            return None;
        }
        let can_create = !self.new_folder.read(cx).value().trim().is_empty();
        Some(
            hrow()
                .flex_shrink_0()
                .gap(SPACE_8)
                .px(SPACE_14)
                .py(SPACE_8)
                .bg(rgb(Color::Stripe))
                .border_b(BORDER)
                .border_color(rgb(Color::Border))
                .child(icons::glyph("place-folder", ICON).text_color(rgb(BLUE)))
                .child(semantics::input(
                    "picker-new-folder-name",
                    "New folder name",
                    &self.new_folder,
                    cx,
                    Input::new(&self.new_folder).flex_1(),
                ))
                .child(
                    Button::new("picker-cancel-new-folder")
                        .accessible()
                        .compact()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, w, cx| this.cancel_new_folder(w, cx))),
                )
                .child(
                    Button::new("picker-confirm-new-folder")
                        .accessible()
                        .primary()
                        .compact()
                        .label("Create Folder")
                        .disabled(!can_create)
                        .on_click(cx.listener(|this, _, w, cx| this.confirm_new_folder(w, cx))),
                ),
        )
    }

    fn headings(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let ui = appearance::ui();
        let recents = self.is_recents();
        let columns: [(&'static str, Sort, bool); 4] = [
            ("Name", Sort::Name, false),
            ("Date Modified", Sort::Modified, false),
            ("Size", Sort::Size, true),
            (if recents { "Where" } else { "Kind" }, Sort::Kind, false),
        ];
        let headings = ColumnHeader::bar(ui, rgb(Color::Border)).children(
            columns
                .into_iter()
                .filter(|(_, key, _)| !compact || matches!(key, Sort::Name | Sort::Size))
                .enumerate()
                .map(|(index, (label, key, trailing))| {
                    let current = self.sort == key && !(recents && key == Sort::Kind);
                    let descending = self.descending;
                    let cell_ui =
                        ColumnHeader::sort_cell(ui, label, trailing).when(current, |header| {
                            header.text_color(ui.palette.text).child(icons::glyph(
                                if descending {
                                    "chevron-down"
                                } else {
                                    "chevron-up"
                                },
                                SPACE_12,
                            ))
                        });
                    let cell_box = column(div().h_full(), key);
                    if recents && key == Sort::Kind {
                        return Description::new(label, Role::ColumnHeader, label)
                            .properties(|node| node.set_column_index(index))
                            .wrap(cell_box.child(cell_ui))
                            .into_any_element();
                    }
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
                            cell_box.id(label).control_feedback().child(cell_ui),
                            cx.listener(move |this, _, _, cx| {
                                this.descending = key.next_descending(this.sort, this.descending);
                                this.sort = key;
                                key.apply(&mut this.entries, this.descending);
                                cx.notify();
                            }),
                        )
                        .into_any_element()
                }),
        );
        Description::new("picker-headings", Role::Row, "Column Headers")
            .properties(|node| node.set_row_index(0))
            .wrap(headings)
    }

    fn list_view(&self, compact: bool, w: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let ui = appearance::file_ui();
        let focused = self.focus.is_focused(w);
        let recents = self.is_recents();
        let now = chrono::Local::now();
        uniform_list(
            "picker-files",
            self.entries.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let entry = &this.entries[i];
                        let directory = entry.kind == EntryKind::Folder;
                        let chosen = this.selected.paths.contains(&entry.path);
                        let focused_selection = chosen && focused;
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
                                        this.navigate_path(path.clone(), true, w, cx);
                                    } else if this.request.mode == Mode::Open
                                        || this.request.mode == Mode::Save
                                    {
                                        this.accept(false, w, cx);
                                    }
                                }
                            }));
                        let detail = if recents {
                            this.sidebar.recent_location(&entry.path)
                        } else {
                            kind_label(entry)
                        };
                        let modified = entry
                            .modified
                            .map(|time| friendly_date(time.into(), now))
                            .unwrap_or_default();
                        let size = entry.size_bytes.map(bytes).unwrap_or_else(|| "--".into());
                        let key = row_id(&entry.path);
                        let row_surface = FileRow::render(ui, i % 2 == 1, chosen, focused)
                            .id(("file", key.0))
                            .mx(SPACE_8)
                            .px(SPACE_8)
                            .child(cell(
                                "name",
                                &entry.name,
                                0,
                                column(FileRow::name(), Sort::Name)
                                    .child(FileRow::icon().child(entry_glyph(
                                        &entry.path,
                                        directory,
                                        18.,
                                    )))
                                    .child(div().min_w_0().truncate().child(entry.name.clone())),
                            ))
                            .when(!compact, |d| {
                                d.child(cell(
                                    "modified",
                                    &modified,
                                    1,
                                    column(FileRow::detail(ui, focused_selection), Sort::Modified)
                                        .child(modified.clone()),
                                ))
                            })
                            .child(cell(
                                "size",
                                &size,
                                if compact { 1 } else { 2 },
                                column(FileRow::detail(ui, focused_selection), Sort::Size)
                                    .child(size.clone()),
                            ))
                            .when(!compact, |d| {
                                d.child(cell(
                                    "kind",
                                    &detail,
                                    3,
                                    column(FileRow::detail(ui, focused_selection), Sort::Kind)
                                        .child(detail.clone()),
                                ))
                            })
                            .on_click({
                                let click = click.clone();
                                move |event, w, cx| click(event, w, cx)
                            });
                        Description::new(("picker-item", key.0), Role::Row, entry.name.clone())
                            .identified_by(key)
                            .properties(|node| {
                                node.set_selected(chosen);
                                node.set_row_index(i + 1);
                                node.set_description(format!("{detail}, {modified}, {size}"));
                                node.set_position_in_set(i + 1);
                                node.set_size_of_set(this.entries.len());
                            })
                            .click(click)
                            .wrap(row_surface)
                    })
                    .collect()
            }),
        )
        .track_scroll(self.scroll.clone())
        .flex_1()
        .min_h_0()
    }

    fn icons_view(&self, w: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let ui = appearance::file_ui();
        let focused = self.focus.is_focused(w);
        let content_width = (w.viewport_size().width - FILE_PICKER_SIDEBAR_WIDTH).max(Pixels::ZERO);
        let cols = FileTile::columns(content_width);
        let stride = FileTile::stride(content_width, cols);
        let rows = self.entries.len().div_ceil(cols);
        uniform_list(
            "picker-icons",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row_ix| {
                        let start = row_ix * cols;
                        let end = (start + cols).min(this.entries.len());
                        let mut line = hrow()
                            .w_full()
                            .h(FILE_TILE_HEIGHT)
                            .px(SPACE_16)
                            .gap(SPACE_6)
                            .items_start();
                        for i in start..end {
                            let entry = this.entries[i].clone();
                            let directory = entry.kind == EntryKind::Folder;
                            let chosen = this.selected.paths.contains(&entry.path);
                            let path = entry.path.clone();
                            let thumb = this.state_root.clone().and_then(|state| {
                                this.thumbnails
                                    .get_for(&state, &entry, cx, |dialog| &mut dialog.thumbnails)
                            });
                            let artwork = if let Some(picture) = thumb {
                                img(picture)
                                    .max_w(FILE_TILE_ART_WIDTH - SPACE_8)
                                    .max_h(FILE_TILE_ART_HEIGHT - SPACE_8)
                                    .rounded(SPACE_4)
                                    .object_fit(ObjectFit::Contain)
                                    .into_any_element()
                            } else {
                                entry_glyph(&entry.path, directory, 48.).into_any_element()
                            };
                            let click: Click = Rc::new(cx.listener(
                                move |this, event: &gpui::ClickEvent, w, cx| {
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
                                            this.navigate_path(path.clone(), true, w, cx);
                                        } else if this.request.mode == Mode::Open
                                            || this.request.mode == Mode::Save
                                        {
                                            this.accept(false, w, cx);
                                        }
                                    }
                                },
                            ));
                            let key = row_id(&entry.path);
                            let tile_click = click.clone();
                            let tile = FileTile::layout(stride)
                                .id(("tile", key.0))
                                .child(FileTile::artwork(ui, chosen).child(artwork))
                                .child(
                                    FileTile::caption_position().child(
                                        FileTile::caption(ui, chosen, focused)
                                            .child(FileTile::label(entry.name.clone(), chosen)),
                                    ),
                                )
                                .on_click(move |event, w, cx| tile_click(event, w, cx));
                            line = line.child(
                                Description::new(("picker-tile", key.0), Role::Row, entry.name)
                                    .identified_by(key)
                                    .properties(|node| {
                                        node.set_selected(chosen);
                                        node.set_position_in_set(i + 1);
                                        node.set_size_of_set(this.entries.len());
                                    })
                                    .click(click)
                                    .wrap(tile),
                            );
                        }
                        line
                    })
                    .collect()
            }),
        )
        .track_scroll(self.scroll.clone())
        .flex_1()
        .min_h_0()
    }

    fn files(&self, compact: bool, w: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let ui = appearance::ui();
        let icons = self.view_mode == ViewMode::Icons && !self.is_recents();
        let has_query = !self.search.read(cx).value().trim().is_empty();
        let status = if !self.loaded {
            "Loading…"
        } else if has_query {
            "No items match your filter"
        } else if self.request.directory {
            "No subfolders here — click Select to choose this folder"
        } else {
            "No matching items"
        };
        let listing = if icons {
            self.icons_view(w, cx).into_any_element()
        } else {
            self.list_view(compact, w, cx).into_any_element()
        };
        Description::new("picker-items", Role::Grid, "Folder contents")
            .focused_with(self.focus.clone())
            .properties(|node| {
                node.set_row_count(self.entries.len() + usize::from(!icons));
                node.set_column_count(if icons {
                    self.columns(w)
                } else if compact {
                    2
                } else {
                    4
                });
                if let Some(path) = &self.selected.cursor {
                    node.set_active_descendant(row_id(path));
                }
                if !self.loaded && self.error.is_none() {
                    node.set_busy();
                }
                if self.request.multiple {
                    node.set_multiselectable();
                }
            })
            .wrap(
                vcolumn()
                    .id("picker-list")
                    .size_full()
                    .min_h_0()
                    .track_focus(&self.focus)
                    .tab_stop(true)
                    .when(!icons, |d| d.child(self.headings(compact, cx)))
                    .when(self.entries.is_empty() && self.error.is_none(), |d| {
                        d.child(
                            Description::new("listing-status", Role::Status, status)
                                .properties(|node| node.set_live(Live::Polite))
                                .wrap(EmptyFiles::layout(ui).child(status)),
                        )
                    })
                    .when(!self.entries.is_empty(), |d| d.child(listing)),
            )
    }

    fn footer_summary(&self) -> Option<String> {
        let count = self.selected.paths.len();
        if count > 1 {
            return Some(format!("{count} items selected"));
        }
        if self.request.directory && !self.is_recents() {
            let chosen = self
                .selected
                .paths
                .iter()
                .next()
                .map(|path| places::folder_name(path))
                .unwrap_or_else(|| places::folder_name(&self.folder));
            return Some(format!("Folder: {chosen}"));
        }
        None
    }

    fn footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let ui = appearance::ui();
        let mut footer = vcolumn()
            .min_h(FILE_PICKER_FOOT_HEIGHT)
            .flex_shrink_0()
            .justify_center()
            .gap(SPACE_8)
            .p(SPACE_12)
            .border_t(BORDER)
            .border_color(rgb(Color::Border))
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    Description::new("picker-error", Role::Alert, error.clone())
                        .properties(|node| node.set_live(Live::Assertive))
                        .wrap(div().text_color(ui.palette.danger).child(error)),
                )
            })
            .when(self.request.mode == Mode::Save, |d| {
                d.child(
                    hrow()
                        .gap(SPACE_8)
                        .child(div().text_color(rgb(Color::TextMuted)).child("File name"))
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
                div()
                    .truncate()
                    .text_color(rgb(Color::TextMuted))
                    .child(names),
            ));
        }
        let mut actions = hrow().flex_wrap().gap(SPACE_8);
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
                            ICON,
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
                    hrow()
                        .gap(SPACE_8)
                        .child(div().text_color(rgb(Color::TextMuted)).child(label.clone()))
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
        if let Some(summary) = self.footer_summary() {
            actions = actions.child(
                ui.ellipsis(summary, Text::Caption)
                    .text_color(rgb(Color::TextMuted)),
            );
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
                        vcolumn()
                            .id("replace-card")
                            .tab_group()
                            .gap(SPACE_12)
                            .p(SPACE_20)
                            .rounded(RADIUS_CARD)
                            .bg(rgb(Color::Card))
                            .border(BORDER)
                            .border_color(rgb(Color::CardBorder))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(semantics::text(
                                "replace-detail",
                                "Saving will replace the existing file.",
                                div()
                                    .text_color(rgb(Color::TextMuted))
                                    .child("Saving will replace the existing file."),
                            ))
                            .child(
                                hrow()
                                    .justify_end()
                                    .gap(SPACE_8)
                                    .child(
                                        Button::new("cancel-replace-button")
                                            .accessible()
                                            .label("Cancel")
                                            .track_focus(&self.cancel_replace)
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.dismiss_replace(w, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("confirm-replace-button")
                                            .accessible()
                                            .primary()
                                            .label("Replace")
                                            .track_focus(&self.confirm_replace)
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.accept(true, w, cx)
                                            })),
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
        Sort::Name => element.flex_1().min_w_0().pr(SPACE_8),
        Sort::Modified => element
            .w(FILE_PICKER_MODIFIED_WIDTH)
            .flex_shrink_0()
            .pr(SPACE_8),
        Sort::Size => element
            .w(FILE_PICKER_SIZE_WIDTH)
            .text_right()
            .flex_shrink_0()
            .pr(SPACE_8),
        Sort::Kind => element.w(FILE_PICKER_KIND_WIDTH).flex_shrink_0(),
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
        let compact = w.viewport_size().width < FILE_PICKER_COMPACT_WIDTH;
        self.0
            .update(cx, |dialog, cx| match self.1 {
                Part::Sidebar => dialog.sidebar(cx).into_any_element(),
                Part::Header => dialog.input_header(cx).into_any_element(),
                Part::Files => dialog.files(compact, w, cx).into_any_element(),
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
            .bg(rgb(Color::Window))
            .capture_key_down(cx.listener(Self::key))
            .on_key_down(cx.listener(Self::escape))
            .text_color(rgb(Color::Text))
            .font_family(appearance::interface_family())
            .text_size(appearance::geometry().font(Text::Body))
            .child(section(
                &self.sections.sidebar,
                div().w(FILE_PICKER_SIDEBAR_WIDTH).h_full().flex_shrink_0(),
            ))
            .child(
                vcolumn()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(section(
                        &self.sections.header,
                        div().h(TOOLBAR_HEIGHT).w_full().flex_shrink_0(),
                    ))
                    .children(self.new_folder_bar(cx))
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
