use super::{
    contract::{Outcome, Report},
    iwork_archive::{self, Message, Object, Objects},
    iwork_table::Tabular,
    iwork_xml,
    office::Archive,
    text_report::TextReport,
};
use std::collections::HashSet;

const STORAGE: u64 = 2001;
const SHAPE: u64 = 2011;
const TABLE: u64 = 6000;
const CHART: u64 = 5021;

pub fn read(bytes: &[u8], format: &str) -> Result<Report, Outcome> {
    let mut archive = Archive::new(bytes)?;
    if archive
        .names
        .iter()
        .any(|name| matches!(name.rsplit('/').next(), Some(".iwph" | ".iwpv2")))
    {
        return Err(Outcome::Locked);
    }
    let components = archive
        .member_names()
        .filter(|name| name.starts_with("Index/") && name.ends_with(".iwa"))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut text = TextReport::default();
    if components.is_empty() {
        let name = super::iwork_package::MEMBERS
            .into_iter()
            .find_map(|name| {
                archive.names.get(name).or_else(|| {
                    // A ZIP created from a package folder may retain its outer directory.
                    archive
                        .names
                        .iter()
                        .filter(|path| {
                            path.split_once('/').is_some_and(|(outer, inner)| {
                                inner == name
                                    && outer.rsplit_once('.').is_some_and(|(_, ext)| {
                                        ext.eq_ignore_ascii_case(if format == "keynote" {
                                            "key"
                                        } else {
                                            format
                                        })
                                    })
                            })
                        })
                        .min()
                })
            })
            .ok_or(Outcome::Damaged)?
            .clone();
        iwork_xml::read(&archive.member(&name)?, format, &mut text)?;
    } else {
        let components = iwork_archive::components(&mut archive, components)?;
        let objects = iwork_archive::objects(&components)?;
        let root_type = if format == "pages" { 10000 } else { 1 };
        let root = objects
            .iter()
            .filter(|(_, object)| object.kind == root_type)
            .min_by_key(|(id, _)| *id)
            .map(|(_, object)| object.payload)
            .ok_or(Outcome::Damaged)?;
        match format {
            "pages" => pages(&objects, root, &mut text)?,
            "numbers" => numbers(&objects, root, &mut text)?,
            "keynote" => keynote(&objects, root, &mut text)?,
            _ => return Err(Outcome::Damaged),
        }
    }
    Ok(text.finish())
}

fn target<'a>(objects: &Objects<'a>, message: Message<'a>, field: u64) -> Option<Object<'a>> {
    objects.get(&message.reference(field)?).copied()
}

fn storage(objects: &Objects<'_>, id: u64, text: &mut TextReport) {
    let Some(obj) = objects
        .get(&id)
        .filter(|object| matches!(object.kind, STORAGE | 2005))
    else {
        return;
    };
    text.paragraph();
    for string in obj
        .payload
        .parts(3)
        .filter_map(|s| std::str::from_utf8(s).ok())
    {
        for line in string.split(['\r', '\n', '\u{2028}', '\u{2029}']) {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            for part in line.split('\u{fffc}') {
                text.push(part);
            }
            text.paragraph();
            if text.truncated() {
                return;
            }
        }
    }
}

fn shape_text(shape: Object<'_>) -> Option<u64> {
    let message = match shape.kind {
        SHAPE => shape.payload,
        7 | 12 => shape.payload.child(1)?,
        _ => return None,
    };
    message.reference(4)
}

fn table(
    tables: &mut Tabular,
    objects: &Objects<'_>,
    object: Object<'_>,
    text: &mut TextReport,
) -> Result<(), Outcome> {
    if object.kind == TABLE
        && let Some(model) = object.payload.reference(2)
    {
        tables.write_table(objects, model, text)?;
    }
    Ok(())
}

fn pages(objects: &Objects<'_>, root: Message<'_>, text: &mut TextReport) -> Result<(), Outcome> {
    let body = root.reference(4);
    if let Some(id) = body {
        storage(objects, id, text);
    }
    // The body is an explicit reference. Other visible text comes from text
    // boxes and header/footnote storages, rather than style or metadata strings.
    let mut records = objects.iter().collect::<Vec<_>>();
    records.sort_unstable_by_key(|(id, _)| *id);
    let mut tables = Tabular::default();
    for (&id, &object) in records {
        if text.truncated() {
            break;
        }
        if Some(id) != body
            && matches!(object.kind, STORAGE | 2005)
            && matches!(object.payload.number(1).unwrap_or(3), 1..=3 | 7)
        {
            storage(objects, id, text);
        }
        table(&mut tables, objects, object, text)?;
    }
    document_charts(objects, &mut tables, text)
}

