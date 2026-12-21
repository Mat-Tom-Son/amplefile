//! The message owns its wrapping, paragraph rhythm, link hit testing and selection.
//! GPUI measures text at each block's real width, including nested list indents.
use super::*;
use crate::appearance::theme::Color;
use crate::chat_file_links::{self, FileLinks};
use amplefile_desktop::ui::tokens::*;
use gpui::{
    ClipboardItem, FontStyle, FontWeight, HighlightStyle, MouseButton, Pixels, Point, SharedString,
    StyledText, TextLayout, div,
};
use markdown::mdast::Node;
use std::ops::Range;

mod document;
mod layout;
use document::{Block, Document, Mark, Section, parse};
use gpui_component::ActiveTheme;
type Caret = (usize, usize);

/// Accessibility exposes a single rectangle per link. When text wraps,
/// target the final fragment so the center is still on the link. The
/// rectangle between the two carets can be empty or over unrelated text.
fn link_fragment(
    left: Pixels,
    start: Point<Pixels>,
    end: Point<Pixels>,
    line_height: Pixels,
) -> gpui::Bounds<Pixels> {
    let x = if end.y > start.y { left } else { start.x };
    gpui::Bounds::from_corners(
        gpui::point(x.min(end.x), end.y),
        gpui::point(x.max(end.x).max(x.min(end.x) + BORDER), end.y + line_height),
    )
}

pub struct Prose {
    links: Option<Entity<FileLinks>>,
    source: SharedString,
    parsing: bool,
    document: Document,
    width: f32,
    focus: FocusHandle,
    anchor: Caret,
    caret: Caret,
    dragging: bool,
    hovered: Option<(usize, usize)>,
    copied_code: Option<(usize, std::time::Instant)>,
    layouts: Vec<TextLayout>,
}
impl Prose {
    pub(super) fn waiting_for_layout(&self) -> bool {
        self.parsing && self.document.blocks.is_empty()
    }

    fn show(&mut self, document: Document, cx: &mut Context<Self>) {
        if let Some(links) = &self.links {
            let mut seen = std::collections::HashSet::new();
            let names = document
                .blocks
                .iter()
                .flat_map(|b| &b.spans)
                .filter_map(|(_, m)| m.file.as_ref())
                .filter(|name| seen.insert(*name))
                .cloned();
            links.update(cx, |cache, cx| cache.request(names, cx));
        }
        self.document = document;
        self.anchor = (0, 0);
        self.caret = (0, 0);
        self.dragging = false;
        self.hovered = None;
    }

