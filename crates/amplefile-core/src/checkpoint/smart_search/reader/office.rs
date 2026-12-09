use super::contract::{DOCUMENT_BYTES, MAX_TEXT, Outcome, Passage, Report};
use quick_xml::{Reader, events::Event};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Cursor, Read},
    time::{Duration, Instant},
};
use zip::ZipArchive;

pub(super) const MAX_PART: usize = 16 * 1024 * 1024;
const ELEMENTS: usize = 200_000;

pub(super) enum Xml<'a> {
    Open(&'a str, BTreeMap<String, String>),
    Close(&'a str),
    Text(&'a str),
}
pub(super) struct Archive<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    pub(super) names: HashSet<String>,
    bytes: usize,
    parts: usize,
    xml: XmlBudget,
}
impl<'a> Archive<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Result<Self, Outcome> {
        let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Outcome::Damaged)?;
        if zip.len() > 32_000 {
            return Err(Outcome::TooLarge);
        }
        if zip
            .has_overlapping_entries()
            .map_err(|_| Outcome::Damaged)?
        {
            return Err(Outcome::Damaged);
        }
        let names = zip
            .file_names_raw()
            .filter_map(|name| std::str::from_utf8(name).ok())
            .map(str::to_owned)
            .collect();
        Ok(Self {
            zip,
            names,
            bytes: 0,
            parts: 0,
            xml: XmlBudget::default(),
        })
    }
    pub(super) fn member_names(&self) -> impl Iterator<Item = &str> {
        self.zip
            .file_names_raw()
            .filter_map(|name| std::str::from_utf8(name).ok())
    }

    pub(super) fn member(&mut self, name: &str) -> Result<Vec<u8>, Outcome> {
        self.parts += 1;
        if self.parts > 1000 {
            return Err(Outcome::TooLarge);
        }
        let mut member = self.zip.by_name(name).map_err(|_| Outcome::Damaged)?;
        let remaining = MAX_PART.min(DOCUMENT_BYTES - self.bytes);
        if member.size() > remaining as u64 {
            return Err(Outcome::TooLarge);
        }
        let mut bytes = Vec::new();
        (&mut member)
            .take(remaining as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Outcome::Damaged)?;
        if bytes.len() > remaining {
            return Err(Outcome::TooLarge);
        }
        self.bytes += bytes.len();
        Ok(bytes)
    }
    pub(super) fn parse(&mut self, name: &str, visit: impl FnMut(Xml<'_>)) -> Result<(), Outcome> {
        let bytes = self.member(name)?;
        self.xml.parse(&bytes, false, visit)
    }
}

pub(super) struct XmlBudget {
    elements: usize,
    started: Instant,
}

impl Default for XmlBudget {
    fn default() -> Self {
        Self {
            elements: 0,
            started: Instant::now(),
        }
    }
}

