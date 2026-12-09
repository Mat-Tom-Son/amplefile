use super::read;
use std::io::{Cursor, Write};

fn varint(mut n: u64, out: &mut Vec<u8>) {
    while n >= 128 {
        out.push((n as u8 & 127) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn number(field: u64, n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    varint(field << 3, &mut out);
    varint(n, &mut out);
    out
}

fn bytes(field: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    varint((field << 3) | 2, &mut out);
    varint(payload.len() as u64, &mut out);
    out.extend(payload);
    out
}

fn reference(field: u64, id: u64) -> Vec<u8> {
    bytes(field, &number(1, id))
}

fn iwa(objects: &[(u64, u64, Vec<u8>)]) -> Vec<u8> {
    let mut decoded = Vec::new();
    for (id, kind, data) in objects {
        let info = [number(1, *kind), number(3, data.len() as u64)].concat();
        let archive = [number(1, *id), bytes(2, &info)].concat();
        varint(archive.len() as u64, &mut decoded);
        decoded.extend(archive);
        decoded.extend(data);
    }
    let compressed = snap::raw::Encoder::new().compress_vec(&decoded).unwrap();
    let mut iwa = ((compressed.len() as u32) << 8).to_le_bytes().to_vec();
    iwa.extend(compressed);
    iwa
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, contents) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(contents).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn iwork_shared_table_models_and_keynote_slides_appear_once() {
    let pages = iwa(&[
        (1, 10000, vec![]),
        (2, 6000, reference(2, 4)),
        (3, 6000, reference(2, 4)),
        (4, 6001, bytes(8, b"Shared table")),
    ]);
    let report = read("pages", &zip(&[("Index/Document.iwa", &pages)]), false);
    assert_eq!(report["passages"][0]["text"], "Shared table");

    let tree = [reference(2, 3), reference(2, 4)].concat();
    let title = reference(5, 6);
    let keynote = iwa(&[
        (1, 1, reference(2, 2)),
        (2, 2, bytes(3, &tree)),
        (3, 4, reference(2, 5)),
        (4, 4, reference(2, 5)),
        (5, 5, title),
        (6, 2011, reference(4, 7)),
        (7, 2001, bytes(3, b"Shared slide")),
    ]);
    let report = read("keynote", &zip(&[("Index/Document.iwa", &keynote)]), false);
    assert_eq!(report["passages"][0]["text"], "## 1. Shared slide");
}

#[test]
fn iwork_counts_cells_across_distinct_table_models() {
    let row = [
        bytes(6, &[5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        bytes(7, &[0, 0]),
    ]
    .concat();
    let tile = bytes(5, &row).repeat(100_001);
    let model = [
        number(7, 1),
        bytes(
            4,
            &bytes(3, &[bytes(1, &reference(2, 6)), number(2, 16)].concat()),
        ),
    ]
    .concat();
    let pages = iwa(&[
        (1, 10000, vec![]),
        (2, 6000, reference(2, 4)),
        (3, 6000, reference(2, 5)),
        (4, 6001, model.clone()),
        (5, 6001, model),
        (6, 6002, tile),
    ]);
    let report = read("pages", &zip(&[("Index/Document.iwa", &pages)]), false);
    assert_eq!(report["outcome"], "too-large", "{report}");
}

#[test]
fn only_iwork_protection_markers_make_a_package_locked() {
    fn package(extra: &str) -> Vec<u8> {
        zip(&[
            ("index.xml", b"<document><p>Field report</p></document>"),
            (extra, b""),
        ])
    }
    for name in [
        "Data/encrypted-notes.txt",
        "Metadata/PasswordHint",
        "Data/diagram.iwae",
    ] {
        let report = read("pages", &package(name), false);
        assert_eq!(
            report["passages"][0]["text"], "Field report",
            "{name}: {report}"
        );
    }
    for name in [".iwph", "Wrapped.pages/.iwph", ".iwpv2"] {
        let report = read("pages", &package(name), false);
        assert_eq!(report["outcome"], "locked", "{name}: {report}");
    }
}

fn compound(streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (name, bytes) in streams {
        file.create_stream(*name).unwrap().write_all(bytes).unwrap();
    }
    file.into_inner().into_inner()
}

#[test]
fn word_bounds_nested_fields() {
    fn document(depth: usize) -> Vec<u8> {
        let mut stream = vec![0; 32];
        stream[..2].copy_from_slice(&0xa5dc_u16.to_le_bytes());
        stream[24..28].copy_from_slice(&32_u32.to_le_bytes());
        stream.extend(b"\x13\x14".repeat(depth));
        stream.extend(b"Nested field");
        stream.resize(stream.len() + depth, 0x15);
        let end = stream.len() as u32;
        stream[28..32].copy_from_slice(&end.to_le_bytes());
        compound(&[("WordDocument", &stream)])
    }
    let within = read("doc", &document(64), false);
    assert_eq!(within["passages"][0]["text"], "Nested field");
    let above = read("doc", &document(65), false);
    assert_eq!(above["outcome"], "damaged", "{above}");
}

fn record(kind: u16, options: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = options.to_le_bytes().to_vec();
    out.extend(kind.to_le_bytes());
    out.extend((payload.len() as u32).to_le_bytes());
    out.extend(payload);
    out
}

#[test]
fn powerpoint_visits_a_slide_once_even_through_distinct_persist_ids() {
    let slides = [
        record(1011, 0, &2_u32.to_le_bytes()),
        record(4008, 0, b"Outline"),
        record(1011, 0, &3_u32.to_le_bytes()),
        record(4008, 0, b"Outline"),
    ]
    .concat();
    let mut deck = record(1000, 15, &record(4080, 15, &slides));
    let slide = deck.len() as u32;
    deck.extend(record(1006, 15, &record(4008, 0, b"Slide body")));
    let directory = deck.len() as u32;
    let runs = [3 << 20 | 1, 0, slide, slide]
        .map(u32::to_le_bytes)
        .concat();
    deck.extend(record(6002, 0, &runs));
    let edit = deck.len() as u32;
    let mut payload = [0; 20];
    payload[12..16].copy_from_slice(&directory.to_le_bytes());
    payload[16..20].copy_from_slice(&1_u32.to_le_bytes());
    deck.extend(record(4085, 0, &payload));
    let mut user = [0; 20];
    user[16..20].copy_from_slice(&edit.to_le_bytes());
    let report = read(
        "ppt",
        &compound(&[("PowerPoint Document", &deck), ("Current User", &user)]),
        false,
    );
    assert_eq!(report["passages"][0]["text"], "OutlineSlide body");
}

#[test]
fn powerpoint_stops_at_the_output_limit() {
    let text = vec![0x80; 16 * 1024 * 1024 / 3 + 1];
    let mut records = record(4008, 0, &text);
    records.extend(record(4000, 0, &[0]));
    let deck = compound(&[("PowerPoint Document", &record(1000, 15, &records))]);
    let report = read("ppt", &deck, false);
    assert_eq!(report["outcome"], "read");
    assert_eq!(report["truncated"], true);
    assert_eq!(
        report["passages"][0]["text"].as_str().unwrap().len(),
        text.len() * 3 - 3
    );
}

#[cfg(unix)]
#[test]
fn picture_label_load_failure_stops_after_two_index_attempts() {
    use amplefile_core::{
        Registry, configure_smart_search, refresh_smart_search, set_smart_search_enabled,
        smart_search_attention,
    };
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    const TEST: &str = "crafted::picture_label_load_failure_stops_after_two_index_attempts";
    const SCRATCH: &str = "AMPLEFILE_LABEL_RETRY_TEST";
    if std::env::var_os(SCRATCH).is_none() {
        let temp = tempfile::tempdir().unwrap();
        let worker = temp.path().join("reader");
        std::os::unix::fs::symlink(super::WORKER, temp.path().join("real")).unwrap();
        fs::write(
            &worker,
            r#"#!/bin/sh
if [ "$1" = picture-labels ]; then
    /bin/cat >/dev/null
    printf 'attempt\n' >> "${0%/*}/attempts"
    printf '{"outcome":"unavailable"}'
    exit 0
fi
exec "${0%/*}/real" "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST])
                .env(SCRATCH, temp.path())
                .env("AMPLEFILE_DOCUMENT_READER", worker)
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let temp = std::path::PathBuf::from(std::env::var_os(SCRATCH).unwrap());
    let root = temp.join("folder");
    let state = temp.join("state");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("sign.png"), super::PLACARD).unwrap();
    let folder = Registry::connect(&state, &root).unwrap();
    set_smart_search_enabled(&state, &folder, true).unwrap();
    configure_smart_search(&state, &folder, None, Some(true)).unwrap();
    refresh_smart_search(&state, &folder).unwrap();
    assert_eq!(smart_search_attention(&state, &folder, 0).unwrap().total, 0);
    refresh_smart_search(&state, &folder).unwrap();
    let attention = smart_search_attention(&state, &folder, 0).unwrap();
    assert_eq!(attention.total, 1);
    assert_eq!(attention.entries[0].reason, "reader-ended");
    refresh_smart_search(&state, &folder).unwrap();
    assert_eq!(
        fs::read_to_string(temp.join("attempts")).unwrap(),
        "attempt\nattempt\n"
    );
}
