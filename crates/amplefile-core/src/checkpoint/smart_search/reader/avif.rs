//! Read the primary AVIF image into luma for OCR. The decoder is linked as
//! Rust with its assembly feature disabled.
use super::{
    avif_grid::{self, Grid, Image},
    contract::Outcome,
};
use image::{GrayImage, Luma};
use rav1d::{include::dav1d::picture::Dav1dPicture, src::lib::dav1d_picture_unref};
use std::{panic::RefUnwindSafe, ptr::NonNull};

pub const PIXELS: u32 = 32_000_000;

#[derive(Default)]
struct Picture(Dav1dPicture);
impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: this slot owns any decoder references written by get_picture.
        unsafe { dav1d_picture_unref(Some(NonNull::from(&mut self.0))) }
    }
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

fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..)?.first_chunk().copied()?,
    ))
}

pub(super) fn take_box<'a>(bytes: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    let kind = bytes.get(4..8)?;
    let (length, header) = match word(bytes, 0)? {
        0 => (bytes.len(), 8),
        1 => {
            let wide = u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?);
            (usize::try_from(wide).ok()?, 16)
        }
        n => (n as usize, 8),
    };
    let (payload, next) = bytes.split_at_checked(length)?;
    *bytes = next;
    Some((kind, payload.get(header..)?))
}

fn primary(mut stream: impl std::io::Read) -> Option<avif_parse::AvifData> {
    // avif-parse 2.1.0 asserts on some inconsistent nested box lengths.
    // A broken container gets the same reader outcome as a parse error.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        avif_parse::read_avif(&mut stream)
    }))
    .ok()?
    .ok()
}

pub fn read(bytes: &[u8]) -> Result<GrayImage, Outcome> {
    read_with_decoder(bytes, rav1d::single_frame::decode)
}

fn read_with_decoder(
    bytes: &[u8],
    decode: impl Fn(&[u8], u32) -> Option<Dav1dPicture> + RefUnwindSafe,
) -> Result<GrayImage, Outcome> {
    use std::io::Read;
    let frame = |obus: &[u8], limit: u32, alpha: bool| {
        let picture = std::panic::catch_unwind(|| decode(obus, limit))
            .ok()
            .flatten()
            .map(Picture)
            .ok_or(Outcome::Damaged)?;
        luma(&picture, alpha)
    };
    let mut boxes = bytes;
    let (b"ftyp", brands) = take_box(&mut boxes).ok_or(Outcome::Damaged)? else {
        return Err(Outcome::Damaged);
    };
    let brand_offset = bytes.len() - boxes.len() - brands.len();
    let major = brands.first_chunk::<4>().ok_or(Outcome::Damaged)?;
    if !matches!(major, b"avif" | b"avis")
        && !brands.get(8..).is_some_and(|compatible| {
            compatible
                .as_chunks::<4>()
                .0
                .iter()
                .any(|brand| matches!(brand, b"avif" | b"avis"))
        })
    {
        return Err(Outcome::Damaged);
    }

    // Color and alpha share a work limit that counts decoded tile padding.
    let mut work = 2 * PIXELS;
    if let Some(sources) = avif_grid::read(bytes, boxes)? {
        let mut gray = compose(sources.color, false, &frame, &mut work)?;
        if let Some(alpha) = sources.alpha {
            let alpha = match alpha {
                Image::Grid(grid) => {
                    if (grid.width, grid.height) != gray.dimensions() {
                        return Err(Outcome::Damaged);
                    }
                    compose(grid, true, &frame, &mut work)?
                }
                Image::Frame(packet) if work > 0 => frame(&packet, work.min(PIXELS), true)?,
                Image::Frame(_) => return Err(Outcome::TooLarge),
            };
            apply_alpha(&mut gray, &alpha, sources.premultiplied)?;
        }
        return Ok(gray);
    }
    let data = if major == b"avif" {
        primary(bytes)
    } else {
        // The reference loader uses the primary image item even on a
        // sequence. Expose its AVIF brand to the still-image demuxer.
        primary(
            bytes[..brand_offset]
                .chain(b"avif".as_slice())
                .chain(&bytes[brand_offset + 4..]),
        )
    }
    .ok_or(Outcome::Damaged)?;
    let mut gray = frame(&data.primary_item, PIXELS, false)?;
    if let Some(alpha) = data.alpha_item {
        apply_alpha(
            &mut gray,
            &frame(&alpha, PIXELS, true)?,
            data.premultiplied_alpha,
        )?;
    }
    Ok(gray)
}

