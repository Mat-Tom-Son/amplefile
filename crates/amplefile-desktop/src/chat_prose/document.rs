//! Parse one reply into reading-order text runs and block layout. Only literal
//! text inside a fenced or indented code block bypasses file recognition.
use super::*;
use gpui_component::highlighter::{HighlightTheme, SyntaxHighlighter};
use std::collections::HashMap;
type References<'a> = HashMap<&'a str, &'a str>;

#[derive(Clone, Default)]
pub(super) struct Mark {
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) code: bool,
    pub(super) strike: bool,
    pub(super) link: Option<String>,
    pub(super) file: Option<String>,
    pub(super) explicit_link: bool,
    pub(super) syntax: Option<HighlightStyle>,
}
#[derive(Default)]
pub(super) struct Block {
    pub(super) text: String,
    pub(super) spans: Vec<(Range<usize>, Mark)>,
    pub(super) marker: Option<String>,
    pub(super) depth: usize,
    pub(super) heading: u8,
    pub(super) header_cell: bool,
    pub(super) follows_cell: bool,
    pub(super) literal_code: bool,
}
impl Block {
    fn inline(&mut self, node: &Node, mut mark: Mark, refs: &References<'_>) -> Option<()> {
        let literal = match node {
            Node::Text(t) => Some(t.value.replace('\n', " ")),
            Node::Break(_) => Some("\n".into()),
            Node::InlineCode(c) => {
                mark.code = true;
                if !mark.explicit_link {
                    mark.file = chat_file_links::candidate(&c.value, true);
                }
                Some(c.value.clone())
            }
            Node::Strong(_) => {
                mark.bold = true;
                None
            }
            Node::Emphasis(_) => {
                mark.italic = true;
                None
            }
            Node::Delete(_) => {
                mark.strike = true;
                None
            }
            Node::Link(link) => {
                mark.destination(&link.url);
                None
            }
            Node::LinkReference(link) => {
                if let Some(url) = refs.get(link.identifier.as_str()) {
                    mark.destination(url);
                }
                None
            }
            Node::Image(image) => Some(mark.image(&image.alt, &image.url)),
            Node::ImageReference(image) => Some(mark.image(
                &image.alt,
                refs.get(image.identifier.as_str()).copied().unwrap_or(""),
            )),
            Node::FootnoteReference(footnote) => Some(format!(
                "[{}]",
                footnote.label.as_deref().unwrap_or(&footnote.identifier)
            )),
            Node::Html(_) => Some(String::new()),
            _ => return None,
        };
        if let Some(literal) = literal {
            let start = self.text.len();
            self.text.push_str(&literal);
            let mut next = start;
            if !mark.explicit_link && !mark.code {
                for (range, file) in chat_file_links::mentions(&literal) {
                    let at = start + range.start;
                    if next < at {
                        self.spans.push((next..at, mark.clone()));
                    }
                    next = start + range.end;
                    self.spans.push((
                        at..next,
                        Mark {
                            file: Some(file),
                            ..mark.clone()
                        },
                    ));
                }
            }
            if next < self.text.len() {
                self.spans.push((next..self.text.len(), mark));
            }
        } else {
            for child in node.children()? {
                self.inline(child, mark.clone(), refs)?;
            }
        }
        Some(())
    }
}

impl Mark {
    fn destination(&mut self, url: &str) {
        self.explicit_link = true;
        self.file = chat_file_links::candidate(url, true);
        self.link = url::Url::parse(url)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https" | "mailto"))
            .map(Into::into);
    }
    fn image(&mut self, alt: &str, url: &str) -> String {
        self.destination(url);
        if self.link.is_some() {
            if alt.is_empty() {
                "Open External Image".into()
            } else {
                format!("Open Image: {alt}")
            }
        } else if !alt.is_empty() {
            alt.into()
        } else {
            self.file
                .as_deref()
                .and_then(|f| f.rsplit('/').next())
                .unwrap_or("Image")
                .to_owned()
        }
    }
}

