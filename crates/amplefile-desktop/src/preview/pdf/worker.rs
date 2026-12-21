//! The desktop passes a pinned source file and a private socket to a renderer
//! process. Decoder panics, allocation failures and cancellation stop there.
use hayro::{
    PixmapSettings, RenderCache,
    hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfData},
};
use image::RgbaImage;
use rustix::process::{Resource, Rlimit, setrlimit};
use std::{
    fs::File,
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::OwnedFd,
        unix::{
            fs::{FileExt, MetadataExt},
            net::UnixStream,
        },
    },
    panic::{AssertUnwindSafe, catch_unwind},
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
mod snapshot;

pub(crate) const ARGUMENT: &str = "--pdf-render-worker";
pub(super) const MAX_SIDE: u16 = 1200;
const FILE_LIMIT: u64 = 200 << 20;
const WORKER_MEMORY: u64 = 512 << 20;
const MAX_PAGES: u32 = 100_000;
const CACHE_RENDERS: usize = 12;
const IO_TIMEOUT: Duration = Duration::from_secs(8);
const LOCKED: u32 = u32::MAX;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_bytes<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// A trickle of partial reads must not extend the render or metadata deadline.
struct Reply<'a> {
    socket: &'a UnixStream,
    deadline: Instant,
}

impl Reply<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }

    fn request(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        self.socket.write_all(bytes)
    }
}

impl Read for Reply<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        amplefile_platform::unix_socket::set_read_timeout(self.socket, self.remaining()?)?;
        let count = self
            .socket
            .read(bytes)
            .map_err(|error| match error.kind() {
                io::ErrorKind::WouldBlock => io::ErrorKind::TimedOut.into(),
                _ => error,
            })?;
        self.remaining()?;
        Ok(count)
    }
}

#[derive(Default)]
enum CancelState {
    #[default]
    Waiting,
    Connected(UnixStream),
    Canceled,
}

#[derive(Default)]
pub(in crate::preview) struct Cancellation(Mutex<CancelState>);

impl Cancellation {
    fn connect(&self, socket: &UnixStream) -> io::Result<()> {
        let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if matches!(*state, CancelState::Canceled) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        *state = CancelState::Connected(socket.try_clone()?);
        Ok(())
    }

