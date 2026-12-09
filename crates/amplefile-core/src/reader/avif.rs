//! Read the primary AVIF image into luma for OCR. The decoder is linked as
//! Rust with its assembly feature disabled.
use super::contract::Outcome;
use image::{GrayImage, Luma};
use rav1d::{
    include::dav1d::{
        data::Dav1dData,
        dav1d::{Dav1dContext, Dav1dSettings},
        picture::Dav1dPicture,
    },
    src::lib::{
        dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings,
        dav1d_get_picture, dav1d_open, dav1d_picture_unref, dav1d_send_data,
    },
};
use std::{mem::MaybeUninit, ptr::NonNull};

pub const PIXELS: u32 = 32_000_000;

struct Decoder(Option<Dav1dContext>);
impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: this is the context slot initialized by dav1d_open.
        unsafe { dav1d_close(Some(NonNull::from(&mut self.0))) }
    }
}

#[derive(Default)]
struct Picture(Dav1dPicture);
impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: this slot owns any decoder references written by get_picture.
        unsafe { dav1d_picture_unref(Some(NonNull::from(&mut self.0))) }
    }
}

fn frame(obus: &[u8]) -> Result<Picture, Outcome> {
    let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
    let mut decoder = Decoder(None);
    let mut packet = Dav1dData::default();
    let mut picture = Picture::default();
    // SAFETY: all slots point to live, aligned storage. The packet allocation
    // is exactly obus.len() bytes. rav1d consumes or updates the packet and
    // data_unref releases any remainder. Decoder and Picture own their slots.
    unsafe {
        dav1d_default_settings(NonNull::from(&mut settings).cast());
        let mut settings = settings.assume_init();
        settings.n_threads = 1;
        settings.max_frame_delay = 1;
        settings.frame_size_limit = PIXELS;
        settings.apply_grain = 0;
        settings.logger = rav1d::include::dav1d::dav1d::Dav1dLogger::new(None, None);
        if dav1d_open(
            Some(NonNull::from(&mut decoder.0)),
            Some(NonNull::from(&mut settings)),
        )
        .0 != 0
        {
            return Err(Outcome::Damaged);
        }
        let raw = dav1d_data_create(Some(NonNull::from(&mut packet)), obus.len());
        if raw.is_null() {
            return Err(Outcome::Damaged);
        }
        raw.copy_from_nonoverlapping(obus.as_ptr(), obus.len());
        let sent = dav1d_send_data(decoder.0, Some(NonNull::from(&mut packet)));
        dav1d_data_unref(Some(NonNull::from(&mut packet)));
        if sent.0 != 0 || dav1d_get_picture(decoder.0, Some(NonNull::from(&mut picture.0))).0 != 0 {
            return Err(Outcome::Damaged);
        }
    }
    Ok(picture)
}

fn luma(frame: &Picture, alpha: bool) -> Result<GrayImage, Outcome> {
    let pic = &frame.0;
    let width = u32::try_from(pic.p.w).map_err(|_| Outcome::Damaged)?;
    let height = u32::try_from(pic.p.h).map_err(|_| Outcome::Damaged)?;
    let pixels = width
        .checked_mul(height)
        .filter(|&n| n != 0 && n <= PIXELS)
        .ok_or(Outcome::Damaged)?;
    let depth = pic.p.bpc;
    let stride = usize::try_from(pic.stride[0]).map_err(|_| Outcome::Damaged)?;
    let plane = pic.data[0].ok_or(Outcome::Damaged)?.cast::<u8>();
    let bytes_per_sample = match depth {
        8 => 1,
        10 | 12 => 2,
        _ => return Err(Outcome::Damaged),
    };
    let row_bytes = width as usize * bytes_per_sample;
    if stride < row_bytes {
        return Err(Outcome::Damaged);
    }
    // SAFETY: the header and rows are owned by the live picture. rav1d
    // supplies at least height rows of stride bytes, with width luma samples.
    let full_range =
        alpha || unsafe { pic.seq_hdr.ok_or(Outcome::Damaged)?.as_ref() }.color_range != 0;
    let mut gray = Vec::with_capacity(pixels as usize);
    for y in 0..height as usize {
        // SAFETY: y is an in-range luma row and row_bytes is bounded by stride.
        let row = unsafe { std::slice::from_raw_parts(plane.as_ptr().add(y * stride), row_bytes) };
        if full_range && depth == 8 {
            gray.extend_from_slice(row);
        } else {
            for sample in row.chunks_exact(bytes_per_sample) {
                let value = if depth == 8 {
                    u32::from(sample[0])
                } else {
                    u32::from(u16::from_ne_bytes([sample[0], sample[1]]))
                };
                let (black, range) = if full_range {
                    (0, (1 << depth) - 1)
                } else {
                    (16 << (depth - 8), 219 << (depth - 8))
                };
                gray.push((value.saturating_sub(black).min(range) * 255 / range) as u8);
            }
        }
    }
    GrayImage::from_raw(width, height, gray).ok_or(Outcome::Damaged)
}

fn complete_boxes(mut bytes: &[u8]) -> Option<()> {
    while !bytes.is_empty() {
        let length = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
        bytes.get(..8)?;
        let (length, header) = match length {
            0 => (bytes.len(), 8),
            1 => {
                let wide = u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?);
                (usize::try_from(wide).ok()?, 16)
            }
            n => (n as usize, 8),
        };
        if length < header {
            return None;
        }
        bytes = bytes.get(length..)?;
    }
    Some(())
}

pub fn read(mut bytes: &[u8]) -> Result<GrayImage, Outcome> {
    complete_boxes(bytes).ok_or(Outcome::Damaged)?;
    // avif-parse 2.1.0 asserts on some inconsistent nested box lengths.
    // A broken container gets the same reader outcome as a parse error.
    let data = std::panic::catch_unwind(move || avif_parse::read_avif(&mut bytes))
        .ok()
        .and_then(Result::ok)
        .ok_or(Outcome::Damaged)?;
    let mut gray = luma(&frame(&data.primary_item)?, false)?;
    if let Some(alpha) = data.alpha_item {
        let alpha = luma(&frame(&alpha)?, true)?;
        if alpha.dimensions() != gray.dimensions() {
            return Err(Outcome::Damaged);
        }
        for (Luma([pixel]), Luma([alpha])) in gray.pixels_mut().zip(alpha.pixels()) {
            let alpha = u32::from(*alpha);
            let foreground = if data.premultiplied_alpha {
                u32::from(*pixel) * 255
            } else {
                u32::from(*pixel) * alpha
            };
            *pixel = ((foreground + (255 - alpha) * 255) / 255).min(255) as u8;
        }
    }
    Ok(gray)
}