impl XmlBudget {
    pub(super) fn parse(
        &mut self,
        bytes: &[u8],
        allow_doctype: bool,
        mut visit: impl FnMut(Xml<'_>),
    ) -> Result<(), Outcome> {
        if bytes.len() > MAX_PART {
            return Err(Outcome::TooLarge);
        }
        let mut reader = Reader::from_reader(bytes);
        reader.config_mut().expand_empty_elements = true;
        let mut depth = 0usize;
        loop {
            if self.started.elapsed() > Duration::from_secs(5) {
                return Err(Outcome::TooLarge);
            }
            match reader.read_event().map_err(|_| Outcome::Damaged)? {
                Event::Start(e) => {
                    depth += 1;
                    self.elements += 1;
                    if depth > 256 || self.elements > ELEMENTS {
                        return Err(Outcome::TooLarge);
                    }
                    let mut attrs = BTreeMap::new();
                    for a in e.attributes() {
                        let a = a.map_err(|_| Outcome::Damaged)?;
                        let key = a.key.as_ref();
                        let val = a
                            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .map_err(|_| Outcome::Damaged)?;
                        attrs.insert(key.to_owned(), val.into_owned());
                    }
                    visit(Xml::Open(e.name().as_ref(), attrs));
                }
                Event::End(e) => {
                    depth = depth.checked_sub(1).ok_or(Outcome::Damaged)?;
                    visit(Xml::Close(e.name().as_ref()));
                }
                Event::Text(t) => visit(Xml::Text(t.as_ref())),
                Event::CData(t) => visit(Xml::Text(t.as_ref())),
                Event::GeneralRef(e) => {
                    if let Some(c) = e.resolve_char_ref().map_err(|_| Outcome::Damaged)? {
                        visit(Xml::Text(c.encode_utf8(&mut [0; 4])))
                    } else {
                        visit(Xml::Text(match e.as_ref() {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "apos" => "'",
                            "quot" => "\"",
                            _ => return Err(Outcome::Damaged),
                        }))
                    }
                }
                Event::DocType(_) if !allow_doctype => return Err(Outcome::Damaged),
                Event::Eof => {
                    return if depth == 0 {
                        Ok(())
                    } else {
                        Err(Outcome::Damaged)
                    };
                }
                _ => {}
            }
        }
    }
}
fn append(out: &mut String, value: &str, max: usize, truncated: &mut bool) {
    let available = max.saturating_sub(out.len());
    let mut end = available.min(value.len());
    while !value.is_char_boundary(end) {
        end -= 1
    }
    out.push_str(&value[..end]);
    *truncated |= end < value.len()
}
struct Blocks {
    report: Report,
    total: usize,
}
impl Blocks {
    fn add(&mut self, text: &str, location: Value) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if self.total + text.len() > MAX_TEXT || self.report.passages.len() >= 2000 {
            self.report.truncated = true;
            return;
        }
        self.total += text.len();
        if let Some(prev) = self.report.passages.last_mut() {
            let field = if location["paragraphs"].is_object() {
                "paragraphs"
            } else {
                "rows"
            };
            if prev.text.len() + text.len() < 1800
                && prev.location["sheet"] == location["sheet"]
                && prev.location["headings"] == location["headings"]
                && prev.location["slide"] == location["slide"]
                && (location["slide"].is_number()
                    || (prev.location[field].is_object() && location[field].is_object()))
            {
                if location[field].is_object() {
                    prev.location[field]["end"] = location[field]["end"].clone();
                }
                prev.text.push('\n');
                prev.text.push_str(text);
                return;
            }
        }
        self.report.passages.push(Passage {
            text: text.into(),
            location,
        })
    }
}
fn ordered(archive: &mut Archive<'_>, sheet: bool) -> Result<Vec<(String, String)>, Outcome> {
    let (base, book, prefix, node) = if sheet {
        ("xl", "workbook", "xl/worksheets/", "sheet")
    } else {
        ("ppt", "presentation", "ppt/slides/", "p:sldId")
    };
    let mut paths: Vec<_> = archive
        .names
        .iter()
        .filter(|p| {
            p.strip_prefix(prefix)
                .is_some_and(|s| !s.contains('/') && s.ends_with(".xml"))
        })
        .cloned()
        .collect();
    paths.sort_by_cached_key(|p| {
        (
            p.chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
                .parse::<usize>()
                .unwrap_or(usize::MAX),
            p.clone(),
        )
    });
    if paths.is_empty() {
        return Err(Outcome::Damaged);
    }
    let mut rels = HashMap::new();
    let rs = format!("{base}/_rels/{book}.xml.rels");
    if archive.names.contains(&rs) {
        archive.parse(&rs, |e| {
            if let Xml::Open("Relationship", a) = e
                && a.get("TargetMode").is_none_or(|v| v != "External")
                && let (Some(id), Some(t)) = (a.get("Id"), a.get("Target"))
            {
                let path = if t.starts_with('/') {
                    t.trim_start_matches('/').into()
                } else {
                    format!("{base}/{}", t.trim_start_matches("./"))
                };
                rels.insert(id.clone(), path);
            }
        })?;
    }
    let mut ordered = Vec::new();
    let mut seen = HashSet::new();
    let meta = format!("{base}/{book}.xml");
    let valid: HashSet<_> = paths.iter().cloned().collect();
    if archive.names.contains(&meta) {
        archive.parse(&meta, |e| {
            if let Xml::Open(n, a) = e
                && n == node
                && let Some(p) = a
                    .get("r:id")
                    .and_then(|id| rels.get(id))
                    .or_else(|| paths.get(ordered.len()))
                && valid.contains(p)
                && seen.insert(p.clone())
            {
                ordered.push((
                    p.clone(),
                    a.get("name")
                        .map(|s| s.chars().take(512).collect())
                        .unwrap_or_default(),
                ));
            }
        })?;
    }
    for p in paths {
        if seen.insert(p.clone()) {
            let name = p
                .rsplit_once('/')
                .map_or(p.as_str(), |(_, name)| name)
                .trim_end_matches(".xml")
                .to_owned();
            ordered.push((p, name));
        }
    }
    Ok(ordered)
}
pub fn read(bytes: &[u8], format: &str) -> Result<Report, Outcome> {
    let mut archive = Archive::new(bytes)?;
    let mut blocks = Blocks {
        report: Report::outcome(Outcome::Read),
        total: 0,
    };
    let mut cut = false;
    if format == "xlsx" {
        let mut strings = Vec::new();
        let mut reading = false;
        let mut value = String::new();
        if archive.names.contains("xl/sharedStrings.xml") {
            archive.parse("xl/sharedStrings.xml", |e| match e {
                Xml::Open("si", _) => value.clear(),
                Xml::Open("t", _) => reading = true,
                Xml::Close("t") => reading = false,
                Xml::Text(t) if reading => append(&mut value, t, 8000, &mut cut),
                Xml::Close("si") => strings.push(std::mem::take(&mut value)),
                _ => {}
            })?;
        }
        for (path, sheet) in ordered(&mut archive, true)? {
            let mut row = String::new();
            let mut number = 0u64;
            let mut shared = false;
            archive.parse(&path, |e| match e {
                Xml::Open("row", a) => {
                    row.clear();
                    number = a
                        .get("r")
                        .and_then(|s| s.parse().ok())
                        .filter(|n| *n > 0)
                        .unwrap_or_else(|| number.saturating_add(1));
                }
                Xml::Open("c", a) => {
                    value.clear();
                    shared = a.get("t").is_some_and(|v| v == "s");
                }
                Xml::Open("t" | "v", _) => reading = true,
                Xml::Close("t" | "v") => reading = false,
                Xml::Text(t) if reading => append(&mut value, t, 8000, &mut cut),
                Xml::Close("c") => {
                    let v = if shared {
                        value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| strings.get(i))
                            .map_or("", String::as_str)
                    } else {
                        value.trim()
                    };
                    if !v.is_empty() {
                        if !row.is_empty() {
                            append(&mut row, " | ", 8000, &mut cut)
                        }
                        append(&mut row, v, 8000, &mut cut)
                    }
                }
                Xml::Close("row") => blocks.add(
                    &row,
                    json!({"sheet":sheet,"rows":{"start":number,"end":number}}),
                ),
                _ => {}
            })?;
        }
    } else {
        let doc = format == "docx";
        let paths = if doc {
            vec![("word/document.xml".to_string(), String::new())]
        } else {
            ordered(&mut archive, false)?
        };
        for (slide, (path, _)) in paths.iter().enumerate() {
            let mut value = String::new();
            let mut number = 0;
            let mut reading = false;
            let mut level = 0;
            let mut headings: Vec<String> = Vec::new();
            archive.parse(path, |e| match e {
                Xml::Open("w:p" | "a:p", _) => {
                    value.clear();
                    number += 1;
                    level = 0;
                }
                Xml::Open("w:pStyle", a) => {
                    if let Some(s) = a.get("w:val") {
                        let s = s.to_ascii_lowercase();
                        level = if s == "title" {
                            1
                        } else {
                            s.strip_prefix("heading")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .filter(|n| (1..=9).contains(n))
                                .unwrap_or(0)
                        };
                    }
                }
                Xml::Open("w:t" | "a:t", _) => reading = true,
                Xml::Close("w:t" | "a:t") => reading = false,
                Xml::Text(t) if reading => append(&mut value, t, 64 * 1024, &mut cut),
                Xml::Open("w:tab", _) => append(&mut value, "\t", 64 * 1024, &mut cut),
                Xml::Open("w:br" | "w:cr" | "a:br", _) => {
                    append(&mut value, "\n", 64 * 1024, &mut cut)
                }
                Xml::Close("w:p" | "a:p") => {
                    if level > 0 {
                        headings.truncate(level - 1);
                        headings.push(value.chars().take(512).collect());
                    }
                    let mut loc = if doc {
                        json!({"paragraphs":{"start":number,"end":number}})
                    } else {
                        json!({"slide":slide+1})
                    };
                    if doc && !headings.is_empty() {
                        loc["headings"] = json!(headings)
                    }
                    blocks.add(&value, loc)
                }
                _ => {}
            })?;
        }
    }
    blocks.report.truncated |= cut;
    Ok(blocks.report)
}

