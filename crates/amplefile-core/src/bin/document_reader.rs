//! A one-request helper. No filesystem path or account data is part of its protocol.
#[path = "../checkpoint/smart_search/reader/avif.rs"]
mod avif;
#[path = "../checkpoint/smart_search/reader/avif_grid.rs"]
mod avif_grid;
#[path = "../checkpoint/smart_search/reader/binary_office.rs"]
mod binary_office;
#[path = "../checkpoint/smart_search/reader/contract.rs"]
mod contract;
#[path = "../checkpoint/smart_search/reader/documents.rs"]
mod documents;
#[path = "../checkpoint/smart_search/reader/iwork.rs"]
mod iwork;
#[path = "../checkpoint/smart_search/reader/iwork_archive.rs"]
mod iwork_archive;
#[path = "../checkpoint/smart_search/reader/iwork_chart.rs"]
mod iwork_chart;
#[path = "../checkpoint/smart_search/reader/iwork_package.rs"]
mod iwork_package;
#[path = "../checkpoint/smart_search/reader/iwork_table.rs"]
mod iwork_table;
#[path = "../checkpoint/smart_search/reader/iwork_xml.rs"]
mod iwork_xml;
#[path = "../checkpoint/smart_search/reader/ocr.rs"]
mod ocr;
#[path = "../checkpoint/smart_search/reader/office.rs"]
mod office;
#[path = "../checkpoint/smart_search/reader/pages.rs"]
mod pages;
#[path = "../checkpoint/smart_search/reader/picture_labels.rs"]
mod picture_labels;
#[path = "../checkpoint/smart_search/reader/sandbox.rs"]
mod sandbox;
#[path = "../checkpoint/smart_search/reader/text_report.rs"]
mod text_report;
use contract::{Outcome, Report};
use std::io::{self, Read};

fn run() -> io::Result<Report> {
    let mut args = std::env::args().skip(1);
    let format = args.next().unwrap_or_default();
    let pictures = args.next().as_deref() == Some("pictures");
    let start = args
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1u32)
        .clamp(1, 500);
    let remaining = args
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300usize)
        .min(300);
    sandbox::resources()?;
    let labels = format == "picture-labels";
    if pictures || labels {
        // SAFETY: this one-request binary has yet to start any threads.
        unsafe { std::env::set_var("RTEN_NUM_THREADS", "1") };
        // Wait for both pools' workers to start before seccomp applies to
        // all threads. The pthread startup syscalls must finish first.
        rten::thread_pool().run(|| {});
        rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build_global()
            .map_err(io::Error::other)?;
        rayon::broadcast(|_| {});
    }
    let mut ocr = (pictures && !labels).then(ocr::Ocr::default);
    sandbox::enter()?;
    if format == "probe" {
        if std::fs::File::open("/dev/null").is_ok()
            || std::net::TcpListener::bind(("127.0.0.1", 0)).is_ok()
        {
            return Err(io::Error::other("Reader isolation failed."));
        }
        return Ok(Report::outcome(Outcome::Read));
    }
    let limit = if format == "pdf" {
        contract::PDF_BYTES
    } else {
        contract::DOCUMENT_BYTES
    };
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Ok(Report::outcome(Outcome::TooLarge));
    }
    let result = match format.as_str() {
        "pages" | "numbers" | "keynote" => iwork::read(&bytes, &format),
        "pages-xml" => iwork::read_package(&bytes, "pages"),
        "numbers-xml" => iwork::read_package(&bytes, "numbers"),
        "keynote-xml" => iwork::read_package(&bytes, "keynote"),
        "doc" | "ppt" => binary_office::read(&bytes, &format),
        "docx" | "xlsx" | "pptx" => office::read(&bytes, &format),
        "email" | "html" | "rtf" | "xls" => documents::read(&bytes, &format),
        "epub" => office::epub(&bytes),
        "pdf" => pages::pdf(bytes, start, pictures, remaining, ocr.as_mut()),
        "picture" => pages::picture(&bytes, ocr.as_mut()),
        "picture-labels" => pages::picture_pixels(&bytes).and_then(|picture| {
            picture_labels::Labels::open()
                .ok_or(Outcome::Unavailable)?
                .read(&picture)
        }),
        "tiff" => pages::tiff(bytes, start, remaining, ocr.as_mut()),
        _ => Err(Outcome::Unavailable),
    };
    Ok(result.unwrap_or_else(Report::outcome))
}
fn main() {
    match run() {
        Ok(report) if serde_json::to_writer(std::io::stdout().lock(), &report).is_ok() => {}
        _ => std::process::exit(1),
    }
}
