use super::read;

const GRID: &[u8] = include_bytes!("../fixtures/reader/grid-invoice.avif");
const ALPHA: &[u8] = include_bytes!("../fixtures/reader/grid-alpha.avif");

#[test]
fn tiled_avif_ocr_spans_tiles_and_respects_alpha() {
    for (bytes, expected) in [(GRID, "Quarterly invoice 4812"), (ALPHA, "Quarterly in")] {
        let report = read("picture", bytes, true);
        assert_eq!(report["outcome"], "read", "{report}");
        assert_eq!(report["passages"][0]["text"], expected, "{report}");
    }
}

fn offset(bytes: &[u8], field: &[u8; 4]) -> usize {
    bytes.windows(4).position(|chunk| chunk == field).unwrap() + 4
}

#[test]
fn tiled_avif_rejects_invalid_item_graphs_and_extents() {
    let links = offset(GRID, b"dimg");
    let descriptor = offset(GRID, b"mdat");
    let iloc = offset(GRID, b"iloc");
    for (offset, bytes) in [
        (links + 6, &[0, 2][..]),    // Repeat the first tile ID.
        (links + 4, &[0, 1]),        // A grid cannot reference itself.
        (links + 4, &[0, 99]),       // The target must exist.
        (links + 2, &[0, 5]),        // More targets than the reference box carries.
        (descriptor + 2, &[8]),      // More rows than input tiles.
        (descriptor + 4, &[255; 4]), // Dimensions above the source pixel limit.
        (iloc + 14, &[255; 4]),      // First extent is outside mdat.
    ] {
        let mut malformed = GRID.to_vec();
        malformed[offset..offset + bytes.len()].copy_from_slice(bytes);
        let report = read("picture", &malformed, true);
        assert_eq!(report["outcome"], "damaged", "offset {offset}: {report}");
    }
}