/// An EPUB's declared spine owns its reading order. Resolve internal ZIP
/// names only; remote or executable resources are never opened.
pub fn epub(bytes: &[u8]) -> Result<Report, Outcome> {
    let mut archive = Archive::new(bytes)?;
    let mut package = None;
    archive.parse("META-INF/container.xml", |e| {
        if let Xml::Open("rootfile", a) = e
            && package.is_none()
        {
            package = a.get("full-path").cloned()
        }
    })?;
    let package = package.ok_or(Outcome::Damaged)?;
    let dir = package.rsplit_once('/').map(|p| p.0).unwrap_or("");
    let mut sources = HashMap::new();
    let mut order = Vec::new();
    archive.parse(&package, |event| match event {
        Xml::Open("item", a)
            if a.get("media-type")
                .is_some_and(|v| matches!(v.as_str(), "application/xhtml+xml" | "text/html")) =>
        {
            if let (Some(id), Some(href)) = (a.get("id"), a.get("href"))
                && !href.starts_with('/')
                && !href.contains(':')
                && !href.contains('\\')
            {
                let mut path = dir.split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>();
                let mut valid = true;
                for part in href.split('#').next().unwrap_or("").split('/') {
                    match part {
                        "" | "." => {}
                        ".." => {
                            if path.pop().is_none() {
                                valid = false;
                                break;
                            }
                        }
                        _ => path.push(part),
                    }
                }
                if valid {
                    sources.insert(id.to_owned(), path.join("/"));
                }
            }
        }
        Xml::Open("itemref", a) => {
            if let Some(id) = a.get("idref") {
                order.push(id.to_owned());
            }
        }
        _ => {}
    })?;
    if order.is_empty() {
        return Err(Outcome::Damaged);
    }
    let mut result = Report::outcome(Outcome::Read);
    let mut total = 0;
    for (i, id) in order.iter().enumerate() {
        let Some(path) = sources.get(id) else {
            result.truncated = true;
            continue;
        };
        let bytes = archive.member(path)?;
        let text = super::documents::html(&bytes)?;
        super::documents::push(&mut result, &mut total, &text, json!({"part":i+1}));
        if total >= MAX_TEXT || result.passages.len() >= 2000 {
            result.truncated |= i + 1 < order.len();
            break;
        }
    }
    Ok(result)
}
