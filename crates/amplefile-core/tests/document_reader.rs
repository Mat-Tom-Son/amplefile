#![cfg(feature = "document-reader")]
#[path = "document_reader/avif_grid.rs"]
mod avif_grid;
#[path = "document_reader/crafted.rs"]
mod crafted;

use amplefile_core::{
    Registry, configure_smart_search, refresh_smart_search, set_smart_search_enabled, smart_search,
    smart_search_attention,
};
use serde_json::Value;
use std::{
    fs,
    io::{Cursor, Seek, SeekFrom, Write},
    process::{Command, Stdio},
};
const WORKER: &str = env!("CARGO_BIN_EXE_amplefile-document-reader");
const INVOICE: &[u8] = include_bytes!("fixtures/reader/invoice.png");
fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap()
    }
    zip.finish().unwrap().into_inner()
}
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.5\n".to_vec();
    let mut locations = vec![];
    for (i, object) in objects.iter().enumerate() {
        locations.push(out.len());
        writeln!(out, "{} 0 obj", i + 1).unwrap();
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
    for n in locations {
        writeln!(out, "{n:010} 00000 n ").unwrap();
    }
    write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
        objects.len() + 1
    )
    .unwrap();
    out
}
fn stream(fields: &str, bytes: &[u8]) -> Vec<u8> {
    let mut o = format!("<< {fields} /Length {} >>\nstream\n", bytes.len()).into_bytes();
    o.extend(bytes);
    o.extend(b"\nendstream");
    o
}
fn scanned_page(page: &image::GrayImage) -> Vec<u8> {
    let (width, height) = page.dimensions();
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /Resources << /XObject << /I0 5 0 R >> >> /MediaBox [0 0 {width} {height}] /Contents 4 0 R >>").into_bytes(),
        stream("", format!("q {width} 0 0 {height} 0 0 cm /I0 Do Q").as_bytes()),
        stream(
            &format!("/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8"),
            page,
        ),
    ])
}