fn compose(
    grid: Grid<'_>,
    alpha: bool,
    frame: &impl Fn(&[u8], u32, bool) -> Result<GrayImage, Outcome>,
    work: &mut u32,
) -> Result<GrayImage, Outcome> {
    let mut packets = grid.tiles.into_iter();
    let first = packets.next().ok_or(Outcome::Damaged)?;
    let count = grid.rows * grid.columns;
    let per_tile = (*work / count).min(PIXELS);
    if per_tile == 0 {
        return Err(Outcome::TooLarge);
    }
    let first = frame(&first, per_tile, alpha)?;
    let (width, height) = first.dimensions();
    if grid.width.div_ceil(width) != grid.columns || grid.height.div_ceil(height) != grid.rows {
        return Err(Outcome::Damaged);
    }
    let area = width * height;
    if area > per_tile {
        return Err(Outcome::TooLarge);
    }
    *work -= area * count;
    let mut output = GrayImage::new(grid.width, grid.height);
    copy_tile(&mut output, &first, 0, 0);
    for (i, packet) in (1..).zip(packets) {
        let tile = frame(&packet, area, alpha)?;
        if tile.dimensions() != (width, height) {
            return Err(Outcome::Damaged);
        }
        copy_tile(
            &mut output,
            &tile,
            (i % grid.columns) * width,
            (i / grid.columns) * height,
        );
    }
    Ok(output)
}

fn copy_tile(output: &mut GrayImage, tile: &GrayImage, x: u32, y: u32) {
    let width = (output.width() - x).min(tile.width()) as usize;
    let input_stride = tile.width() as usize;
    let output_stride = output.width() as usize;
    let height = (output.height() - y).min(tile.height()) as usize;
    let rows = output
        .as_mut()
        .chunks_exact_mut(output_stride)
        .skip(y as usize);
    for (src, dst) in tile
        .as_raw()
        .chunks_exact(input_stride)
        .zip(rows)
        .take(height)
    {
        dst[x as usize..x as usize + width].copy_from_slice(&src[..width]);
    }
}

fn apply_alpha(
    gray: &mut GrayImage,
    alpha: &GrayImage,
    premultiplied: bool,
) -> Result<(), Outcome> {
    if alpha.dimensions() != gray.dimensions() {
        return Err(Outcome::Damaged);
    }
    for (Luma([pixel]), Luma([alpha])) in gray.pixels_mut().zip(alpha.pixels()) {
        let alpha = u32::from(*alpha);
        let foreground = if premultiplied {
            u32::from(*pixel) * 255
        } else {
            u32::from(*pixel) * alpha
        };
        *pixel = ((foreground + (255 - alpha) * 255) / 255).min(255) as u8;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn damaged_avif_contains_decoder_unwinds() {
        let original = include_bytes!("../../../../tests/fixtures/reader/invoice.avif");
        let mut boxes = original.as_slice();
        let mut damaged = original.to_vec();
        while let Some((name, payload)) = take_box(&mut boxes) {
            if name == b"mdat" {
                let end = original.len() - boxes.len();
                damaged[end - payload.len()..end].fill(0);
                break;
            }
        }
        assert!(matches!(read(&damaged), Err(Outcome::Damaged)));

        // Inject an unwind after demuxing the malformed packet. This checks
        // the recovery boundary independently of any particular decoder bug.
        let entered = AtomicBool::new(false);
        let result = read_with_decoder(&damaged, |_, _| {
            entered.store(true, Ordering::Relaxed);
            panic!("injected decoder unwind");
        });
        assert!(entered.load(Ordering::Relaxed));
        assert!(matches!(result, Err(Outcome::Damaged)));
    }
}
