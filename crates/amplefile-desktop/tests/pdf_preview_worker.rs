#![cfg(target_os = "linux")]

use rustix::process::{Pid, Resource, Rlimit, prlimit};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    time::Duration,
};

fn pdf() -> io::Result<File> {
    let mut file = tempfile::tempfile()?;
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Contents 6 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 7 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 8 0 R >>",
        "<< /Length 26 >>\nstream\n1 0 0 rg 0 0 100 200 re f\nendstream",
        "<< /Length 26 >>\nstream\n0 0 1 rg 0 0 100 100 re f\nendstream",
        "<< /Length 26 >>\nstream\n0 1 0 rg 0 0 200 100 re f\nendstream",
    ];
    use std::io::Seek;
    writeln!(file, "%PDF-1.4")?;
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(file.stream_position()?);
        writeln!(file, "{} 0 obj\n{object}\nendobj", i + 1)?;
    }
    let xref = file.stream_position()?;
    writeln!(file, "xref\n0 9\n0000000000 65535 f ")?;
    for offset in offsets {
        writeln!(file, "{offset:010} 00000 n ")?;
    }
    writeln!(
        file,
        "trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )?;
    // Leave the input cursor at EOF. The worker uses the pinned descriptor
    // positionally, including when it restarts for a neighboring page.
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
    fn start(file: &File) -> io::Result<Self> {
        let (socket, remote) = UnixStream::pair()?;
        socket.set_read_timeout(Some(Duration::from_secs(8)))?;
        let child = Command::new(env!("CARGO_BIN_EXE_amplefile-desktop"))
            .arg("--pdf-render-worker")
            .stdin(file.try_clone()?)
            .stdout(OwnedFd::from(remote))
            .stderr(Stdio::null())
            .spawn()?;
        let mut renderer = Self { socket, child };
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

#[test]
fn decoder_budget_ends_only_the_render_and_the_next_page_can_open() -> io::Result<()> {
    let file = pdf()?;
    let mut worker = Renderer::start(&file)?;
    assert_eq!(worker.page(0, 160)?, (80, 160, [255, 0, 0, 255]));
    let child = Pid::from_child(&worker.child);
    let cap = rustix::process::getrlimit(Resource::As)
        .current
        .map_or(512 << 20, |limit| limit.min(512 << 20));
    let status = fs::read_to_string(format!("/proc/{}/status", child.as_raw_nonzero()))?;
    let used = status
        .lines()
        .find_map(|line| line.strip_prefix("VmSize:"))
        .and_then(|size| size.split_whitespace().next())
        .and_then(|size| size.parse::<u64>().ok())
        .expect("virtual size in KiB")
        * 1024;
    // A small ordinary PDF reaches the same kernel allocation failure under
    // a deliberately tight budget, without allocating hundreds of MiB in CI.
    let inherited = prlimit(
        Some(child),
        Resource::As,
        Rlimit {
            current: Some(used),
            maximum: Some(used),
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
        .page(1, 1200)
        .expect_err("page exceeds the address-space budget");
    assert_eq!(failure.kind(), io::ErrorKind::UnexpectedEof);
    assert!(!worker.child.wait()?.success());
    drop(worker);

    let mut restarted = Renderer::start(&file)?;
    assert_eq!(restarted.page(2, 1200)?, (1200, 600, [0, 255, 0, 255]));
    assert_eq!(restarted.page(1, 1200)?, (1200, 1200, [0, 0, 255, 255]));
    Ok(())
}
