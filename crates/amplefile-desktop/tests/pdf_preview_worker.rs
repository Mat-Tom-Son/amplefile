#[cfg(target_os = "linux")]
use rustix::process::{Pid, Resource, Rlimit, prlimit};
#[cfg(target_os = "linux")]
use std::fs;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    time::Duration,
};

fn pdf(padding: u64, scan: bool) -> io::Result<File> {
    let mut file = tempfile::tempfile()?;
    let mut objects: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Contents 6 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 7 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 8 0 R >>",
        "<< /Length 26 >>\nstream\n1 0 0 rg 0 0 100 200 re f\nendstream",
        "<< /Length 26 >>\nstream\n0 0 1 rg 0 0 100 100 re f\nendstream",
        "<< /Length 26 >>\nstream\n0 1 0 rg 0 0 200 100 re f\nendstream",
    ]
    .into_iter()
    .map(|object| object.as_bytes().to_vec())
    .collect();
    if scan {
        objects[3] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 7 0 R /Resources << /XObject << /Scan 9 0 R >> >> >>".to_vec();
        let content = b"q 100 0 0 100 0 0 cm /Scan Do Q\n";
        objects[6] = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        objects[6].extend_from_slice(content);
        objects[6].extend_from_slice(b"endstream");
        let width = 2048;
        let length = width * width;
        let mut image = format!("<< /Type /XObject /Subtype /Image /Width {width} /Height {width} /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {length} >>\nstream\n").into_bytes();
        image.resize(image.len() + length, 128);
        image.extend_from_slice(b"\nendstream");
        objects.push(image);
    }
    writeln!(file, "%PDF-1.4")?;
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(file.stream_position()?);
        writeln!(file, "{} 0 obj", i + 1)?;
        file.write_all(object)?;
        writeln!(file, "\nendobj")?;
    }
    if padding > 0 {
        offsets.push(file.stream_position()?);
        writeln!(
            file,
            "{} 0 obj\n<< /Length {padding} >>\nstream",
            offsets.len()
        )?;
        file.seek(SeekFrom::Current(padding as i64))?;
        writeln!(file, "\nendstream\nendobj")?;
    }
    let xref = file.stream_position()?;
    let size = offsets.len() + 1;
    writeln!(file, "xref\n0 {size}\n0000000000 65535 f ")?;
    for offset in offsets {
        writeln!(file, "{offset:010} 00000 n ")?;
    }
    writeln!(
        file,
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )?;
    // Leave the input cursor at EOF. The worker maps the pinned descriptor, including when it restarts for a neighboring page.
    Ok(file)
}

struct Renderer {
    socket: UnixStream,
    child: Child,
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Renderer {
    fn launch(file: &File, mode: Option<&str>) -> io::Result<Self> {
        let (socket, remote) = UnixStream::pair()?;
        socket.set_read_timeout(Some(Duration::from_secs(8)))?;
        let child = Command::new(env!("CARGO_BIN_EXE_amplefile-desktop"))
            .arg("--pdf-render-worker")
            .args(mode)
            .stdin(file.try_clone()?)
            .stdout(OwnedFd::from(remote))
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self { socket, child })
    }

    fn start(file: &File) -> io::Result<Self> {
        let mut renderer = Self::launch(file, None)?;
        let mut header = [0; 16];
        renderer.socket.read_exact(&mut header)?;
        let [count, first, middle, last] = *header.as_chunks::<4>().0 else {
            unreachable!("fixed-size PDF header")
        };
        assert_eq!(u32::from_le_bytes(count), 3);
        assert_eq!([first, middle, last].map(f32::from_le_bytes), [2., 1., 0.5]);
        Ok(renderer)
    }

    fn page(&mut self, index: u32, side: u16) -> io::Result<(u16, u16, [u8; 4])> {
        self.socket.write_all(&index.to_le_bytes())?;
        self.socket.write_all(&side.to_le_bytes())?;
        let mut width = [0; 2];
        let mut height = [0; 2];
        self.socket.read_exact(&mut width)?;
        self.socket.read_exact(&mut height)?;
        let (width, height) = (u16::from_le_bytes(width), u16::from_le_bytes(height));
        assert!((1..=side).contains(&width) && (1..=side).contains(&height));
        let mut pixels = vec![0; usize::from(width) * usize::from(height) * 4];
        self.socket.read_exact(&mut pixels)?;
        Ok((width, height, pixels[..4].try_into().expect("first pixel")))
    }
}

