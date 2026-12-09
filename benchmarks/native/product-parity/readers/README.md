# Smart Search document and picture readers

The comparison uses linux-0.4.1 and Rust baseline `22f45fad`. It opens
synthetic fixtures under a disposable profile. The [reader dependency
record](dependencies.md) pins each downloaded crate. The [model notices](../../../../resources/reader-models/NOTICE.md)
pin the unmodified weights embedded in the Rust reader and bundled with their
licenses.

## Release behavior

| Finding | Reader in linux-0.4.1 | Indexed material |
| --- | --- | --- |
| BE-DOM-079 | `@mdgate/doc` and `@mdgate/ppt` 0.6.26 | Word body and referenced footnotes and endnotes. PowerPoint slide text and speaker notes, using the active edit directory when readable. Both convert formatting to Markdown. |
| BE-DOM-080 | `cupertino-files` 0.7.0, then `@mdgate/{pages,numbers,keynote}` 0.6.26 | Modern iWork archives. Pages emits the body, header and footer, placed text, tables and charts. Numbers emits sheets and their tables and charts. Keynote emits slides, placeholders, shapes, notes, tables and charts. Earlier XML packages go through Mdgate. |
| BE-DOM-081 | `esearch-ocr` 8.5.2 and `paddle-ocr-onnx-models` 0.2.0 | After an empty picture OCR result on a picture at least 48 px along its longest side, a fresh disposable process detects regions and recognizes English lettering. There are no fixed object labels. |
| BE-DOM-095 | `@napi-rs/canvas` 1.0.9 and `tesseract-wasm` 0.11.0 with `@tesseract.js-data/eng` 1.0.0, English 4.0.0 best-int data | The ordinary picture OCR path also decodes AVIF. The same label fallback is available after an empty primary OCR result. |

The entry points are `src/local/index/document-formats.ts`,
`document-text.ts`, `picture-text.ts`, `picture-labels.ts`, and `reader.ts`.
`reader-contract.ts` pins reader version 5, a 60 s request deadline including
startup, a 30 s idle deadline, a 512 MiB JS heap, 1 GiB resident memory, and
16 Mi UTF-16 code units of converted text. `extract.ts` admits up to 32 MiB
of input per file for these formats. Its Markdown pass removes synthetic
line coordinates before recall. Picture decoding caps the source at
32 million pixels. The OCR canvas uses at most 2,048 px on the longest side
and 4 million pixels. The Paddle pass scales by at most 3× to at most
1,200 px on the longest side, uses at most 400,000 pixels per inference and
recognizes the first 96 detector regions. It accepts mean confidence ≥0.80 and
requires an ASCII letter/digit run of at least three or two runs of at least
two. If the first pass lacks a three-character run, it can rotate overlapping
624 px corner crops on pictures at least 120 px on both sides. Omitted regions
mark the read partial.

The release records `damaged` and `locked` immediately as unreadable, with
the file hash, reader version, and zero retry count. `timed-out` and
`reader-ended` first leave the row pending. A second fresh failure for the
same bytes makes it unreadable. Startup unavailability leaves the file
pending. The Rust helper preserves the 60 s wall deadline, applies the
existing 1 GiB address-space and 60 s CPU limits, and closes the primary
process before starting labels. Rust text transport retains its existing
16 MiB UTF-8 budget.

## Fixtures and comparison

- `letter.doc` was saved by LibreOffice as Word 97 with a heading and two
  paragraphs in Western European and Greek scripts.
- `talk.ppt` was saved by LibreOffice as PowerPoint 97 from a two-slide Flat
  XML presentation. Only the Current User and PowerPoint Document streams
  were copied to the small fixture. The full file and the compact file both
  exercise the active edit directory.
- Pages, Numbers and Keynote were generated with the release's
  `cupertino-files` `fromMarkdown(...).save()`. The fixtures retain the
  Index and Metadata ZIP members, recompressed with deflate.
- `invoice.avif` is the existing synthetic invoice converted with FFmpeg's
  AV1 still-picture encoder for fixture generation.
- `placard.png` uses the synthetic word CARNELIAN in 19 px Carlito Bold
  turned 50° on a muted 420 × 370 canvas. The primary pass of both readers
  returned empty text. The label pass of each returned CARNELIAN.