    pub(in crate::preview) fn cancel(&self) {
        let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if let CancelState::Connected(socket) =
            std::mem::replace(&mut *state, CancelState::Canceled)
        {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    pub(super) fn canceled(&self) -> bool {
        matches!(
            *self.0.lock().unwrap_or_else(|error| error.into_inner()),
            CancelState::Canceled
        )
    }
}

pub(super) struct Worker {
    socket: UnixStream,
    child: Child,
}

impl Worker {
    pub(super) fn open(file: &File, cancel: &Cancellation) -> io::Result<(Self, Vec<f32>)> {
        Self::start(file, cancel, false, Instant::now() + IO_TIMEOUT)
    }

    pub(super) fn thumbnail(
        file: &File,
        side: u16,
        cancel: &Cancellation,
    ) -> io::Result<RgbaImage> {
        let deadline = Instant::now() + IO_TIMEOUT;
        let (mut worker, _) = Self::start(file, cancel, true, deadline)?;
        worker.render_until(0, side, cancel, deadline)
    }

    fn start(
        file: &File,
        cancel: &Cancellation,
        thumbnail: bool,
        deadline: Instant,
    ) -> io::Result<(Self, Vec<f32>)> {
        let length = file.metadata()?.len();
        if length > FILE_LIMIT {
            return Err(invalid("This PDF is too large to preview."));
        }
        let (socket, remote) = UnixStream::pair()?;
        cancel.connect(&socket)?;
        let mut command = Command::new(std::env::current_exe()?);
        // Keep cleanup in the parent too. A cancelled or timed-out renderer
        // can be killed between creating a clone and unlinking it.
        #[cfg(target_os = "macos")]
        let _cleanup = snapshot::prepare(&mut command, length);
        command.arg(ARGUMENT);
        if thumbnail {
            command.arg("thumbnail");
        }
        let child = command
            .stdin(file.try_clone()?)
            .stdout(OwnedFd::from(remote))
            .stderr(Stdio::null())
            .spawn()?;
        let worker = Self { socket, child };
        let mut reply = Reply {
            socket: &worker.socket,
            deadline,
        };
        let unreadable = |_| invalid("This PDF could not be displayed.");
        let count = u32::from_le_bytes(read_bytes(&mut reply).map_err(unreadable)?);
        if count == LOCKED {
            return Err(invalid("This PDF is password-protected."));
        }
        if !(1..=MAX_PAGES).contains(&count) {
            return Err(invalid("This PDF could not be displayed."));
        }
        let mut bytes = vec![0; count as usize * 4];
        reply.read_exact(&mut bytes).map_err(unreadable)?;
        let ratios = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Ok((worker, ratios))
    }

    pub(super) fn load_page(
        idle: Option<Self>,
        file: &File,
        index: usize,
        side: u16,
        cancel: &Cancellation,
    ) -> io::Result<(RgbaImage, Self)> {
        let deadline = Instant::now() + IO_TIMEOUT;
        let mut worker = match idle {
            Some(worker) => worker,
            None => Self::start(file, cancel, false, deadline)?.0,
        };
        let image = worker.render_until(index, side, cancel, deadline)?;
        Ok((image, worker))
    }

    fn render_until(
        &mut self,
        index: usize,
        side: u16,
        cancel: &Cancellation,
        deadline: Instant,
    ) -> io::Result<RgbaImage> {
        if index >= MAX_PAGES as usize || !(1..=MAX_SIDE).contains(&side) {
            return Err(invalid("Invalid PDF page request."));
        }
        cancel.connect(&self.socket)?;
        let mut reply = Reply {
            socket: &self.socket,
            deadline,
        };
        let mut request = [0; 6];
        request[..4].copy_from_slice(&(index as u32).to_le_bytes());
        request[4..].copy_from_slice(&side.to_le_bytes());
        reply.request(&request)?;
        let width = u16::from_le_bytes(read_bytes(&mut reply)?);
        let height = u16::from_le_bytes(read_bytes(&mut reply)?);
        if width == 0 || height == 0 || width > side || height > side {
            return Err(invalid("This PDF page could not be displayed."));
        }
        let mut pixels = vec![0; usize::from(width) * usize::from(height) * 4];
        reply.read_exact(&mut pixels)?;
        RgbaImage::from_raw(width.into(), height.into(), pixels)
            .ok_or_else(|| invalid("This PDF page could not be displayed."))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn set_cap(resource: Resource, cap: u64) -> io::Result<()> {
    let inherited = rustix::process::getrlimit(resource);
    let cap = inherited.current.map_or(cap, |current| current.min(cap));
    setrlimit(
        resource,
        Rlimit {
            current: Some(cap),
            maximum: Some(cap),
        },
    )?;
    Ok(())
}

fn read_pdf(file: &File) -> io::Result<PdfData> {
    let before = file.metadata()?;
    let length = before.len();
    if length > FILE_LIMIT {
        return Err(invalid("This PDF is too large to preview."));
    }
    if !before.is_file() || length == 0 {
        return Err(invalid("This PDF could not be displayed."));
    }
    // The open descriptor pins the inode, but another application can still
    // edit or truncate it while the decoder holds references into the PDF.
    // Take a bounded snapshot in the renderer without moving the caller's cursor.
    let bytes = snapshot_bytes(file, &before)?;
    let after = file.metadata()?;
    if after.len() != length
        || after.modified()? != before.modified()?
        || after.ctime() != before.ctime()
        || after.ctime_nsec() != before.ctime_nsec()
    {
        return Err(invalid("The PDF changed while opening. Try again."));
    }
    Ok(bytes)
}

fn snapshot_bytes(file: &File, before: &std::fs::Metadata) -> io::Result<PdfData> {
    #[cfg(target_os = "macos")]
    if let Some(snapshot) = snapshot::try_clone(file, before) {
        return Ok(snapshot);
    }
    let mut bytes = vec![0; before.len() as usize];
    file.read_exact_at(&mut bytes, 0)?;
    Ok(bytes.into())
}

fn aspect_ratio(width: f32, height: f32) -> f32 {
    if width.is_finite() && width > 0. && height.is_finite() && height > 0. {
        (height / width).clamp(0.05, 20.)
    } else {
        1.
    }
}

fn serve(file: File, mut socket: UnixStream, thumbnail: bool) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    set_cap(Resource::As, WORKER_MEMORY)?;
    #[cfg(target_os = "macos")]
    amplefile_core::watch_helper_memory(WORKER_MEMORY)?;
    set_cap(Resource::Core, 0)?;
    let pdf = match Pdf::new(read_pdf(&file)?) {
        Ok(pdf) => pdf,
        Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected)) => {
            socket.write_all(&LOCKED.to_le_bytes())?;
            return Ok(());
        }
        Err(_) => return Err(invalid("This PDF could not be displayed.")),
    };
    let pages = pdf.pages();
    if pages.is_empty() || pages.len() > MAX_PAGES as usize {
        return Err(invalid("This PDF could not be displayed."));
    }
    let count = if thumbnail { 1 } else { pages.len() };
    let mut header = Vec::with_capacity(4 + count * 4);
    header.extend((count as u32).to_le_bytes());
    for page in pages.iter().take(count) {
        let (width, height) = page.render_dimensions();
        header.extend(aspect_ratio(width, height).to_le_bytes());
    }
    socket.write_all(&header)?;
    let mut cache = RenderCache::new();
    let mut rendered = 0;
    loop {
        let index = u32::from_le_bytes(read_bytes(&mut socket)?) as usize;
        let side = u16::from_le_bytes(read_bytes(&mut socket)?);
        let page = pages
            .get(index)
            .ok_or_else(|| invalid("Invalid PDF page."))?;
        let (width, height) = page.render_dimensions();
        if !(1..=MAX_SIDE).contains(&side)
            || !width.is_finite()
            || width <= 0.
            || !height.is_finite()
            || height <= 0.
        {
            return Err(invalid("Invalid PDF page dimensions."));
        }
        // A document cache shares fonts, decoded object resources and outlines
        // across nearby requests. Recycle it periodically inside the hard cap.
        if rendered == CACHE_RENDERS {
            cache = RenderCache::new();
            rendered = 0;
        }
        let scale = f32::from(side) / width.max(height);
        let pixels = hayro::render(
            page,
            &cache,
            &Default::default(),
            &Default::default(),
            &PixmapSettings {
                x_scale: scale.max(1. / width),
                y_scale: scale.max(1. / height),
                bg_color: hayro::vello_cpu::color::palette::css::WHITE,
            },
        );
        rendered += 1;
        let mut size = [0; 4];
        size[..2].copy_from_slice(&pixels.width().to_le_bytes());
        size[2..].copy_from_slice(&pixels.height().to_le_bytes());
        socket.write_all(&size)?;
        socket.write_all(pixels.data_as_u8_slice())?;
        if thumbnail {
            return Ok(());
        }
    }
}

fn helper_status(run: impl FnOnce() -> io::Result<()>) -> i32 {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(())) => 0,
        Ok(Err(error)) if error.kind() == io::ErrorKind::UnexpectedEof => 0,
        _ => 1,
    }
}