#[cfg(target_os = "linux")]
#[test]
fn decoder_budget_ends_only_the_render_and_the_next_page_can_open() -> io::Result<()> {
    let file = pdf(0, true)?;
    let mut worker = Renderer::start(&file)?;
    assert_eq!(worker.page(0, 160)?, (80, 160, [255, 0, 0, 255]));
    let child = Pid::from_child(&worker.child);
    let cap = rustix::process::getrlimit(Resource::As)
        .current
        .map_or(512 << 20, |limit| limit.min(512 << 20));
    let normal_scan = {
        let mut ordinary = Renderer::start(&file)?;
        ordinary.page(1, 160)?
    };
    let (width, height, [red, green, blue, alpha]) = normal_scan;
    assert_eq!((width, height, alpha), (160, 160, 255));
    assert_eq!((green, blue), (red, red));
    assert!((126..=129).contains(&red));
    // Use a real grayscale scan and lower only this helper's decoder budget.
    let allowed = memory_kib(child, "VmSize:")? * 1024 + (3 << 20);
    let inherited = prlimit(
        Some(child),
        Resource::As,
        Rlimit {
            current: Some(allowed),
            maximum: Some(allowed),
        },
    )?;
    assert_eq!(
        inherited,
        Rlimit {
            current: Some(cap),
            maximum: Some(cap)
        }
    );
    let failure = worker
        .page(1, 160)
        .expect_err("page exceeds the address-space budget");
    assert_eq!(failure.kind(), io::ErrorKind::UnexpectedEof);
    assert!(!worker.child.wait()?.success());
    drop(worker);

    let mut restarted = Renderer::start(&file)?;
    assert_eq!(restarted.page(2, 1200)?, (1200, 600, [0, 255, 0, 255]));
    assert_eq!(restarted.page(1, 160)?, normal_scan);
    Ok(())
}

#[cfg(target_os = "linux")]
fn memory_kib(pid: Pid, field: &str) -> io::Result<u64> {
    let status = fs::read_to_string(format!("/proc/{}/status", pid.as_raw_nonzero()))?;
    Ok(status
        .lines()
        .find_map(|line| line.strip_prefix(field))
        .and_then(|size| size.split_whitespace().next())
        .and_then(|size| size.parse::<u64>().ok())
        .expect("process memory in KiB"))
}

#[test]
fn a_corrupt_pdf_ends_the_metadata_request_without_a_page_header() -> io::Result<()> {
    let mut file = tempfile::tempfile()?;
    file.write_all(b"%PDF-1.4\ninvalid trailer\n")?;
    let mut worker = Renderer::launch(&file, None)?;
    let mut response = Vec::new();
    worker.socket.read_to_end(&mut response)?;
    assert!(response.is_empty());
    assert!(!worker.child.wait()?.success());
    Ok(())
}

#[test]
fn a_password_protected_pdf_reports_locked_without_requesting_a_page() -> io::Result<()> {
    let mut file = tempfile::tempfile()?;
    file.write_all(include_bytes!("fixtures/password-protected.pdf"))?;
    let mut worker = Renderer::launch(&file, None)?;
    let mut response = Vec::new();
    worker.socket.read_to_end(&mut response)?;
    assert_eq!(response, u32::MAX.to_le_bytes());
    assert!(worker.child.wait()?.success());
    Ok(())
}

#[test]
fn a_thumbnail_does_not_copy_the_document_or_return_other_page_sizes() -> io::Result<()> {
    let file = pdf(160 << 20, false)?;
    let mut worker = Renderer::launch(&file, Some("thumbnail"))?;
    let mut header = [0; 8];
    worker.socket.read_exact(&mut header)?;
    assert_eq!(header[..4], 1_u32.to_le_bytes());
    assert_eq!(header[4..], 2_f32.to_le_bytes());
    #[cfg(target_os = "linux")]
    assert!(memory_kib(Pid::from_child(&worker.child), "RssAnon:")? < 64 * 1024);
    assert_eq!(worker.page(0, 96)?, (48, 96, [255, 0, 0, 255]));
    assert!(worker.child.wait()?.success());
    Ok(())
}
