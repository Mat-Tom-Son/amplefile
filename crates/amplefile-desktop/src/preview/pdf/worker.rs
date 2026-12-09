//! The desktop passes a pinned source file and a private socket to a renderer
//! process. Decoder panics, allocation failures and cancellation stop there.
use hayro::{PixmapSettings, RenderCache, hayro_syntax::Pdf};
use image::RgbaImage;
use rustix::process::{Resource, Rlimit, setrlimit};
use std::{
    fs::File,
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::OwnedFd,
        unix::{fs::FileExt, net::UnixStream},
    },
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::Duration,
};

pub(crate) const ARGUMENT: &str = "--pdf-render-worker";
pub(super) const MAX_SIDE: u16 = 1200;
const FILE_LIMIT: u64 = 200 << 20;
const WORKER_MEMORY: u64 = 512 << 20;
const MAX_PAGES: u32 = 100_000;
const CACHE_RENDERS: usize = 12;
const IO_TIMEOUT: Duration = Duration::from_secs(8);

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_bytes<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[derive(Default)]
enum CancelState {
    #[default]
    Waiting,
    Connected(UnixStream),
    Canceled,
}

#[derive(Default)]
pub(super) struct Cancellation(Mutex<CancelState>);

impl Cancellation {
    fn connect(&self, socket: &UnixStream) -> io::Result<()> {
        let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if matches!(*state, CancelState::Canceled) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        *state = CancelState::Connected(socket.try_clone()?);
        Ok(())
    }

    pub(super) fn cancel(&self) {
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
        if file.metadata()?.len() > FILE_LIMIT {
            return Err(invalid("This PDF is too large to preview."));
        }
        let (socket, remote) = UnixStream::pair()?;
        socket.set_read_timeout(Some(IO_TIMEOUT))?;
        socket.set_write_timeout(Some(IO_TIMEOUT))?;
        cancel.connect(&socket)?;
        let child = Command::new(std::env::current_exe()?)
            .arg(ARGUMENT)
            .stdin(file.try_clone()?)
            .stdout(OwnedFd::from(remote))
            .stderr(Stdio::null())
            .spawn()?;
        let mut worker = Self { socket, child };
        let unreadable = |_| invalid("This PDF could not be displayed.");
        let count = u32::from_le_bytes(read_bytes(&mut worker.socket).map_err(unreadable)?);
        if !(1..=MAX_PAGES).contains(&count) {
            return Err(invalid("This PDF could not be displayed."));
        }
        let mut bytes = vec![0; count as usize * 4];
        worker.socket.read_exact(&mut bytes).map_err(unreadable)?;
        let ratios = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Ok((worker, ratios))
    }

    pub(super) fn render(
        &mut self,
        index: usize,
        side: u16,
        cancel: &Cancellation,
    ) -> io::Result<RgbaImage> {
        cancel.connect(&self.socket)?;
        let mut request = [0; 6];
        request[..4].copy_from_slice(&(index as u32).to_le_bytes());
        request[4..].copy_from_slice(&side.to_le_bytes());
        self.socket.write_all(&request)?;
        let width = u16::from_le_bytes(read_bytes(&mut self.socket)?);
        let height = u16::from_le_bytes(read_bytes(&mut self.socket)?);
        if width == 0 || height == 0 || width > side || height > side {
            return Err(invalid("This PDF page could not be displayed."));
        }
        let mut pixels = vec![0; usize::from(width) * usize::from(height) * 4];
        self.socket.read_exact(&mut pixels)?;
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

fn read_pdf(file: File) -> io::Result<Pdf> {
    let length = file.metadata()?.len();
    if length > FILE_LIMIT {
        return Err(invalid("This PDF is too large to preview."));
    }
    let mut bytes = vec![0; length as usize];
    // Restarts share the open file description with the desktop and any earlier
    // renderer. Read positionally so they always start at the PDF header.
    file.read_exact_at(&mut bytes, 0)?;
    Pdf::new(bytes).map_err(|_| invalid("This PDF could not be displayed."))
}

fn aspect_ratio(width: f32, height: f32) -> f32 {
    if width.is_finite() && width > 0. && height.is_finite() && height > 0. {
        (height / width).clamp(0.05, 20.)
    } else {
        1.
    }
}

fn serve(file: File, mut socket: UnixStream) -> io::Result<()> {
    set_cap(Resource::As, WORKER_MEMORY)?;
    set_cap(Resource::Core, 0)?;
    let pdf = read_pdf(file)?;
    let pages = pdf.pages();
    if pages.is_empty() || pages.len() > MAX_PAGES as usize {
        return Err(invalid("This PDF could not be displayed."));
    }
    let mut header = Vec::with_capacity(4 + pages.len() * 4);
    header.extend((pages.len() as u32).to_le_bytes());
    for page in pages.iter() {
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
    }
}

pub(crate) fn run() {
    let result = (|| {
        let file = File::from(rustix::io::dup(io::stdin())?);
        let socket = UnixStream::from(rustix::io::dup(io::stdout())?);
        serve(file, socket)
    })();
    match result {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
        Err(_) => std::process::exit(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