pub(crate) fn run() {
    let status = helper_status(|| {
        let file = File::from(rustix::io::dup(io::stdin())?);
        let socket = UnixStream::from(rustix::io::dup(io::stdout())?);
        let thumbnail = std::env::args_os()
            .nth(2)
            .is_some_and(|arg| arg == "thumbnail");
        serve(file, socket, thumbnail)
    });
    if status != 0 {
        std::process::exit(status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_renderer_reads_a_stable_copy_without_seeking_the_shared_descriptor() -> io::Result<()> {
        use std::io::Seek;
        let mut file = tempfile::tempfile()?;
        assert!(read_pdf(&file).is_err());
        file.write_all(b"first edition")?;
        let bytes = read_pdf(&file)?;
        assert_eq!(file.stream_position()?, bytes.as_ref().len() as u64);
        file.set_len(0)?;
        assert_eq!(bytes.as_ref(), b"first edition");
        file.set_len(FILE_LIMIT + 1)?;
        assert!(read_pdf(&file).is_err());
        Ok(())
    }

    #[test]
    fn the_helper_catches_decoder_panics_at_its_process_boundary() {
        assert_eq!(helper_status(|| panic!("synthetic decoder failure")), 1);
        assert_eq!(helper_status(|| Ok(())), 0);
    }

    #[test]
    fn a_nonresponsive_renderer_times_out_and_is_reaped() -> io::Result<()> {
        let (socket, _peer) = UnixStream::pair()?;
        // A normal sleeping subprocess stands in for a decoder that never replies.
        let child = Command::new("sleep").arg("60").spawn()?;
        let mut renderer = Worker { socket, child };
        let deadline = Instant::now() + Duration::from_millis(80);
        let failure = renderer
            .render_until(0, 128, &Cancellation::default(), deadline)
            .unwrap_err();
        assert_eq!(failure.kind(), io::ErrorKind::TimedOut);
        let pid = rustix::process::Pid::from_child(&renderer.child);
        drop(renderer);
        assert!(matches!(
            rustix::process::waitpid(Some(pid), rustix::process::WaitOptions::NOHANG),
            Err(rustix::io::Errno::CHILD)
        ));
        Ok(())
    }

    #[test]
    fn the_metadata_deadline_expires_even_with_partial_replies() -> io::Result<()> {
        let (socket, mut peer) = UnixStream::pair()?;
        peer.write_all(&[1, 0])?;
        let deadline = Instant::now() + Duration::from_millis(80);
        let mut reply = Reply {
            socket: &socket,
            deadline,
        };
        assert_eq!(read_bytes::<2>(&mut reply)?, [1, 0]);
        let failure = read_bytes::<2>(&mut reply).unwrap_err();
        assert_eq!(failure.kind(), io::ErrorKind::TimedOut);
        // A late tail cannot revive the response or start a new timeout.
        peer.write_all(&[0, 0])?;
        assert_eq!(
            read_bytes::<2>(&mut reply).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        Ok(())
    }

    #[test]
    fn cancel_interrupts_the_reply_and_prevents_starting_another_request() -> io::Result<()> {
        let cancel = Cancellation::default();
        let (mut reader, peer) = UnixStream::pair()?;
        reader.set_read_timeout(Some(Duration::from_secs(1)))?;
        cancel.connect(&reader)?;
        std::thread::scope(|scope| {
            let reply = scope.spawn(|| read_bytes::<4>(&mut reader));
            cancel.cancel();
            assert_eq!(
                reply.join().unwrap().unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        });
        assert!(cancel.canceled());
        assert_eq!(
            cancel.connect(&peer).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        Ok(())
    }
}