#[derive(Default)]
pub(super) struct Document {
    pub(super) blocks: Vec<Block>,
    pub(super) sections: Vec<Section>,
}
pub(super) struct Column {
    pub(super) align: markdown::mdast::AlignKind,
    pub(super) longest_word: usize,
}
pub(super) enum Section {
    Paragraph(usize),
    Code {
        index: usize,
        label: String,
        wraps: bool,
    },
    Table {
        rows: Vec<Range<usize>>,
        columns: Vec<Column>,
    },
    Quote(Vec<Section>),
    Rule,
    EmbeddedImage(std::sync::Arc<gpui::Image>),
}
impl Document {
    fn push(&mut self, block: Block) -> usize {
        let index = self.blocks.len();
        self.blocks.push(block);
        index
    }
    fn children(
        &mut self,
        nodes: &[Node],
        depth: usize,
        marker: Option<String>,
        refs: &References,
        theme: Option<&HighlightTheme>,
    ) -> Vec<Section> {
        let mut sections = Vec::new();
        let mut marker = marker;
        for node in nodes {
            let first = marker.take();
            match node {
                Node::Paragraph(_) | Node::Heading(_) => {
                    let mut block = Block {
                        depth,
                        marker: first,
                        heading: if let Node::Heading(h) = node {
                            h.depth
                        } else {
                            0
                        },
                        ..Default::default()
                    };
                    for child in node.children().into_iter().flatten() {
                        if let Node::Image(i) = child
                            && let Some(image) = embedded_image(&i.url)
                        {
                            if !block.text.is_empty() {
                                sections.push(Section::Paragraph(self.push(block)));
                                block = Block {
                                    depth,
                                    ..Default::default()
                                };
                            }
                            sections.push(Section::EmbeddedImage(image));
                        } else {
                            block.inline(child, Mark::default(), refs);
                        }
                    }
                    if !block.text.is_empty() {
                        sections.push(Section::Paragraph(self.push(block)));
                    }
                }
                Node::List(list) => {
                    for (i, node) in list.children.iter().enumerate() {
                        if let Node::ListItem(item) = node {
                            let label = if let Some(checked) = item.checked {
                                if checked { "☑".into() } else { "☐".into() }
                            } else if list.ordered {
                                format!("{}.", list.start.unwrap_or(1) as usize + i)
                            } else if depth == 0 {
                                "•".into()
                            } else {
                                "◦".into()
                            };
                            sections.extend(self.children(
                                &item.children,
                                depth + 1,
                                Some(label),
                                refs,
                                theme,
                            ));
                        }
                    }
                }
                Node::Blockquote(q) => sections.push(Section::Quote(self.children(
                    &q.children,
                    depth,
                    first,
                    refs,
                    theme,
                ))),
                Node::ThematicBreak(_) => sections.push(Section::Rule),
                Node::Table(table) => {
                    let mut rows = vec![];
                    let mut columns: Vec<_> = table
                        .align
                        .iter()
                        .map(|&align| Column {
                            align,
                            longest_word: 0,
                        })
                        .collect();
                    for (i, row) in table.children.iter().enumerate() {
                        let start = self.blocks.len();
                        for (col, column) in columns.iter_mut().enumerate() {
                            let mut cell = Block {
                                header_cell: i == 0,
                                follows_cell: col > 0,
                                ..Default::default()
                            };
                            if let Some(children) = row
                                .children()
                                .and_then(|cells| cells.get(col))
                                .and_then(Node::children)
                            {
                                for child in children {
                                    cell.inline(child, Mark::default(), refs);
                                }
                            }
                            let longest = cell
                                .text
                                .split_whitespace()
                                .map(|word| word.chars().count())
                                .max()
                                .unwrap_or(0);
                            column.longest_word = column.longest_word.max(longest);
                            self.push(cell);
                        }
                        rows.push(start..self.blocks.len());
                    }
                    sections.push(Section::Table { rows, columns });
                }
                Node::Code(code) => {
                    let mut block = Block {
                        text: code.value.clone(),
                        literal_code: true,
                        depth,
                        ..Default::default()
                    };
                    let mut end = 0;
                    if let (Some(language), Some(theme)) = (&code.lang, theme) {
                        let mut highlighter = SyntaxHighlighter::new(language);
                        highlighter.update(None, &gpui_component::Rope::from_str(&block.text));
                        for (range, style) in highlighter.styles(&(0..block.text.len()), theme) {
                            if range.start < end || range.end <= range.start {
                                continue;
                            }
                            if range.start > end {
                                block.spans.push((end..range.start, Mark::default()));
                            }
                            end = range.end;
                            block.spans.push((
                                range,
                                Mark {
                                    syntax: Some(style),
                                    ..Default::default()
                                },
                            ));
                        }
                    }
                    if end < block.text.len() {
                        block.spans.push((end..block.text.len(), Mark::default()));
                    }
                    let language = code.lang.as_deref().unwrap_or("").to_ascii_lowercase();
                    let label = code_label(&language);
                    let wraps = matches!(
                        language.as_str(),
                        "text" | "txt" | "plaintext" | "md" | "markdown"
                    );
                    sections.push(Section::Code {
                        index: self.push(block),
                        label,
                        wraps,
                    });
                }
                Node::FootnoteDefinition(f) => sections.extend(self.children(
                    &f.children,
                    depth,
                    Some(format!("[{}]", f.identifier)),
                    refs,
                    theme,
                )),
                _ => {}
            }
        }
        sections
    }
}