For the release, run the tag's `readDocument` and `pictureText` under Node 24
in a disposable folder with the tag's locked modules. Copy the five reader
modules and `src/local/image-header.ts` there, giving them `.mts` extensions
and adjusting their relative imports. Pass the fixture bytes and the reader
format. Pass `picture` for AVIF and `keynote` for `.key`. Pass `true` to
`pictureText` for labels. For Rust, pass the same bytes on stdin to
`amplefile-document-reader FORMAT text`, using `pictures` for primary OCR.
The core's `document_reader` process tests cover recall, reader isolation,
damaged and locked files, and truncated and corrupted fixtures.

Markdown typography and character-for-character recognition can differ.
The binary Word reader keeps main-story text and field results. It leaves
out note stories and Word styles. The PowerPoint reader keeps slide and note
text and does not reproduce rich formatting. The iWork reader extracts
text, modern table values and slide notes. Complete Apple style, chart,
legacy table and revision rendering still require coverage. The AVIF reader
handles a single primary AV1 image and its optional alpha item. AVIF grids
and sequences still require support. A two-frame `avis` file encoded from
the invoice fixture returned `Quarterly invoice 4812` in linux-0.4.1 and
`damaged` in Rust. OCRS supplies the primary
Rust OCR implementation, so its output can differ from Tesseract even when
both recover the same words.

The two fixture donors come from the MIT-declared `reichenbach/iwork_mcp`
sample documents for Pages and Keynote and the MIT `masaccio/numbers-parser`
date-format sample for Numbers. [Upstream donor attribution](https://github.com/den-frie-vilje/cupertino-files/blob/v0.7.0/fixtures/ATTRIBUTION.md)

[Paired extracted text](paired-text.json)

## First index

The [mixed-folder driver](first-index.rs) loads the seven fixtures and 1,000
unique Markdown files into fresh Connected Folders. It times the first
synchronous refresh with picture reading on and lexical ranking. Build the
driver with `rustc --edition=2024 -L dependency=target/debug/deps --extern amplefile_core=PATH_TO_RLIB`
against each matching core build. Run it with `AMPLEFILE_DOCUMENT_READER`
pointing to that build's helper and pass the fixture folder and a fresh
scratch folder. The baseline uses the prior dev build and its local
Tesseract data. The candidate uses the dev build with optimized RTen kernels.
Runs were cache-warm on a shared Fedora machine.

| Build | Median of 3 | Indexed files | Attention |
| --- | ---: | ---: | ---: |
| `22f45fad` | 4.026 s | 1,001 | 6 |
| Rust readers | 50.302 s | 1,007 | 0 |

The new work includes AVIF OCR and the extra process for the sparse label.
The numbers measure the first-index cost of the added coverage in a dev build.
The existing 10,001-file benchmark and its historical samples are unchanged.
[Mixed-folder samples](first-index.json) · [Existing benchmark](../backend-polish/index-perf.json)

## Qualification

The full workspace suite ran with the document-reader feature enabled,
including 34 harness protocol scenarios. The eight document-reader tests
passed, including the malformed fixture sweep, picture-reading preference
changes, and recall of the fallback label. The tests used a disposable HOME,
XDG folders, and session bus with GVFS FUSE disabled.

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --features amplefile-core/document-reader --locked --offline -j 2
cargo clippy --workspace --all-targets --features amplefile-core/document-reader --locked --offline -j 2 -- -D warnings
cargo test --no-fail-fast --workspace --features amplefile-core/document-reader --locked --offline -j 2
python3 vendor/rav1d/check.py PATH_TO_RAV1D_1.1.0_CRATE
```

Run the [window driver](window.py) in a disposable X11 and D-Bus session
at 1280 × 800 with the fresh scratch folder and candidate binary folder
as its arguments. Set `GVFS_DISABLE_FUSE=1` and `GIO_USE_VFS=local`, as for
the workspace tests. The native window's results list found each fixture by
a term from its contents. [Window result](window.json)

The Linux package verifier extracted the local RPM to disposable storage,
validated the installed file set and matched every payload digest to the
bundle manifest. Before packaging, the four pinned ONNX files were located
byte-for-byte inside the helper executable. The document reader notice in
the package includes all three license texts. The private RPM used zstd
level 3 via the disposable RPM home to shorten compression.
[Package verification](package.json)

```sh
python3 packaging/native/verify-linux.py "$bundle" "$artifact" --scratch target/readers/package-inspection
```