    fn update(&mut self, source: SharedString, width: f32, cx: &mut Context<Self>) {
        self.width = width;
        if self.source == source {
            return;
        }
        self.source = source.clone();
        if self.parsing {
            return;
        }
        let theme = cx.theme().highlight_theme.clone();
        if source.len() <= 4096 && !source.contains("```") && !source.contains("~~~") {
            let blocks = parse(&source, Some(&theme));
            self.show(blocks, cx);
            return;
        }
        // Keep one parse in flight per visible message. Continue a growing
        // stream from the most recent snapshot once this parse has completed.
        self.parsing = true;
        cx.spawn(async move |this, cx| {
            let mut snapshot = source;
            loop {
                let theme = theme.clone();
                let parsed = cx
                    .background_executor()
                    .spawn(async move {
                        let blocks = parse(&snapshot, Some(&theme));
                        (snapshot, blocks)
                    })
                    .await;
                let next = this.update(cx, |s, cx| {
                    let (source, blocks) = parsed;
                    let caught_up = source == s.source;
                    if caught_up || s.source.starts_with(source.as_ref()) {
                        s.show(blocks, cx);
                        cx.notify();
                    }
                    s.parsing = !caught_up;
                    (!caught_up).then(|| s.source.clone())
                });
                let Ok(Some(source)) = next else { break };
                snapshot = source;
            }
        })
        .detach();
    }
    fn hit(&self, p: Point<Pixels>) -> Option<Caret> {
        let i = self
            .layouts
            .iter()
            .position(|layout| layout.bounds().contains(&p))
            .or_else(|| {
                self.layouts
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, layout)| {
                        let bounds = layout.bounds();
                        let dx = (bounds.left() - p.x)
                            .max(p.x - bounds.right())
                            .max(gpui::Pixels::ZERO);
                        let dy = (bounds.top() - p.y)
                            .max(p.y - bounds.bottom())
                            .max(gpui::Pixels::ZERO);
                        (dy, dx)
                    })
                    .map(|(i, _)| i)
            })?;
        let byte = self.layouts[i]
            .index_for_position(p)
            .unwrap_or_else(|end| end);
        Some((i, byte))
    }
    fn file_target<'a>(&self, mark: &Mark, cx: &'a App) -> Option<&'a PathBuf> {
        self.links.as_ref()?.read(cx).target(mark.file.as_deref()?)
    }
    fn link_at(&self, p: Point<Pixels>, cx: &App) -> Option<(usize, usize)> {
        let (i, _) = self.hit(p)?;
        if !self.layouts[i].bounds().contains(&p) {
            return None;
        }
        let byte = self.layouts[i].index_for_position(p).ok()?;
        let span = self
            .document
            .blocks
            .get(i)?
            .spans
            .iter()
            .position(|(r, m)| {
                r.contains(&byte) && (m.link.is_some() || self.file_target(m, cx).is_some())
            })?;
        Some((i, span))
    }
    fn open_mark(&self, block: usize, index: usize, w: &mut Window, cx: &mut App) {
        let Some((_, mark)) = self
            .document
            .blocks
            .get(block)
            .and_then(|b| b.spans.get(index))
        else {
            return;
        };
        if let Some(url) = &mark.link {
            cx.open_url(url);
        } else if let Some(cache) = &self.links
            && let Some(name) = mark.file.clone()
            && let Some(expected) = self.file_target(mark, cx).cloned()
        {
            cache.update(cx, |links, cx| links.reveal(name, expected, w, cx));
        }
    }

    fn start_selection(&mut self, p: Point<Pixels>, clicks: usize) {
        let Some((i, byte)) = self.hit(p) else { return };
        let block = &self.document.blocks[i];
        self.dragging = clicks == 1;
        let range = match clicks {
            1 => byte..byte,
            2 => {
                let split = |c: char| !(c.is_alphanumeric() || c == '_');
                let left = block.text[..byte]
                    .char_indices()
                    .rev()
                    .find(|(_, c)| split(*c))
                    .map_or(0, |(n, c)| n + c.len_utf8());
                let right = block.text[byte..]
                    .find(split)
                    .map_or(block.text.len(), |n| byte + n);
                left..right
            }
            _ => 0..block.text.len(),
        };
        self.anchor = (i, range.start);
        self.caret = (i, range.end);
    }
    fn selected(&self, i: usize, len: usize) -> Range<usize> {
        let (start, end) = (self.anchor.min(self.caret), self.anchor.max(self.caret));
        let lo = if i < start.0 {
            len
        } else if i == start.0 {
            start.1.min(len)
        } else {
            0
        };
        let hi = if i > end.0 {
            0
        } else if i == end.0 {
            end.1.min(len)
        } else {
            len
        };
        lo..hi.max(lo)
    }
    fn copy_code(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(block) = self.document.blocks.get(index).filter(|b| b.literal_code) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(block.text.clone()));
        let stamp = (index, std::time::Instant::now());
        self.copied_code = Some(stamp);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.copied_code == Some(stamp) {
                    s.copied_code = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn selected_text(&self) -> String {
        let mut text = String::new();
        for (i, block) in self.document.blocks.iter().enumerate() {
            let range = self.selected(i, block.text.len());
            if !range.is_empty() {
                if !text.is_empty() {
                    text.push(if block.column.is_some_and(|column| column > 0) {
                        '\t'
                    } else {
                        '\n'
                    });
                }
                text.push_str(&block.text[range]);
            }
        }
        text
    }
}
pub fn message(
    id: &str,
    source: SharedString,
    width: f32,
    links: Option<Entity<FileLinks>>,
    w: &mut Window,
    cx: &mut App,
) -> Entity<Prose> {
    // Code syntax colors are resolved during parsing, alongside the text runs.
    let appearance = crate::appearance::revision();
    let key = if let Some(links) = &links {
        format!("prose-{id}-{appearance}-{:?}", links.entity_id())
    } else {
        format!("prose-{id}-{appearance}")
    };
    let view = w.use_keyed_state(SharedString::from(key), cx, |_, cx| {
        if let Some(cache) = &links {
            cx.observe(cache, |_, _, cx| cx.notify()).detach();
        }
        Prose {
            links,
            source: SharedString::default(),
            parsing: false,
            document: Document::default(),
            width,
            focus: cx.focus_handle(),
            anchor: (0, 0),
            caret: (0, 0),
            dragging: false,
            hovered: None,
            copied_code: None,
            layouts: vec![],
        }
    });
    if view.read(cx).source != source || view.read(cx).width != width {
        view.update(cx, |view, cx| {
            view.update(source, width, cx);
            cx.notify();
        });
    }
    view
}
impl Render for Prose {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::appearance as style;
        use gpui_component::ActiveTheme;
        let width = self.width;
        let blocks = &self.document.blocks;
        let root = div()
            .id("prose")
            .flex()
            .flex_col()
            .w(gpui::Pixels::from(width))
            .flex_shrink_0()
            .track_focus(&self.focus)
            .key_context("ChatProse")
            .cursor_text()
            .when(
                self.hovered
                    .and_then(|(i, j)| self.file_target(&blocks[i].spans[j].1, cx))
                    .is_some(),
                |d| d.cursor_default(),
            )
            .font_family(style::reading_family())
            .text_size(gpui::Pixels::from(style::reading_size()))
            .line_height(gpui::Pixels::from(style::reading_leading()))
            .on_hover(cx.listener(|s, inside: &bool, _, cx| {
                if !inside && s.hovered.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &gpui::MouseDownEvent, w, cx| {
                    s.focus.focus(w);
                    s.start_selection(e.position, e.click_count);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &gpui::MouseMoveEvent, _, cx| {
                if s.dragging && e.dragging() {
                    if let Some(pos) = s.hit(e.position)
                        && s.caret != pos
                    {
                        s.caret = pos;
                        cx.notify();
                    }
                } else {
                    let hovered = s.link_at(e.position, cx);
                    if s.hovered != hovered {
                        s.hovered = hovered;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &gpui::MouseUpEvent, w, cx| {
                    if s.dragging
                        && let Some(pos) = s.hit(e.position)
                    {
                        s.caret = pos;
                        if s.anchor == pos
                            && let Some((i, j)) = s.link_at(e.position, cx)
                        {
                            s.open_mark(i, j, w, cx);
                        }
                    }
                    s.dragging = false;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, e: &gpui::MouseUpEvent, _, cx| {
                    if s.dragging
                        && let Some(pos) = s.hit(e.position)
                    {
                        s.caret = pos;
                        s.dragging = false;
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(|s, _: &CopyChatSelection, _, cx| {
                let text = s.selected_text();
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }));
        self.layouts.clear();
        let mut spans = Vec::with_capacity(blocks.len());
        let mut metrics = layout::Measures::new(&self.document, w);
        for (i, b) in blocks.iter().enumerate() {
            let selected = if self.focus.is_focused(w) {
                self.selected(i, b.text.len())
            } else {
                0..0
            };
            let mut runs = vec![];
            let mut base = w.text_style();
            base.font_family = style::reading_family();
            if b.heading > 0 || b.header_cell {
                base.font_weight = FontWeight::SEMIBOLD;
            }
            for (j, (range, m)) in b.spans.iter().enumerate() {
                let mut highlight = m.syntax.unwrap_or_default();
                if m.bold {
                    highlight.font_weight = Some(FontWeight::BOLD);
                }
                if m.italic {
                    highlight.font_style = Some(FontStyle::Italic);
                }
                if m.code {
                    highlight.background_color = Some(style::rgb(Color::Button).into());
                }
                if m.strike {
                    highlight.strikethrough = Some(gpui::StrikethroughStyle {
                        thickness: BORDER,
                        ..Default::default()
                    });
                }
                if m.link.is_some() || self.file_target(m, cx).is_some() {
                    highlight.color = Some(style::rgb(Color::AccentText).into());
                    if self.hovered == Some((i, j)) {
                        highlight.underline = Some(gpui::UnderlineStyle {
                            thickness: BORDER,
                            ..Default::default()
                        });
                    }
                }
                let mut run = base.clone().highlight(highlight).to_run(0);
                if m.code || b.literal_code {
                    run.font.family = style::code_family();
                } else if m.bold || b.heading > 0 || b.header_cell {
                    run.font.family = style::strong_reading_family();
                }
                let start = selected.start.clamp(range.start, range.end);
                let end = selected.end.clamp(range.start, range.end);
                for (len, selected) in [
                    (start - range.start, false),
                    (end - start, true),
                    (range.end - end, false),
                ] {
                    if len > 0 {
                        let mut run = run.clone();
                        run.len = len;
                        if selected {
                            run.background_color = Some(cx.theme().selection);
                        }
                        runs.push(run);
                    }
                }
            }
            if b.column.is_some() {
                metrics.measure_cell(i, &b.text, &runs, w);
            }
            let text = StyledText::new(b.text.clone()).with_runs(runs);
            self.layouts.push(text.layout().clone());
            spans.push(text);
        }
        let mut links = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            for (j, (range, mark)) in block.spans.iter().enumerate() {
                let (role, name) = if mark.link.is_some() {
                    (accesskit::Role::Link, block.text[range.clone()].to_owned())
                } else if let Some(target) = self.file_target(mark, cx) {
                    (accesskit::Role::Button, places::folder_name(target))
                } else {
                    continue;
                };
                let range = range.clone();
                let layout = self.layouts[i].clone();
                let id = crate::accessibility::id((i, j)).0;
                let click = std::rc::Rc::new(
                    cx.listener(move |prose, _, w, cx| prose.open_mark(i, j, w, cx)),
                );
                links.push(
                    crate::semantics::Description::new(("reply-link", id), role, name)
                        .properties(|node| {
                            if let Some(link) = &mark.link {
                                node.set_description(link.clone());
                            }
                        })
                        .geometry(move || {
                            let start = layout.position_for_index(range.start)?;
                            let end = layout.position_for_index(range.end)?;
                            Some(link_fragment(
                                layout.bounds().left(),
                                start,
                                end,
                                layout.line_height(),
                            ))
                        })
                        .click(click)
                        .wrap(div().absolute().size_0()),
                );
            }
        }
        root.child(layout::flow(
            &self.document.sections,
            blocks,
            &metrics,
            &mut spans.into_iter(),
            width,
            &mut |index| {
                let copied = self.copied_code.is_some_and(|(i, _)| i == index);
                crate::controls::Button::new(("copy-code", index))
                    .ghost()
                    .compact()
                    .h(TOOL_HEIGHT)
                    .px(SPACE_7)
                    .cursor_default()
                    .accessible_as(
                        accesskit::Role::Button,
                        if copied { "Copied Code" } else { "Copy Code" },
                    )
                    .tooltip(if copied { "Copied Code" } else { "Copy Code" })
                    .child(
                        gpui::svg()
                            .path(if copied { "check-20" } else { "copy" })
                            .size(SPACE_14)
                            .text_color(style::rgb(Color::TextMuted)),
                    )
                    .child(if copied { "Copied" } else { "Copy" })
                    .on_click(cx.listener(move |s, _, _, cx| s.copy_code(index, cx)))
                    .into_any_element()
            },
        ))
        .children(links)
        .into_any_element()
    }
}
actions!(chat_prose, [CopyChatSelection]);
pub fn bind(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        if cfg!(target_os = "macos") {
            "cmd-c"
        } else {
            "ctrl-c"
        },
        CopyChatSelection,
        Some("ChatProse"),
    )]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessibility_can_click_the_final_line_of_a_wrapped_link() {
        use gpui::{Pixels, point};
        let at = |x: f32, y: f32| point(Pixels::from(x), Pixels::from(y));
        let link = link_fragment(
            Pixels::from(10.),
            at(190., 20.),
            at(56., 42.),
            Pixels::from(22.),
        );
        assert_eq!(link.origin, at(10., 42.));
        assert_eq!(link.bottom_right(), at(56., 64.));
        let inline = link_fragment(
            Pixels::from(10.),
            at(40., 18.),
            at(85., 18.),
            Pixels::from(21.),
        );
        assert_eq!(inline.origin, at(40., 18.));
        assert_eq!(inline.bottom_right(), at(85., 39.));
    }

    #[test]
    fn nested_lists_keep_markers_and_whole_utf8_spans() {
        let body = parse(
            "Intro\n\n3. **Résumé** and `notes.md`\n   - [Guide](https://example.org/)\n\nEnd",
            None,
        )
        .blocks;
        assert_eq!(body.len(), 4);
        assert_eq!(body[1].marker.as_deref(), Some("3."));
        assert_ne!(body[2].list, body[1].list);
        assert_eq!(body[2].marker.as_deref(), Some("◦"));
        let (range, mark) = &body[1].spans[0];
        assert_eq!(&body[1].text[range.clone()], "Résumé");
        assert!(mark.bold);
        assert!(body[1].spans.iter().any(|(_, m)| m.code));
        assert_eq!(
            body[2].spans[0].1.link.as_deref(),
            Some("https://example.org/")
        );
    }
    #[test]
    fn fenced_code_labels_and_copies_preserve_the_source() {
        let doc = parse("```TSX\n  abc  \n\n```\n\n```\nliteral\n```", None);
        assert!(matches!(&doc.sections[0], Section::Code { label, .. } if label == "TypeScript"));
        assert_eq!(doc.blocks[0].text, "  abc  \n");
        assert!(matches!(&doc.sections[1], Section::Code { label, .. } if label == "Code"));
    }
    #[test]
    fn prose_does_not_dispatch_arbitrary_os_urls() {
        let body = parse("[one](file:///etc/passwd) [two](javascript:ignored)", None).blocks;
        assert_eq!(body[0].text, "one two");
        assert!(body[0].spans.iter().all(|(_, m)| m.link.is_none()));
    }
    #[test]
    fn mixed_reply_links_follow_reading_order_and_code_stays_literal() {
        let d = parse(
            "Choose minutes.txt.\n\n| Report | Note |\n|---|---|\n| [Review][plan] | `budget.csv` |\n\n```sh\ncat minutes.txt\n```\n\n> See after.md\n\n![Diagram](https://example.org/diagram.png)\n\n[plan]: reports/Plan%20Notes.md#L2",
            None,
        );
        let candidates = d
            .blocks
            .iter()
            .flat_map(|b| &b.spans)
            .filter_map(|(_, m)| m.file.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            [
                "minutes.txt",
                "reports/Plan Notes.md",
                "budget.csv",
                "after.md"
            ]
        );
        assert!(d.blocks.iter().any(|b| b.literal_code
            && b.text == "cat minutes.txt"
            && b.spans.iter().all(|(_, m)| m.file.is_none())));
        assert!(matches!(d.sections[1],Section::Table{ref rows,..} if rows.len()==2));
    }
}
