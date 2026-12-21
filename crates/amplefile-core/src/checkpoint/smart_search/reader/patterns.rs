// OCR can read short words in barcodes and checkerboards. Ignore only an
// isolated two-tone pattern. A label or any other shape must reach the model.
pub(super) fn bare_pattern(pixels: &[u8], width: usize) -> bool {
    if width == 0 || pixels.is_empty() || !pixels.len().is_multiple_of(width) {
        return false;
    }
    let paper = pixels[0];
    let is_ink = |&p: &u8| p != paper;
    let Some(&ink) = pixels.iter().find(|&&p| p != paper) else {
        return false;
    };
    if pixels.iter().any(|&p| p != paper && p != ink) {
        return false;
    }
    let (mut left, mut right) = (width, 0);
    let (mut top, mut bottom) = (usize::MAX, 0);
    for (y, row) in pixels.chunks_exact(width).enumerate() {
        if let (Some(x), Some(end)) = (row.iter().position(is_ink), row.iter().rposition(is_ink)) {
            top = top.min(y);
            bottom = y + 1;
            left = left.min(x);
            right = right.max(end + 1);
        }
    }
    let row = |y: usize| &pixels[y * width + left..y * width + right];
    let first = row(top);
    if (top + 1..bottom).all(|y| row(y) == first) {
        return barcode(first.iter().copied(), paper);
    }
    if (top..bottom).all(|y| row(y).iter().all(|p| *p == row(y)[0])) {
        return barcode((top..bottom).map(|y| row(y)[0]), paper);
    }

    // A checkerboard has two alternating rows. Adjacent squares may
    // share a solid border, but a gap in both rows breaks the pattern.
    let mut other = None;
    let mut previous = None;
    let mut bands = 0;
    for y in top..bottom {
        let current = row(y);
        if current.iter().all(|p| *p == ink) {
            continue;
        }
        if previous == Some(current) {
            continue;
        }
        if current != first && *other.get_or_insert(current) != current {
            return false;
        }
        previous = Some(current);
        bands += 1;
    }
    let Some(second) = other else { return false };
    bands >= 6
        && first.windows(2).filter(|p| p[0] != p[1]).count() >= 5
        && first
            .iter()
            .zip(second)
            .all(|(&a, &b)| a == ink || b == ink)
}

// Require many bars of varying widths. Repeated identical characters
// like a line of capital I's can have uniform vertical strokes.
fn barcode(line: impl Iterator<Item = u8>, paper: u8) -> bool {
    let mut line = line.peekable();
    let (mut bars, mut narrow, mut wide) = (0, usize::MAX, 0);
    while let Some(pixel) = line.next() {
        let mut width = 1;
        while line.next_if_eq(&pixel).is_some() {
            width += 1;
        }
        if pixel != paper {
            bars += 1;
            narrow = narrow.min(width);
            wide = wide.max(width);
        }
    }
    bars >= 16 && wide.saturating_sub(narrow) >= 2
}
#[cfg(test)]
mod tests {
    use super::bare_pattern;

    #[test]
    fn a_real_mark_preserves_the_whole_image_for_ocr() {
        let mut image = vec![255; 160 * 80];
        for y in 0..20 {
            for i in 0..17 {
                let x = y * 160 + 2 + i * 9;
                image[x..x + 1 + i % 4].fill(0);
            }
        }
        assert!(bare_pattern(&image, 160));
        image[50 * 160 + 80] = 0;
        assert!(!bare_pattern(&image, 160));
        image[50 * 160 + 80] = 64;
        assert!(!bare_pattern(&image, 160));
    }

    #[test]
    fn identical_strokes_are_ambiguous() {
        let mut image = vec![255; 160 * 80];
        for y in 10..40 {
            for x in (4..140).step_by(7) {
                image[y * 160 + x] = 0;
            }
        }
        assert!(!bare_pattern(&image, 160));
        assert!(!bare_pattern(&[], 0));
        assert!(!bare_pattern(&[0; 256], 16));
    }
}
