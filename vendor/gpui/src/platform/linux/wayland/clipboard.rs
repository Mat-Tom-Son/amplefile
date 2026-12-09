// Modified by AmpleFile. See PATCHES.md.
use std::{
    fs::File,
    io::{self, ErrorKind, Write},
    os::fd::{AsRawFd, BorrowedFd, OwnedFd},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use calloop::{LoopHandle, PostAction};
use filedescriptor::Pipe;
use strum::IntoEnumIterator;
use wayland_client::{
    Connection,
    protocol::{wl_data_offer::WlDataOffer, wl_data_source::WlDataSource},
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1;

use crate::{
    ClipboardEntry, ClipboardFormat, ClipboardFormatReader, ClipboardItem, ClipboardSelection,
    Image, ImageFormat, WaylandClientStatePtr, hash, platform::linux::platform::read_fd,
};

/// Text mime types that we'll offer to other programs.
pub(crate) const TEXT_MIME_TYPES: [&str; 3] =
    ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
pub(crate) const FILE_LIST_MIME_TYPE: &str = "text/uri-list";

/// Text mime types that we'll accept from other programs.
pub(crate) const ALLOWED_TEXT_MIME_TYPES: [&str; 2] = ["text/plain;charset=utf-8", "UTF8_STRING"];

pub(crate) struct Clipboard {
    connection: Connection,
    loop_handle: LoopHandle<'static, WaylandClientStatePtr>,
    self_mime: String,

    // Internal clipboard
    contents: Option<ClipboardItem>,
    formats: Option<FormatSelection>,
    format_writes: Arc<smol::lock::Semaphore>,
    primary_contents: Option<ClipboardItem>,

    // External clipboard
    cached_read: Option<ClipboardItem>,
    current_offer: Option<DataOffer<WlDataOffer>>,
    generation: Arc<AtomicU64>,
    cached_primary_read: Option<ClipboardItem>,
    current_primary_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>,
}

pub(super) struct FormatSelection {
    pub source: WlDataSource,
    pub formats: Arc<Vec<ClipboardFormat>>,
    pub owner: Option<String>,
}

pub(crate) trait ReceiveData {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>);
}

impl ReceiveData for WlDataOffer {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

impl ReceiveData for ZwpPrimarySelectionOfferV1 {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

#[derive(Clone, Debug)]
/// Wrapper for `WlDataOffer` and `ZwpPrimarySelectionOfferV1`, used to help track mime types.
pub(crate) struct DataOffer<T: ReceiveData> {
    pub inner: T,
    mime_types: Vec<String>,
}

impl<T: ReceiveData> DataOffer<T> {
    pub fn new(offer: T) -> Self {
        Self {
            inner: offer,
            mime_types: Vec::new(),
        }
    }

    pub fn add_mime_type(&mut self, mime_type: String) {
        self.mime_types.push(mime_type)
    }

    pub(super) fn has_mime_type(&self, mime_type: &str) -> bool {
        self.mime_types.iter().any(|t| t == mime_type)
    }

    fn read_bytes(&self, connection: &Connection, mime_type: &str) -> Option<Vec<u8>> {
        let pipe = Pipe::new().unwrap();
        self.inner.receive_data(mime_type.to_string(), unsafe {
            BorrowedFd::borrow_raw(pipe.write.as_raw_fd())
        });
        let fd = pipe.read;
        drop(pipe.write);

        connection.flush().unwrap();

        match unsafe { read_fd(fd) } {
            Ok(bytes) => Some(bytes),
            Err(err) => {
                log::error!("error reading clipboard pipe: {err:?}");
                None
            }
        }
    }

    fn read_text(&self, connection: &Connection) -> Option<ClipboardItem> {
        let mime_type = self.mime_types.iter().find(|&mime_type| {
            ALLOWED_TEXT_MIME_TYPES
                .iter()
                .any(|&allowed| allowed == mime_type)
        })?;
        let bytes = self.read_bytes(connection, mime_type)?;
        let text_content = match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(e) => {
                log::error!("Failed to convert clipboard content to UTF-8: {}", e);
                return None;
            }
        };

        // Normalize the text to unix line endings, otherwise
        // copying from eg: firefox inserts a lot of blank
        // lines, and that is super annoying.
        let result = text_content.replace("\r\n", "\n");
        Some(ClipboardItem::new_string(result))
    }

    fn read_image(&self, connection: &Connection) -> Option<ClipboardItem> {
        for format in ImageFormat::iter() {
            let mime_type = format.mime_type();
            if !self.has_mime_type(mime_type) {
                continue;
            }

            if let Some(bytes) = self.read_bytes(connection, mime_type) {
                let id = hash(&bytes);
                return Some(ClipboardItem {
                    entries: vec![ClipboardEntry::Image(Image { format, bytes, id })],
                });
            }
        }
        None
    }
}

impl Clipboard {
    pub fn new(
        connection: Connection,
        loop_handle: LoopHandle<'static, WaylandClientStatePtr>,
    ) -> Self {
        Self {
            connection,
            loop_handle,
            self_mime: format!("pid/{}", std::process::id()),

            contents: None,
            formats: None,
            format_writes: Arc::new(smol::lock::Semaphore::new(16)),
            primary_contents: None,

            cached_read: None,
            current_offer: None,
            generation: Arc::new(AtomicU64::new(0)),
            cached_primary_read: None,
            current_primary_offer: None,
        }
    }

    pub fn set(&mut self, item: ClipboardItem) {
        self.contents = Some(item);
        self.formats = None;
        self.generation.fetch_add(1, Ordering::Release);
    }

    pub fn set_formats(&mut self, selection: FormatSelection) {
        self.contents = None;
        self.formats = Some(selection);
        self.generation.fetch_add(1, Ordering::Release);
    }

    pub fn cancel_formats(&mut self, source: &WlDataSource) {
        if self
            .formats
            .as_ref()
            .is_some_and(|item| &item.source == source)
        {
            self.formats = None;
            self.generation.fetch_add(1, Ordering::Release);
        }
    }

    pub fn matches(&self, selection: ClipboardSelection<'_>) -> bool {
        match selection {
            ClipboardSelection::Owner(token) => {
                self.formats.as_ref().and_then(|item| item.owner.as_deref()) == Some(token)
                    && self
                        .current_offer
                        .as_ref()
                        .is_some_and(|offer| offer.has_mime_type(&self.self_mime))
            }
            ClipboardSelection::Generation(generation) => {
                self.generation.load(Ordering::Acquire) == generation
            }
        }
    }

    pub fn clear_formats(&mut self) {
        self.formats = None;
        self.contents = None;
        self.set_offer(None);
    }

    pub fn format_write_slot(&self) -> Option<smol::lock::SemaphoreGuardArc> {
        self.format_writes.try_acquire_arc()
    }

    pub fn reader(&self, byte_limit: usize, timeout: Duration) -> ClipboardFormatReader {
        let current = self.generation.clone();
        let generation = current.load(Ordering::Acquire);
        let connection = self.connection.clone();
        let offer = self.current_offer.clone();
        let local = offer
            .as_ref()
            .filter(|offer| offer.has_mime_type(&self.self_mime))
            .and_then(|_| self.formats.as_ref().map(|item| item.formats.clone()));
        let deadline = Instant::now() + timeout;
        let unchanged = move || {
            if current.load(Ordering::Acquire) != generation {
                return Err(io::Error::other(
                    "The clipboard changed while reading files.",
                ));
            }
            Ok(())
        };
        ClipboardFormatReader {
            generation,
            read: Box::new(move |mime| {
                unchanged()?;
                if let Some(formats) = &local {
                    return formats
                        .iter()
                        .find(|(name, _)| *name == mime)
                        .map(|(_, bytes)| {
                            check_offer_size(bytes.len(), byte_limit)?;
                            Ok(bytes.to_vec())
                        })
                        .transpose();
                }
                let Some(offer) = offer.as_ref().filter(|offer| offer.has_mime_type(mime)) else {
                    return Ok(None);
                };
                let (pipe, writer) = io::pipe()?;
                offer
                    .inner
                    .receive(mime.into(), std::os::fd::AsFd::as_fd(&writer));
                drop(writer);
                connection.flush().map_err(io::Error::other)?;
                let bytes = smol::block_on(read_offer(
                    pipe.into(),
                    byte_limit,
                    deadline.saturating_duration_since(Instant::now()),
                ))?;
                unchanged()?;
                Ok(Some(bytes))
            }),
        }
    }

    pub fn set_primary(&mut self, item: ClipboardItem) {
        self.primary_contents = Some(item);
    }

    pub fn set_offer(&mut self, data_offer: Option<DataOffer<WlDataOffer>>) {
        self.cached_read = None;
        self.current_offer = data_offer;
        self.generation.fetch_add(1, Ordering::Release);
    }

    pub fn set_primary_offer(&mut self, data_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>) {
        self.cached_primary_read = None;
        self.current_primary_offer = data_offer;
    }

    pub fn self_mime(&self) -> String {
        self.self_mime.clone()
    }

    pub fn send(&self, _mime_type: String, fd: OwnedFd) {
        if let Some(text) = self.contents.as_ref().and_then(|contents| contents.text()) {
            self.send_internal(fd, text.as_bytes().to_owned());
        }
    }

    pub fn send_primary(&self, _mime_type: String, fd: OwnedFd) {
        if let Some(text) = self
            .primary_contents
            .as_ref()
            .and_then(|contents| contents.text())
        {
            self.send_internal(fd, text.as_bytes().to_owned());
        }
    }

    pub fn read(&mut self) -> Option<ClipboardItem> {
        let offer = self.current_offer.as_ref()?;
        if let Some(cached) = self.cached_read.clone() {
            return Some(cached);
        }

        if offer.has_mime_type(&self.self_mime) {
            return if let Some(selection) = &self.formats {
                let bytes_for = |mime| {
                    selection
                        .formats
                        .iter()
                        .find(|(name, _)| *name == mime)
                        .map(|(_, bytes)| bytes.as_ref())
                };
                TEXT_MIME_TYPES
                    .iter()
                    .find_map(|mime| std::str::from_utf8(bytes_for(*mime)?).ok())
                    .map(|text| ClipboardItem::new_string(text.to_owned()))
                    .or_else(|| {
                        ImageFormat::iter().find_map(|format| {
                            let bytes = bytes_for(format.mime_type())?;
                            Some(ClipboardItem::new_image(&Image::from_bytes(
                                format,
                                bytes.to_vec(),
                            )))
                        })
                    })
            } else {
                self.contents.clone()
            };
        }

        let item = offer
            .read_text(&self.connection)
            .or_else(|| offer.read_image(&self.connection))?;

        self.cached_read = Some(item.clone());
        Some(item)
    }

    pub fn read_primary(&mut self) -> Option<ClipboardItem> {
        let offer = self.current_primary_offer.as_ref()?;
        if let Some(cached) = self.cached_primary_read.clone() {
            return Some(cached);
        }

        if offer.has_mime_type(&self.self_mime) {
            return self.primary_contents.clone();
        }

        let item = offer
            .read_text(&self.connection)
            .or_else(|| offer.read_image(&self.connection))?;

        self.cached_primary_read = Some(item.clone());
        Some(item)
    }

    fn send_internal(&self, fd: OwnedFd, bytes: Vec<u8>) {
        let mut written = 0;
        self.loop_handle
            .insert_source(
                calloop::generic::Generic::new(
                    File::from(fd),
                    calloop::Interest::WRITE,
                    calloop::Mode::Level,
                ),
                move |_, file, _| {
                    let mut file = unsafe { file.get_mut() };
                    loop {
                        match file.write(&bytes[written..]) {
                            Ok(n) if written + n == bytes.len() => {
                                written += n;
                                break Ok(PostAction::Remove);
                            }
                            Ok(n) => written += n,
                            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                                break Ok(PostAction::Continue);
                            }
                            Err(_) => break Ok(PostAction::Remove),
                        }
                    }
                },
            )
            .unwrap();
    }
}

fn check_offer_size(size: usize, limit: usize) -> io::Result<()> {
    if size > limit {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Wayland data exceeded its size limit.",
        ));
    }
    Ok(())
}

pub(super) async fn read_offer(
    fd: OwnedFd,
    limit: usize,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    use futures::{AsyncReadExt as _, future, pin_mut};

    let stream = smol::Async::new(File::from(fd))?;
    let mut bytes = Vec::new();
    let mut reader = stream.take((limit as u64).saturating_add(1));
    let read = reader.read_to_end(&mut bytes);
    let timeout = smol::Timer::after(timeout);
    pin_mut!(read, timeout);
    match future::select(read, timeout).await {
        future::Either::Left((result, _)) => check_offer_size(result?, limit)?,
        future::Either::Right(_) => {
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                "Wayland data read timed out.",
            ));
        }
    }
    Ok(bytes)
}
