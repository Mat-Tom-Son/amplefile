//! Paint one visible file and route its pointer and accessibility actions.
use super::*;
use crate::file_icons::EntryIcon;
use amplefile_desktop::ui::{FileArtwork, FileRow, ResultColumns};

fn table_cell(
    accessible: bool,
    column: usize,
    label: &str,
    content: impl IntoElement,
) -> gpui::AnyElement {
    if accessible {
        Description::new(("file-cell", column), Role::Cell, label)
            .properties(|node| node.set_column_index(column))
            .wrap(content)
            .into_any_element()
    } else {
        content.into_any_element()
    }
}

fn entry_glyph(
    artwork: &EntryIcon,
    styles: &HashMap<String, crate::folder_panel::FolderStyle>,
    size: Pixels,
    show_label: bool,
    opacity: Option<f32>,
    badge: bool,
) -> gpui::AnyElement {
    match artwork {
        EntryIcon::Folder(id) => {
            let style = id.as_ref().and_then(|id| styles.get(id));
            let folder = if style.is_some_and(|style| style.icon.is_some()) {
                styled_glyph(true, true, style, f32::from(size) * 1.16)
            } else {
                crate::views::file_folder_art(style, size)
            };
            folder
                .when(badge, |glyph| glyph.child(link_badge(false)))
                .when_some(opacity, |glyph, opacity| glyph.opacity(opacity))
                .into_any_element()
        }
        EntryIcon::File(icon) => {
            let image = icon
                .render(size, show_label)
                .when_some(opacity, |glyph, opacity| glyph.opacity(opacity));
            if badge {
                div()
                    .relative()
                    .size(size)
                    .flex_shrink_0()
                    .child(image)
                    .child(link_badge(false))
                    .into_any_element()
            } else {
                image.into_any_element()
            }
        }
    }
}
impl FileManager {
    pub(super) fn entry(
        &mut self,
        i: usize,
        layout: &RowLayout,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let file = &self.entries[i];
        let folder = file.kind == EntryKind::Folder;
        let spotlighted = folder && self.tour.is_expected_folder(&file.path);
        let changed = self.worker_changed(&file.path);
        let selected = self.selected.contains(&file.path);
        let cut = crate::file_clipboard::is_cut(&file.path, cx);
        let hidden = file.name.starts_with('.');
        let name_opacity = if cut {
            Some(0.45)
        } else if hidden {
            Some(0.55)
        } else {
            None
        };
        let RowLayout {
            focused,
            grid,
            accessible,
            tile_stride,
            ui,
            column_widths: [date_width, size_width, kind_width],
            ..
        } = *layout;
        let link = self.entries.link_label(&file.path);
        let is_link = link.is_some();
        let icon_opacity = (link == Some("Broken Link"))
            .then_some(0.5)
            .or(name_opacity);
        let connected = self.entry_icons.contains_folder(&file.path);
        let mut kind = (accessible || !grid && kind_width > Pixels::ZERO && self.special.is_none())
            .then(|| {
                link.map(str::to_owned).unwrap_or_else(|| {
                    if folder && connected {
                        "Connected Folder".into()
                    } else {
                        kind_label(file)
                    }
                })
            });
        let mut modified = file
            .modified
            .zip(layout.now)
            .map(|(time, now)| friendly_date(chrono::DateTime::from(time), now));
        let mut size = if grid && !accessible {
            None
        } else if folder {
            match self.measurement(&file.path) {
                Some(item_info::Measurement::Ready(value)) => Some(measured_size_text(value)),
                _ => None,
            }
        } else {
            file.size_bytes.map(bytes)
        };
        let draggable = !connected;
        let picture = grid
            .then(|| self.thumbs.get(&self.state, file, cx))
            .flatten();
        let artwork = self.entry_icons.get(file);
        let glyph = |size, badge| {
            entry_glyph(
                artwork,
                &self.extras.styles,
                size,
                grid,
                icon_opacity,
                badge,
            )
        };
        let name_text: SharedString = file.name.clone().into();
        // Accessible descriptions share the displayed metadata. When no
        // description is needed, give each value directly to its cell.
        let cell_text = |value: &mut Option<String>, empty: &'static str| -> SharedString {
            let value = if accessible {
                value.clone()
            } else {
                value.take()
            };
            value.map_or_else(|| empty.into(), Into::into)
        };
        let out = if grid {
            FileTile::layout(tile_stride)
        } else {
            FileRow::render(ui, i % 2 == 1, selected, focused)
        };
        let mut out = out
            .id(("entry", i))
            .when(selected && spotlighted, |d| {
                d.relative().children(self.tour.mark(tour::Step::Open, cx))
            })
            .when(!grid, |d| d.transition_feedback(110, None))
            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                let mods = event.modifiers();
                this.select(i, mods.shift, mods.control || mods.platform, w, cx);
                if let Some(path) = this.entries.get(i).map(|entry| entry.path.clone()) {
                    // Some X11 devices count clicks across top-level windows.
                    // A double-click opens only the row pressed in this view.
                    let previous = this.last_entry_click.replace(path.clone());
                    if event.click_count() == 2 && previous.as_ref() == Some(&path) {
                        this.last_entry_click = None;
                        if this.entries[i].kind == EntryKind::Folder
                            && (mods.control || mods.platform)
                        {
                            cx.emit(tabs::TabEvent::Open(path));
                        } else {
                            this.open_entry(i, w, cx);
                        }
                    }
                }
            }));
        if grid {
            let artwork = if !selected
                && !is_link
                && picture.is_none()
                && let EntryIcon::File(icon @ FileArtwork::Document { .. }) = artwork
            {
                let size = tokens::FILE_TILE_ICON;
                let art = icon
                    .render(size, true)
                    .when_some(icon_opacity, |art, opacity| art.opacity(opacity));
                FileTile::position_artwork(art, tile_stride, FileArtwork::document_size(size))
                    .into_any_element()
            } else {
                let art = match picture {
                    Some(pic) => gpui::img(pic)
                        .w(tokens::FILE_THUMBNAIL_WIDTH)
                        .h(tokens::FILE_THUMBNAIL_HEIGHT)
                        .rounded(tokens::SPACE_3)
                        .object_fit(gpui::ObjectFit::Contain)
                        .when_some(icon_opacity, |icon, opacity| icon.opacity(opacity))
                        .into_any_element(),
                    None => glyph(tokens::FILE_TILE_ICON, false),
                };
                FileTile::artwork(ui, selected)
                    .child(art)
                    .when(is_link, |icon| icon.relative().child(link_badge(true)))
                    .into_any_element()
            };
            let name = FileTile::caption(ui, selected, focused)
                .when_some(name_opacity, |name, opacity| name.opacity(opacity))
                .when(changed, |name| {
                    name.child(worker_change_dot(&file.path, selected && focused))
                })
                .child(name_text);
            let caption = if selected {
                icon_caption::deferred(FileTile::caption_position().child(name))
            } else {
                FileTile::position_caption(name).into_any_element()
            };
            out = out.child(artwork).child(caption);
        } else if self.special == Some(SpecialPlace::Recents) {
            let date = cell_text(&mut modified, "--");
            let icon = glyph(ui.metrics.file_icon(), false);
            let location: SharedString = self.recent_location(&file.path).into();
            out = out
                .child(table_cell(
                    accessible,
                    0,
                    &name_text,
                    FileRow::name()
                        .flex_1()
                        .child(FileRow::icon().child(icon))
                        .child(
                            div()
                                .truncate()
                                .when_some(name_opacity, |name, opacity| name.opacity(opacity))
                                .child(name_text.clone()),
                        ),
                ))
                .child(table_cell(
                    accessible,
                    1,
                    &date,
                    ResultColumns::detail(FileRow::detail(ui, selected && focused))
                        .child(date.clone()),
                ))
                .child(table_cell(
                    accessible,
                    2,
                    &location,
                    ResultColumns::location(FileRow::detail(ui, selected && focused))
                        .child(location.clone()),
                ));
        } else {
            let mut name = FileRow::name()
                .id(("entry-name", i))
                .max_w_full()
                .min_w_0()
                .pr(tokens::SPACE_10)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.finish_rectangle(cx);
                    }),
                )
                .child(FileRow::icon().child(glyph(ui.metrics.file_icon(), is_link)))
                .child(
                    div()
                        .min_w_0()
                        .when_some(name_opacity, |name, opacity| name.opacity(opacity))
                        .truncate()
                        .child(name_text.clone()),
                )
                .when(changed, |r| {
                    r.child(worker_change_dot(&file.path, selected && focused))
                });
            if draggable {
                let drag = crate::transfers::Dragged::from_row(file.path.clone(), cx.weak_entity());
                name = name.on_drag(drag, |drag, _, window, cx| drag.begin(window, cx));
            }
            out = out.child(table_cell(
                accessible,
                0,
                &name_text,
                row().flex_1().min_w_0().child(name),
            ));
            // Keep unused name-column space out of the drag hitbox.
            for (column, (width, text, trailing)) in [
                (date_width, cell_text(&mut modified, "--"), false),
                (size_width, cell_text(&mut size, "--"), true),
                (kind_width, cell_text(&mut kind, ""), false),
            ]
            .into_iter()
            .filter(|(width, _, _)| *width > Pixels::ZERO)
            .enumerate()
            {
                out = out.child(table_cell(
                    accessible,
                    column + 1,
                    &text,
                    FileRow::detail(ui, selected && focused)
                        .w(width)
                        .flex_shrink_0()
                        .when(hidden, |cell| cell.opacity(0.55))
                        .when(trailing, |cell| {
                            cell.pr(tokens::FILE_SIZE_INSET).text_right()
                        })
                        .child(text.clone()),
                ));
            }
        }
        if (grid || self.special.is_some()) && draggable {
            let drag = crate::transfers::Dragged::from_row(file.path.clone(), cx.weak_entity());
            out = out.on_drag(drag, |drag, _, window, cx| drag.begin(window, cx));
        }
        if folder {
            out = crate::transfers::destination(
                out.when(grid && layout.drop_feedback, |out| {
                    out.transition_feedback(110, None)
                })
                .when(layout.dragging, |out| {
                    crate::transfers::drop_feedback(
                        out.occlude(),
                        amplefile_desktop::ui::tokens::DROP_TARGET_OUTLINE,
                        true,
                    )
                }),
                file.path.clone(),
                cx,
            )
            .on_mouse_down(
                gpui::MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    if let Some(entry) = this
                        .entries
                        .get(i)
                        .filter(|entry| entry.kind == EntryKind::Folder)
                    {
                        cx.emit(tabs::TabEvent::OpenLocation(
                            Location::Folder(entry.path.clone()),
                            true,
                        ));
                    }
                    cx.stop_propagation();
                }),
            );
        }
        let out = out.on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |this, event: &gpui::MouseDownEvent, w, cx| {
                cx.stop_propagation();
                this.open_item_menu(i, event.position, false, w, cx);
            }),
        );
        let out = if selected && spotlighted {
            self.tour.opening_folder(out)
        } else {
            out.into_any_element()
        };
        if !accessible {
            return out;
        }
        let key = row_id(&file.path);
        let columns = layout.columns;
        let position = file.path.clone();
        let description = Description::new(
            ("file-row", key.0),
            if grid { Role::GridCell } else { Role::Row },
            file.name.clone(),
        )
        .identified_by(key)
        .properties(|node| {
            let mut detail = kind.into_iter().collect::<Vec<_>>();
            detail.extend(modified);
            detail.extend(size);
            if changed {
                detail.push("Changed by the Worker".into());
            }
            if cut {
                detail.push("Cut".into());
            }
            if self.special == Some(SpecialPlace::Recents)
                && let Some(parent) = position.parent()
            {
                detail.push(parent.display().to_string());
            }
            node.set_description(detail.join(", "));
            node.set_selected(selected);
            node.set_position_in_set(i + 1);
            node.set_size_of_set(self.entries.len());
            if grid {
                node.set_row_index(i / columns);
                node.set_column_index(i % columns);
                node.set_row_index_text(format!("Row {}", i / columns + 1));
                node.set_column_index_text(format!("Column {}", i % columns + 1));
            } else {
                node.set_row_index(i + 1);
            }
        })
        .actions(
            &[Action::Focus, Action::Click, Action::ScrollIntoView],
            Rc::new(cx.listener(move |this, request: &ActionRequest, w, cx| {
                let Some(index) = this.entries.index(&position) else {
                    return;
                };
                if request.action == Action::Click
                    && this.tour.is_expected_folder(&position)
                    && this.entries[index].kind == EntryKind::Folder
                {
                    this.open_entry(index, w, cx);
                    return;
                }
                if request.action != Action::ScrollIntoView {
                    this.select(index, false, false, w, cx);
                    return;
                }
                let row = index / this.columns(w);
                match request.data {
                    Some(ActionData::ScrollHint(ScrollHint::TopEdge | ScrollHint::TopLeft)) => {
                        this.scroll.scroll_to_item_strict(row, ScrollStrategy::Top);
                    }
                    Some(ActionData::ScrollHint(
                        ScrollHint::BottomEdge | ScrollHint::BottomRight,
                    )) => {
                        this.scroll
                            .scroll_to_item_strict(row, ScrollStrategy::Bottom);
                    }
                    _ => this.scroll.scroll_to_item(row, ScrollStrategy::Center),
                }
                cx.notify();
            })),
        );
        let description = if spotlighted {
            description.with_parent(tour::dialog_id())
        } else {
            description
        };
        description.wrap(out).into_any_element()
    }
}