fn code_label(language: &str) -> String {
    let name = match language {
        "" => "Code",
        "text" | "txt" | "plaintext" => "Plain Text",
        "md" | "markdown" => "Markdown",
        "js" | "jsx" | "javascript" | "mjs" | "cjs" => "JavaScript",
        "ts" | "tsx" | "typescript" => "TypeScript",
        "py" | "python" => "Python",
        "sh" | "bash" | "zsh" | "shell" | "console" => "Shell",
        "ps1" | "powershell" => "PowerShell",
        "json" | "jsonc" => "JSON",
        "yaml" | "yml" => "YAML",
        "toml" | "xml" | "html" | "css" | "scss" | "sql" | "csv" | "php" => {
            return language.to_ascii_uppercase();
        }
        "rs" | "rust" => "Rust",
        "rb" | "ruby" => "Ruby",
        "kt" => "Kotlin",
        "cpp" => "C++",
        "cs" => "C#",
        _ => {
            let mut chars = language.chars();
            return chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            });
        }
    };
    name.to_string()
}

pub(super) fn parse(source: &str, theme: Option<&HighlightTheme>) -> Document {
    let Ok(Node::Root(root)) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) else {
        return Document::default();
    };
    let mut refs = References::new();
    fn definitions<'a>(node: &'a Node, refs: &mut References<'a>) {
        if let Node::Definition(def) = node {
            refs.entry(&def.identifier).or_insert(&def.url);
        }
        for child in node.children().into_iter().flatten() {
            definitions(child, refs);
        }
    }
    for node in &root.children {
        definitions(node, &mut refs);
    }
    let mut doc = Document::default();
    doc.sections = doc.children(&root.children, 0, None, &refs, theme);
    doc
}

fn embedded_image(url: &str) -> Option<std::sync::Arc<gpui::Image>> {
    use base64::Engine;
    let (mime, data) = url.strip_prefix("data:image/")?.split_once(";base64,")?;
    if data.len() > 24 * 1024 * 1024 {
        return None;
    }
    let format = match mime.to_ascii_lowercase().as_str() {
        "png" => gpui::ImageFormat::Png,
        "jpeg" => gpui::ImageFormat::Jpeg,
        "gif" => gpui::ImageFormat::Gif,
        "webp" => gpui::ImageFormat::Webp,
        _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    Some(std::sync::Arc::new(gpui::Image::from_bytes(format, bytes)))
}
