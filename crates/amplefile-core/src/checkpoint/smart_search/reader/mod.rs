//! Only opaque bytes and the requested reader mode cross into the helper.
mod contract;
mod iwork_package;
pub(crate) use contract::{DOCUMENT_BYTES, Outcome, PDF_BYTES, Report};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
pub(crate) fn format(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "doc" => Some("doc"),
        "ppt" => Some("ppt"),
        "pages" => Some("pages"),
        "numbers" => Some("numbers"),
        "key" => Some("keynote"),
        "docx" | "docm" | "dotm" | "dotx" => Some("docx"),
        "xlsx" | "xlsm" | "xltx" | "xltm" => Some("xlsx"),
        "pptx" | "pptm" | "potx" | "potm" => Some("pptx"),
        "pdf" => Some("pdf"),
        "eml" => Some("email"),
        "rtf" => Some("rtf"),
        "html" | "htm" => Some("html"),
        "epub" => Some("epub"),
        "xls" | "xlsb" => Some("xls"),
        "png" | "jpeg" | "jpg" | "gif" | "bmp" | "webp" | "avif" => Some("picture"),
        "tiff" | "tif" => Some("tiff"),
        _ => None,
    }
}
pub(crate) fn package_format(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("pages") {
        Some("pages-xml")
    } else if ext.eq_ignore_ascii_case("numbers") {
        Some("numbers-xml")
    } else if ext.eq_ignore_ascii_case("key") {
        Some("keynote-xml")
    } else {
        None
    }
}

/// Only the byte stream of a fixed member crosses the reader boundary.
pub(crate) fn package_member(dir: &std::os::fd::OwnedFd) -> std::io::Result<std::fs::File> {
    for name in iwork_package::MEMBERS {
        if let Some(file) = crate::portable::optional(crate::portable::file_at(dir, name))? {
            return Ok(file);
        }
    }
    Err(std::io::ErrorKind::NotFound.into())
}

pub(crate) fn revision(path: &Path) -> Option<u32> {
    (package_format(path).is_some() || path.extension()?.eq_ignore_ascii_case("avif")).then_some(13)
}

fn worker() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("AMPLEFILE_DOCUMENT_READER") {
        let p = PathBuf::from(p);
        return p.is_absolute().then_some(p);
    }
    Some(
        std::env::current_exe()
            .ok()?
            .parent()?
            .join("amplefile-document-reader"),
    )
}
fn batch(
    binary: &Path,
    format: &str,
    bytes: &[u8],
    pictures: bool,
    start: u32,
    ocr_remaining: usize,
    cancelled: &dyn Fn() -> bool,
) -> Report {
    let mut command = Command::new(binary);
    command
        .current_dir("/")
        .env_clear()
        .env("OMP_NUM_THREADS", "1")
        .env("OMP_THREAD_LIMIT", "1")
        .env("RAYON_NUM_THREADS", "1")
        .arg(format)
        .arg(if pictures { "pictures" } else { "text" })
        .arg(start.to_string())
        .arg(ocr_remaining.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return Report::outcome(Outcome::Unavailable);
    };
    let mut input = child
        .stdin
        .take()
        .expect("The document reader is spawned with piped stdin");
    let output = child
        .stdout
        .take()
        .expect("The document reader is spawned with piped stdout");
    let deadline = Instant::now()
        + Duration::from_secs(if matches!(format, "docx" | "pptx" | "xlsx") {
            10
        } else {
            60
        });
    std::thread::scope(|threads| {
        let writer = threads.spawn(move || input.write_all(bytes));
        let reader = threads.spawn(move || {
            let mut response = Vec::new();
            output
                .take((contract::MAX_TEXT * 3 + 1) as u64)
                .read_to_end(&mut response)
                .ok()?;
            Some(response)
        });
        let outcome = loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    break if status.success() {
                        Outcome::Read
                    } else {
                        Outcome::ReaderEnded
                    };
                }
                Ok(None) if !cancelled() && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break if result.is_err() {
                        Outcome::ReaderEnded
                    } else {
                        Outcome::TimedOut
                    };
                }
            }
        };
        let wrote = writer.join().ok().is_some_and(|r| r.is_ok());
        let response = reader.join().ok().flatten();
        if outcome != Outcome::Read {
            return Report::outcome(outcome);
        }
        if wrote
            && let Some(data) = response
            && data.len() <= contract::MAX_TEXT * 3
            && let Ok(report) = serde_json::from_slice::<Report>(&data)
            && report.passages.len() <= 2000
            && report.recognized <= 8
        {
            return report;
        }
        Report::outcome(Outcome::ReaderEnded)
    })
}
pub(crate) fn read(
    format: &str,
    bytes: &[u8],
    pictures: bool,
    cancelled: &dyn Fn() -> bool,
) -> Report {
    let Some(binary) = worker() else {
        return Report::outcome(Outcome::Unavailable);
    };
    let mut result = Report::outcome(Outcome::Read);
    let mut offset = 1;
    let mut budget = 300;
    let mut total = 0;
    loop {
        let mut report = batch(&binary, format, bytes, pictures, offset, budget, cancelled);
        if pictures
            && format == "picture"
            && report.outcome == Outcome::Read
            && report.try_labels
            && !cancelled()
        {
            report = batch(
                &binary,
                "picture-labels",
                bytes,
                false,
                offset,
                budget,
                cancelled,
            );
            // The primary reader ran. A failed label model load is a read
            // failure, so it uses the index's existing bounded retry.
            if report.outcome == Outcome::Unavailable {
                report.outcome = Outcome::ReaderEnded;
            }
        }
        if report.outcome != Outcome::Read {
            return report;
        }
        budget = budget.saturating_sub(report.recognized);
        result.truncated |= report.truncated;
        for p in report.passages {
            total += p.text.len();
            if total > contract::MAX_TEXT || result.passages.len() >= 2000 {
                result.truncated = true;
                return result;
            }
            result.passages.push(p);
        }
        match report.next_page {
            Some(next) if matches!(format, "pdf" | "tiff") && next > offset && next <= 500 => {
                offset = next
            }
            None => return result,
            _ => return Report::outcome(Outcome::ReaderEnded),
        }
    }
}