fn document_charts(
    objects: &Objects<'_>,
    tables: &mut Tabular,
    text: &mut TextReport,
) -> Result<(), Outcome> {
    if text.truncated() {
        return Ok(());
    }
    let mut charts = objects
        .iter()
        .filter(|(_, obj)| obj.kind == CHART)
        .map(|(&id, &obj)| (id, obj))
        .collect::<Vec<_>>();
    charts.sort_unstable_by_key(|(_, obj)| obj.order);
    write_charts(tables, charts.into_iter(), text)
}

fn write_charts<'a>(
    tabular: &mut Tabular,
    records: impl Iterator<Item = (u64, Object<'a>)>,
    text: &mut TextReport,
) -> Result<(), Outcome> {
    for (id, object) in records {
        if text.truncated() {
            break;
        }
        tabular.write_chart(id, object, text)?;
    }
    Ok(())
}

fn numbers(objects: &Objects<'_>, root: Message<'_>, text: &mut TextReport) -> Result<(), Outcome> {
    let mut tables = Tabular::default();
    let mut sheets = HashSet::new();
    let mut visited = HashSet::new();
    for (i, sheet) in root
        .refs(1)
        .filter(|id| sheets.insert(*id))
        .filter_map(|id| objects.get(&id))
        .filter(|obj| obj.kind == 2)
        .enumerate()
    {
        if text.truncated() {
            break;
        }
        text.paragraph();
        text.push("# ");
        if let Some(name) = sheet.payload.text(1) {
            text.push(name);
        } else {
            text.push(&format!("Sheet {}", i + 1));
        }
        let mut charts = Vec::new();
        for (id, drawable) in sheet
            .payload
            .refs(2)
            .filter(|id| visited.insert(*id))
            .filter_map(|id| Some((id, *objects.get(&id)?)))
        {
            if drawable.kind == CHART {
                charts.push((id, drawable));
            } else {
                table(&mut tables, objects, drawable, text)?;
            }
            if text.truncated() {
                break;
            }
        }
        write_charts(&mut tables, charts.into_iter(), text)?;
    }
    Ok(())
}

fn keynote(objects: &Objects<'_>, root: Message<'_>, text: &mut TextReport) -> Result<(), Outcome> {
    let show = target(objects, root, 2)
        .filter(|obj| obj.kind == 2)
        .ok_or(Outcome::Damaged)?;
    let tree = show.payload.child(3);
    let mut pending = tree
        .into_iter()
        .flat_map(|tree| tree.refs(2))
        .collect::<Vec<_>>();
    if pending.is_empty()
        && let Some(root) = tree.and_then(|tree| target(objects, tree, 1))
    {
        pending.extend(root.payload.refs(1));
    }
    pending.reverse();
    let mut visited = HashSet::new();
    let mut slides = HashSet::new();
    let mut tables = Tabular::default();
    let mut index = 0;
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(node) = objects.get(&id).filter(|obj| obj.kind == 4) else {
            continue;
        };
        let from = pending.len();
        pending.extend(node.payload.refs(1));
        pending[from..].reverse();
        if let Some(id) = node.payload.reference(2)
            && let Some(slide) = objects.get(&id).filter(|obj| matches!(obj.kind, 5 | 6))
            && slides.insert(id)
        {
            index += 1;
            keynote_slide(&mut tables, objects, slide.payload, index, text)?;
        }
        if text.truncated() {
            break;
        }
    }
    document_charts(objects, &mut tables, text)
}

fn keynote_slide(
    tables: &mut Tabular,
    objects: &Objects<'_>,
    slide: Message<'_>,
    number: usize,
    text: &mut TextReport,
) -> Result<(), Outcome> {
    let mut seen = HashSet::new();
    let title_id = target(objects, slide, 5).and_then(shape_text);
    let title = title_id
        .and_then(|id| objects.get(&id))
        .and_then(|obj| obj.payload.text(3))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(id) = title_id {
        seen.insert(id);
    }
    if let Some(id) = target(objects, slide, 20).and_then(shape_text) {
        seen.insert(id);
    }
    text.paragraph();
    text.push(&format!("## {number}. {}", title.unwrap_or("(untitled)")));
    for id in [6, 30]
        .into_iter()
        .filter_map(|key| slide.reference(key))
        .chain(slide.refs(7))
    {
        if text.truncated() {
            break;
        }
        if let Some(&obj) = objects.get(&id) {
            if let Some(id) = shape_text(obj).filter(|id| seen.insert(*id)) {
                storage(objects, id, text);
            }
            if seen.insert(id) {
                table(tables, objects, obj, text)?;
            }
        }
    }
    if let Some(id) = target(objects, slide, 27).and_then(|note| note.payload.reference(1)) {
        storage(objects, id, text);
    }
    Ok(())
}

pub fn read_package(bytes: &[u8], format: &str) -> Result<Report, Outcome> {
    let mut text = TextReport::default();
    iwork_xml::read(bytes, format, &mut text)?;
    Ok(text.finish())
}