fn text_page() -> Vec<u8> {
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 5 0 R >> >> /MediaBox [0 0 660 105] /Contents 4 0 R >>".to_vec(),
        stream("", b"BT /F1 22 Tf 10 45 Td (Native text Mercury) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

fn read(fmt: &str, bytes: &[u8], pictures: bool) -> Value {
    let mut child = Command::new(WORKER)
        .current_dir("/")
        .env_clear()
        .env("RAYON_NUM_THREADS", "1")
        .env("OMP_THREAD_LIMIT", "1")
        .arg(fmt)
        .arg(if pictures { "pictures" } else { "text" })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let w = std::thread::scope(|s| {
        let writer = s.spawn(move || stdin.write_all(bytes));
        let out = child.wait_with_output().unwrap();
        writer.join().unwrap().unwrap();
        out
    });
    assert!(
        w.status.success(),
        "{fmt}: {}: {}",
        w.status,
        String::from_utf8_lossy(&w.stderr)
    );
    serde_json::from_slice(&w.stdout).unwrap()
}
fn docx() -> Vec<u8> {
    archive(&[(
        "word/document.xml",
        r#"<w:document xmlns:w="urn:test"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Quarterly &amp; annual</w:t></w:r></w:p><w:p><w:r><w:t>Aphelion survey</w:t></w:r></w:p></w:body></w:document>"#,
    )])
}
fn pptx() -> Vec<u8> {
    archive(&[
        (
            "ppt/presentation.xml",
            r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldId r:id="second"/><p:sldId r:id="first"/></p:presentation>"#,
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            r#"<Relationships><Relationship Id="first" Target="slides/slide1.xml"/><Relationship Id="second" Target="slides/slide2.xml"/></Relationships>"#,
        ),
        (
            "ppt/slides/slide1.xml",
            r#"<a:p xmlns:a="a"><a:r><a:t>Redwood habitat</a:t></a:r></a:p>"#,
        ),
        (
            "ppt/slides/slide2.xml",
            r#"<a:p xmlns:a="a"><a:r><a:t>Arctic habitat</a:t></a:r></a:p>"#,
        ),
    ])
}
fn xlsx() -> Vec<u8> {
    archive(&[
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="r"><sheet name="Receipts" r:id="one"/></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="one" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><r><t>Orchard</t></r><r><t> lease</t></r></si></sst>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet><sheetData><row r="9"><c t="s"><v>0</v></c><c><v>5167</v></c></row></sheetData></worksheet>"#,
        ),
    ])
}
#[test]
fn sandbox_is_closed_and_office_and_pdf_preserve_locations() {
    assert_eq!(read("probe", &[], false)["outcome"], "read");
    let word = read("docx", &docx(), false);
    assert_eq!(
        word["passages"][0]["text"],
        "Quarterly & annual\nAphelion survey"
    );
    assert_eq!(word["passages"][0]["location"]["paragraphs"]["end"], 2);
    let deck = read("pptx", &pptx(), false);
    assert_eq!(deck["passages"][0]["text"], "Arctic habitat");
    assert_eq!(deck["passages"][1]["location"]["slide"], 2);
    let book = read("xlsx", &xlsx(), false);
    assert_eq!(book["passages"][0]["text"], "Orchard lease | 5167");
    assert_eq!(book["passages"][0]["location"]["sheet"], "Receipts");
    assert_eq!(book["passages"][0]["location"]["rows"]["start"], 9);
    let document = read("pdf", &text_page(), false);
    assert!(
        document["passages"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Native text Mercury")
    );
    assert_eq!(document["passages"][0]["location"]["page"], 1);
    assert_eq!(read("pdf", b"damaged", false)["outcome"], "damaged");
    let dtd = archive(&[(
        "word/document.xml",
        r#"<!DOCTYPE w:p [<!ENTITY example "unexpected">]><w:p>&example;</w:p>"#,
    )]);
    assert_eq!(read("docx", &dtd, false)["outcome"], "damaged");
    let over = archive(&[("word/document.xml", &"x".repeat(16 * 1024 * 1024 + 1))]);
    assert_eq!(read("docx", &over, false)["outcome"], "too-large");
}
#[test]
fn ocr_reads_a_real_picture_and_raster_only_pdf() {
    for (fmt, data) in [
        ("picture", INVOICE.to_vec()),
        (
            "pdf",
            scanned_page(&image::load_from_memory(INVOICE).unwrap().to_luma8()),
        ),
    ] {
        let value = read(fmt, &data, true);
        assert_eq!(value["outcome"], "read");
        assert!(
            value["passages"][0]["text"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("quarterly invoice 4812")
        );
        assert_eq!(value["truncated"], false)
    }
}

#[test]
fn isolated_barcodes_and_tiled_patterns_do_not_supply_search_words() {
    let mut bars = image::GrayImage::from_pixel(860, 360, image::Luma([255]));
    for i in 0..64 {
        for x in 34 + 11 * i..37 + 11 * i + i % 7 {
            for y in 44..120 {
                bars.put_pixel(x, y, image::Luma([0]));
            }
        }
    }
    let mut tiles = image::GrayImage::from_pixel(860, 360, image::Luma([255]));
    for y in (22..300).step_by(40) {
        for x in (34..800).step_by(40) {
            if (x / 40 + y / 40) % 2 == 0 {
                for row in y..=y + 40 {
                    for column in x..=x + 40 {
                        tiles.put_pixel(column, row, image::Luma([0]));
                    }
                }
            }
        }
    }
    for page in [&bars, &tiles] {
        for frame in [page.clone(), image::imageops::rotate90(page)] {
            let mut bytes = Cursor::new(Vec::new());
            frame.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            let report = read("picture", &bytes.into_inner(), true);
            assert_eq!(report["outcome"], "read");
            assert_eq!(report["passages"], serde_json::json!([]));
            // The reader omits the flag when no second pass is needed.
            assert!(report.get("try_labels").is_none());
        }
    }
}

#[test]
fn multiple_printed_lines_survive_picture_and_scanned_page_recognition() {
    let line = image::load_from_memory(INVOICE).unwrap().to_luma8();
    let (width, height) = (line.width(), line.height() * 2);
    let mut page = image::GrayImage::from_pixel(width, height, image::Luma([255]));
    image::imageops::replace(&mut page, &line, 0, 0);
    image::imageops::replace(&mut page, &line, 0, i64::from(line.height()));
    let mut png = Cursor::new(Vec::new());
    page.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let scan = scanned_page(&page);
    for (format, bytes) in [("picture", png.into_inner()), ("pdf", scan)] {
        let report = read(format, &bytes, true);
        assert_eq!(report["outcome"], "read", "{report}");
        let text = report["passages"][0]["text"].as_str().unwrap();
        assert_eq!(
            text.to_ascii_lowercase().lines().collect::<Vec<_>>(),
            ["quarterly invoice 4812", "quarterly invoice 4812"],
            "{format}: {report}"
        );
    }
}

#[test]
fn sideways_scans_read_in_both_directions_on_tinted_paper() {
    let line = image::load_from_memory(INVOICE).unwrap().to_luma8();
    let mut page =
        image::GrayImage::from_pixel(line.width(), line.height() * 2, image::Luma([255]));
    // Use the first word of the fixture as a heading. The two lines
    // share only their leading margin, even after the page is turned.
    let heading = image::imageops::crop_imm(&line, 0, 0, 272, line.height()).to_image();
    image::imageops::replace(&mut page, &heading, 0, 0);
    image::imageops::replace(&mut page, &line, 0, i64::from(line.height()));
    for pixel in page.pixels_mut() {
        pixel[0] = 60 + pixel[0] / 2;
    }
    for sideways in [
        image::imageops::rotate90(&page),
        image::imageops::rotate270(&page),
    ] {
        let mut png = Cursor::new(Vec::new());
        sideways
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let report = read("picture", &png.into_inner(), true);
        let text = report["passages"][0]["text"].as_str().unwrap();
        assert_eq!(
            text.to_ascii_lowercase().lines().collect::<Vec<_>>(),
            ["quarterly", "quarterly invoice 4812"],
            "{report}"
        );
    }
}

#[test]
fn indexed_office_queries_recover_located_evidence() {
    if std::env::var_os("AMPLEFILE_READER_INTEGRATION_CHILD").is_none() {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "indexed_office_queries_recover_located_evidence"])
                .env("AMPLEFILE_DOCUMENT_READER", WORKER)
                .env("AMPLEFILE_READER_INTEGRATION_CHILD", "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("folder");
    let state = temp.path().join("state");
    fs::create_dir(&root).unwrap();
    let folder = Registry::connect(&state, &root).unwrap();
    fs::write(root.join("survey.docx"), docx()).unwrap();
    fs::write(root.join("receipts.xlsx"), xlsx()).unwrap();
    fs::write(root.join("habitats.pptx"), pptx()).unwrap();
    fs::write(root.join("observations.pdf"), text_page()).unwrap();
    set_smart_search_enabled(&state, &folder, true).unwrap();
    let status = refresh_smart_search(&state, &folder).unwrap();
    assert_eq!(status.files, Some(4));
    for (q, p, field) in [
        ("aphelion", "survey.docx", "paragraphs"),
        ("orchard lease", "receipts.xlsx", "sheet"),
        ("redwood", "habitats.pptx", "slide"),
        ("mercury", "observations.pdf", "page"),
    ] {
        let reply = smart_search(&state, &folder, q, 10).unwrap();
        let h = reply
            .hits
            .iter()
            .find(|h| h.path.as_deref() == Some(p))
            .unwrap();
        assert!(!h.location[field].is_null(), "{q}: {:?}", h.location)
    }
}
#[test]
fn legacy_excel_mail_rtf_html_and_epub_read_only_material_in_the_document() {
    let mail=b"From: Ada Lovelace <ada@example.test>\r\nTo: Charles <charles@example.test>\r\nSubject: =?UTF-8?Q?Engine_notes_=E2=9C=93?=\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=parts\r\n\r\n--parts\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nCost: $1,000 + 20% in C:=5CLedger.\r\n--parts\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=private.txt\r\n\r\nexcluded attachment\r\n--parts--\r\n";
    let m = read("email", mail, false);
    let text = m["passages"][0]["text"].as_str().unwrap();
    assert!(text.contains("From: Ada Lovelace <ada@example.test>"));
    assert!(text.contains("Engine notes ✓"));
    assert!(text.contains(r"Cost: $1,000 + 20% in C:\Ledger."));
    assert!(!text.contains("excluded attachment"));
    let r = read(
        "rtf",
        br"{\rtf1\ansi A {\b botanical} sketch\par Greenhouse.}",
        false,
    );
    assert!(
        r["passages"][0]["text"]
            .as_str()
            .unwrap()
            .contains("botanical")
    );
    let h=read("html",b"<html><head><script>internalMarker</script></head><body><p>Visible &amp; searchable</p></body></html>",false);
    let text = h["passages"][0]["text"].as_str().unwrap();
    assert!(text.contains("Visible & searchable"));
    assert!(!text.contains("internalMarker"));
    let e = archive(&[
        (
            "META-INF/container.xml",
            r#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#,
        ),
        (
            "OPS/book.opf",
            r#"<package><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="b"/><itemref idref="a"/></spine></package>"#,
        ),
        ("OPS/a.xhtml", "<body>Final chapter</body>"),
        ("OPS/b.xhtml", "<body>Opening chapter</body>"),
    ]);
    let r = read("epub", &e, false);
    assert_eq!(r["passages"][0]["text"], "Opening chapter");
    assert_eq!(r["passages"][1]["location"]["part"], 2);
    let r = read("xls", include_bytes!("fixtures/reader/ledger.xls"), false);
    assert!(
        r["passages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["text"].as_str().unwrap().contains("Pumpkin escrow"))
    );
}

#[test]
fn multipage_tiff_returns_real_page_locations_and_skips_thumbnail_directories() {
    use tiff::{
        encoder::{TiffEncoder, colortype::Gray8},
        tags::Tag,
    };
    let invoice = image::load_from_memory(INVOICE).unwrap().to_luma8();
    let mut memory = Cursor::new(Vec::new());
    {
        let mut encoder = TiffEncoder::new(&mut memory).unwrap();
        let mut thumb = encoder.new_image::<Gray8>(1, 1).unwrap();
        thumb
            .encoder()
            .write_tag(Tag::NewSubfileType, 1u32)
            .unwrap();
        thumb.write_data(&[255]).unwrap();
        for _ in 0..2 {
            encoder
                .write_image::<Gray8>(invoice.width(), invoice.height(), &invoice)
                .unwrap();
        }
    }
    let result = read("tiff", memory.get_ref(), true);
    assert_eq!(result["outcome"], "read");
    assert_eq!(result["truncated"], false);
    assert_eq!(result["recognized"], 2);
    let pages = result["passages"].as_array().unwrap();
    assert_eq!(pages.len(), 2);
    for (i, p) in pages.iter().enumerate() {
        assert_eq!(p["location"]["page"], i + 1);
        assert!(
            p["text"]
                .as_str()
                .unwrap()
                .contains("Quarterly invoice 4812")
        );
    }
}

type DocumentFixture = (
    &'static str,
    &'static str,
    &'static [u8],
    &'static [&'static str],
);
const BINARY_AND_IWORK: &[DocumentFixture] = &[
    (
        "doc",
        "letter.doc",
        include_bytes!("fixtures/reader/letter.doc"),
        &["Jasper survey", "Amber deposits near Zürich.", "Λιθογραφία"],
    ),
    (
        "ppt",
        "talk.ppt",
        include_bytes!("fixtures/reader/talk.ppt"),
        &[
            "Galena observations",
            "Tourmaline deposits near Bogotá.",
            "Cinnabar sample",
        ],
    ),
    (
        "pages",
        "report.pages",
        include_bytes!("fixtures/reader/report.pages"),
        &["Byzantium survey", "The azurite mosaic needs restoration."],
    ),
    (
        "numbers",
        "ledger.numbers",
        include_bytes!("fixtures/reader/ledger.numbers"),
        &["Greenhouse", "Cardamom | 416", "Tamarind | 8"],
    ),
    (
        "keynote",
        "brief.key",
        include_bytes!("fixtures/reader/brief.key"),
        &[
            "Zircon briefing",
            "Redwood habitats",
            "Peridot review",
            "Aquifer mapping",
        ],
    ),
];
const PLACARD: &[u8] = include_bytes!("fixtures/reader/placard.png");
const AVIF: &[u8] = include_bytes!("fixtures/reader/invoice.avif");
const AVIF_SEQUENCE: &[u8] = include_bytes!("fixtures/reader/sequence.avif");
const NOTES: &[u8] = include_bytes!("fixtures/reader/notes.doc");
const OLD_NUMBERS: &[u8] = include_bytes!("fixtures/reader/legacy-ledger.numbers");

#[test]
fn word_note_stories_and_legacy_numbers_cells_are_searchable() {
    let notes = read("doc", NOTES, false);
    assert_eq!(notes["outcome"], "read");
    let notes = notes["passages"][0]["text"].as_str().unwrap();
    let phrases = [
        "Body on the granite survey.",
        "Field material reviewed.",
        "Footnote chrysoberyl identification.",
        "Endnote chalcopyrite specimen.",
    ];
    let mut remaining = notes;
    for phrase in phrases {
        remaining = remaining.split_once(phrase).expect(notes).1;
    }
    let legacy = read("numbers", OLD_NUMBERS, false);
    let modern = read(
        "numbers",
        include_bytes!("fixtures/reader/ledger.numbers"),
        false,
    );
    assert_eq!(legacy["outcome"], "read");
    assert_eq!(legacy["passages"], modern["passages"]);
}

#[test]
fn animated_avif_indexes_only_the_first_frame() {
    let mut sequence_only_brand = AVIF_SEQUENCE.to_vec();
    let compat = sequence_only_brand
        .windows(4)
        .position(|window| window == b"avif")
        .unwrap();
    sequence_only_brand[compat..compat + 4].copy_from_slice(b"avis");
    for bytes in [AVIF_SEQUENCE, sequence_only_brand.as_slice()] {
        let report = read("picture", bytes, true);
        assert_eq!(report["outcome"], "read", "{report}");
        let text = report["passages"][0]["text"].as_str().unwrap();
        assert!(text.contains("Quarterly invoice 4812"), "{text}");
        assert!(!text.contains("9073"), "{text}");
    }
}

#[test]
fn legacy_word_powerpoint_and_iwork_retain_searchable_text_order() {
    for &(format, _, bytes, phrases) in BINARY_AND_IWORK {
        let report = read(format, bytes, false);
        assert_eq!(report["outcome"], "read", "{format}: {report}");
        assert_eq!(report["truncated"], false, "{format}: {report}");
        let mut remaining = report["passages"][0]["text"].as_str().unwrap();
        for phrase in phrases {
            remaining = remaining
                .split_once(phrase)
                .unwrap_or_else(|| panic!("Missing {phrase:?} in {format}: {report}"))
                .1;
        }
        assert_eq!(report["passages"][0]["location"], serde_json::json!({}));
    }
}

#[test]
fn damaged_and_truncated_inputs_stay_inside_the_reader_contract() {
    let formats = BINARY_AND_IWORK
        .iter()
        .map(|&(format, _, bytes, _)| (format, bytes, false))
        .chain([
            ("doc", NOTES, false),
            ("numbers", OLD_NUMBERS, false),
            ("picture", AVIF, true),
            ("picture", AVIF_SEQUENCE, true),
            ("picture-labels", PLACARD, false),
        ]);
    for (format, bytes, pictures) in formats {
        for cut in [0, 1, 7, bytes.len() / 3] {
            let report = read(format, &bytes[..cut], pictures);
            assert_eq!(report["outcome"], "damaged", "{format}, {cut}: {report}");
            assert_eq!(report["passages"], serde_json::json!([]));
        }
        for offset in [0, bytes.len() / 8, bytes.len() / 2, bytes.len() - 5] {
            let mut corrupt = bytes.to_vec();
            let end = (offset + 9).min(corrupt.len());
            for byte in &mut corrupt[offset..end] {
                *byte ^= 0xff;
            }
            let report = read(format, &corrupt, pictures);
            assert!(
                matches!(
                    report["outcome"].as_str(),
                    Some("read" | "damaged" | "locked" | "too-large")
                ),
                "{format}, {offset}: {report}"
            );
            if report["outcome"] != "read" {
                assert_eq!(report["passages"], serde_json::json!([]));
            }
        }
    }
}

#[test]
fn recall_indexes_the_new_documents_and_avif_and_records_damage() {
    const TEST: &str = "recall_indexes_the_new_documents_and_avif_and_records_damage";
    const CHILD: &str = "AMPLEFILE_NEW_READERS_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST])
                .env("AMPLEFILE_DOCUMENT_READER", WORKER)
                .env(CHILD, "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("folder");
    let state = temp.path().join("state");
    fs::create_dir(&root).unwrap();
    let folder = Registry::connect(&state, &root).unwrap();
    for &(_, path, bytes, _) in BINARY_AND_IWORK {
        fs::write(root.join(path), bytes).unwrap();
    }
    fs::write(root.join("invoice.avif"), AVIF).unwrap();
    fs::write(
        root.join("grid-invoice.avif"),
        include_bytes!("fixtures/reader/grid-invoice.avif"),
    )
    .unwrap();
    fs::write(root.join("placard.png"), PLACARD).unwrap();
    fs::write(root.join("damaged.doc"), b"Damaged binary Word").unwrap();
    let (_, _, word, _) = BINARY_AND_IWORK[0];
    let mut locked = cfb::CompoundFile::open(Cursor::new(word.to_vec())).unwrap();
    let mut stream = locked.open_stream("WordDocument").unwrap();
    stream.seek(SeekFrom::Start(10)).unwrap();
    stream.write_all(&0x0300_u16.to_le_bytes()).unwrap();
    stream.flush().unwrap();
    drop(stream);
    fs::write(root.join("locked.doc"), locked.into_inner().into_inner()).unwrap();
    set_smart_search_enabled(&state, &folder, true).unwrap();
    configure_smart_search(&state, &folder, None, Some(false)).unwrap();
    refresh_smart_search(&state, &folder).unwrap();
    assert!(
        smart_search(&state, &folder, "4812", 10)
            .unwrap()
            .hits
            .is_empty()
    );

    let primary = read("picture", PLACARD, true);
    assert_eq!(primary["passages"], serde_json::json!([]));
    assert_eq!(primary["try_labels"], true);
    configure_smart_search(&state, &folder, None, Some(true)).unwrap();
    let status = refresh_smart_search(&state, &folder).unwrap();
    assert_eq!(status.files, Some(8));
    assert_eq!(status.unread_files, 0);
    let attention = smart_search_attention(&state, &folder, 0).unwrap();
    assert_eq!(attention.total, 2);
    assert_eq!(attention.entries[0].path, "damaged.doc");
    assert_eq!(attention.entries[0].reason, "damaged");
    assert_eq!(attention.entries[1].path, "locked.doc");
    assert_eq!(attention.entries[1].reason, "locked");
    for (query, path) in [
        ("Jasper", "letter.doc"),
        ("Cinnabar", "talk.ppt"),
        ("azurite", "report.pages"),
        ("Cardamom 416", "ledger.numbers"),
        ("Aquifer", "brief.key"),
        ("Quarterly invoice 4812", "invoice.avif"),
        ("Quarterly invoice 4812", "grid-invoice.avif"),
        ("Carnelian", "placard.png"),
    ] {
        let response = smart_search(&state, &folder, query, 10).unwrap();
        let hit = response
            .hits
            .iter()
            .find(|h| h.path.as_deref() == Some(path));
        assert!(hit.is_some(), "{query}: {:?}", response.hits);
        assert!(
            hit.unwrap().location.get("lines").is_none(),
            "{query} has synthetic source lines"
        );
    }
}
