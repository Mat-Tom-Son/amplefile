# Smart Search document and picture readers

The comparison uses linux-0.4.1 and Rust baseline `22f45fad`. It opens
synthetic fixtures under a disposable profile. The [reader dependency
record](dependencies.md) pins each downloaded crate. The [model manifest](../../../../resources/reader-models/manifest.json)
pins the weights. Run `python3 scripts/fetch-reader-models.py` to populate the
cache before building or testing. Cargo verifies the cache, and packages embed
the verified weights with their [licenses](../../../../resources/reader-models/NOTICE.md).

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
- `notes.doc` was saved by LibreOffice as Word 97 with one footnote and one
  endnote. The reference and Rust both recover both notes after the body.
- `talk.ppt` was saved by LibreOffice as PowerPoint 97 from a two-slide Flat
  XML presentation. Only the Current User and PowerPoint Document streams
  were copied to the small fixture. The full file and the compact file both
  exercise the active edit directory.
- Pages, Numbers and Keynote were generated with the release's
  `cupertino-files` `fromMarkdown(...).save()`. The fixtures retain the
  Index and Metadata ZIP members, recompressed with deflate.
- `legacy-ledger.numbers` uses the same Numbers text and numbers as
  `ledger.numbers`, with v4 cell records in legacy tile fields. The fixture
  stores cells in reverse physical order to check column ordering.
- `invoice.avif` is the existing synthetic invoice converted with FFmpeg's
  AV1 still-picture encoder for fixture generation.
- `sequence.avif` has two different frames. The second carries a different
  receipt number. Both readers recover the first frame's invoice text.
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

The binary Word reader keeps body text, field results, and referenced
footnotes and endnotes. PowerPoint keeps slide text and speaker notes.
Typography and styling can differ from the reference Markdown. The iWork
reader covers text, modern table values, the measured v4 Numbers cell
layouts, slide notes, chart labels and values, and text from earlier XML
archives and package folders. Revision rendering and unrecognized legacy cell layouts
still need coverage. The
AVIF reader uses the primary AV1 image and its optional alpha item for
both still-image and sequence brands, as the reference does.
For AVIF grids it decodes the ordered AV1 tiles, crops them to the grid
dimensions, and applies the optional alpha image before OCR. OCRS and
Tesseract can recognize different characters.

The two fixture donors come from the MIT-declared `reichenbach/iwork_mcp`
sample documents for Pages and Keynote and the MIT `masaccio/numbers-parser`
date-format sample for Numbers. [Upstream donor attribution](https://github.com/den-frie-vilje/cupertino-files/blob/v0.7.0/fixtures/ATTRIBUTION.md)

[Paired extracted text](paired-text.json)

### Earlier iWork and modern charts

The crafted XML fixtures cover Pages paragraphs, Numbers cell strings, and
Keynote presentation text, including normalized whitespace, inline children,
duplicate text, and APXL's external DTD declaration. The worker reads the
declared XML member. Smart Search opens a recognized package member without
following symlinks and keeps the package path as the result. The same XML
parser runs in the sandboxed helper for archive and package files.

The three chart fixtures carry an IWA drawable with category and series
names, numbers, a date, a duration, and a missing value. Pages and Keynote
append the chart text in document order. Numbers emits it under the owning
sheet. Tables and charts share the document's tabular cell limit. The
[paired output](readers2-iwork.json) compares the linux-0.4.1 converter with
the Rust worker. The package folder uses the same XML member bytes as the
corresponding ZIP comparison.

### AVIF grids

The crafted 2 × 2 grids use AV1 tiles encoded with FFmpeg 8.1.3 from
`invoice.png`. The 660 × 106 picture crops the right and bottom tile edges.
The alpha fixture carries a second grid that masks the right half. Its
descriptors are stored in `idat`, and one tile spans two extents. The
[pair](readers2-avif.json) records the OCR from the same bytes on both builds.
The crafted damage cases exercise repeated, cyclic and missing tile IDs,
a truncated reference list, oversized dimensions and an out-of-range extent.

The [window runs](readers2-window.json) used independent 1280 × 800 Xvfb
displays, disposable profiles, and private D-Bus sessions. The release
indexed all seven targeted archives and pictures. The native Best Matches
list returned all nineteen fixture queries, including the package folder.

The [first-index controls](readers2-first-index.json) compared
`424e4256` with the reader changes using dev builds, fresh folders and
alternating order. Seven cache-warm pairs measured a 0.97% lower median
for 1,000 Markdown files and a 0.29% higher median when the same folder
also held the existing PNG and XLS fixtures.


## First index

The [mixed-folder driver](first-index.rs) loads the seven fixtures and 1,000
unique Markdown files into fresh Connected Folders. It times the first
synchronous refresh with picture reading on and lexical ranking. Build the
driver with `rustc --edition=2024 -L dependency=target/debug/deps --extern amplefile_core=PATH_TO_RLIB`
against each matching core build. Use `-O` and the release rlib for optimized
builds. Set `AMPLEFILE_DOCUMENT_READER` to the absolute helper path and pass
the fixture folder and a fresh scratch folder. Each control set keeps the
1,000 generated Markdown files and uses either an empty fixture folder or
the existing invoice PNG and XLS samples. Runs were cache-warm on a shared
Fedora machine.

| Dev run | Median | Indexed files |
| --- | ---: | ---: |
| Historical base `22f45fad`, mixed | 4.026 s | 1,001 |
| Historical readers before optimization, mixed | 50.302 s | 1,007 |
| Repeat base, Markdown | 1.192 s | 1,000 |
| Final readers, Markdown | 1.370 s | 1,000 |
| Repeat base, Markdown + existing PNG and XLS | 1.611 s | 1,002 |
| Final readers, Markdown + existing PNG and XLS | 1.525 s | 1,002 |
| Repeat base, mixed | 1.276 s | 1,001 |
| Final readers, mixed | 5.795 s | 1,007 |

The first reader implementation spent most of its time in RTen. The original
dev AVIF trace attributed 2.39 s to detection and 11.03 s to recognition.
An invalid image that stopped after loading both models took 36 ms. The
reader still runs isolated. It loads graphs on demand and recognizes
unambiguous single-line print directly. A parallel inference trial
occasionally exited during label reading. The final reader keeps one
inference thread per process. Photos and complex layouts use the OCRS
text detector. The label reader
resamples from the source crop into its inference tensor and runs only when
primary OCR returns empty text.

| Optimized release run | Before | After |
| --- | ---: | ---: |
| Mixed folder, previous reader implementation | 4.792 s | 3.594 s |
| Markdown + existing PNG and XLS, baseline Tesseract helper | 0.674 s | 0.682 s |

The dev existing-format control finished 5.4% faster by median. The release
control uses the same optimized driver for both helpers and finished 1.3%
slower. The Markdown-only dev median paired change was +2.5%. The original
10,001-file benchmark is preserved. [Mixed-folder samples](first-index.json) · [Existing benchmark](../backend-polish/index-perf.json)

Direct per-file timings include reader startup and all applicable OCR passes.
They exclude the index database writes. The full mixed-folder timings above
include those writes.

| Sample | Dev | Release |
| --- | ---: | ---: |
| `letter.doc` | 9.6 ms | 3.3 ms |
| `talk.ppt` | 6.8 ms | 3.2 ms |
| `report.pages` | 17.5 ms | 4.0 ms |
| `ledger.numbers` | 18.1 ms | 4.1 ms |
| `brief.key` | 26.2 ms | 5.0 ms |
| `invoice.png` | 174.0 ms | 98.9 ms |
| `invoice.avif` | 179.9 ms | 100.7 ms |
| `placard.png` | 4336.2 ms | 2054.9 ms |
| `notes.doc` | 7.1 ms | 3.2 ms |
| `legacy-ledger.numbers` | 12.3 ms | 4.1 ms |
| `sequence.avif` | 159.6 ms | 106.4 ms |

A first window run caught an intermittent worker exit. The same PNG and
AVIF samples exited in four of 160 direct launches. Waiting for the
inference threads before applying seccomp produced 240 successful PNG and
AVIF launches, 12 successful release label launches, and a clean first
index in the window.

## Qualification

The original workspace qualification covered the harness protocol scenarios,
malformed reader fixtures, picture-reading preferences and fallback label
recall. The current core suite includes 23 document-reader process tests.
Use a disposable HOME, XDG folders and session bus with GVFS FUSE disabled.

```sh
python3 scripts/fetch-reader-models.py
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --no-fail-fast --workspace --locked --offline -j 2
python3 vendor/rav1d/check.py PATH_TO_RAV1D_1.1.0_CRATE
```

Run the [window driver](window.py) in a disposable X11 and D-Bus session
at 1280 × 800 with the fresh scratch folder and candidate binary folder
as its arguments. Set `GVFS_DISABLE_FUSE=1` and `GIO_USE_VFS=local`, as for
the workspace tests. On Fedora select Mesa lavapipe with
`VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json`. The native
window's results list found each fixture by a term from its contents.
[Window result](window.json)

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

## Safety review follow-up

The [crafted-file tests](../../../../crates/amplefile-core/tests/document_reader/crafted.rs)
cover shared iWork table and slide references, a document-wide table cell
limit, PowerPoint slide aliases and the text limit, and nested Word fields.
Six parser tests fail against the pre-review worker. The label retry test
fails against the pre-review index logic and verifies that the third
refresh leaves the two-attempt attention entry in place.

iWork uses the exact `.iwph` and `.iwpv2` protection marker names. The
window journey searches the body of a package with an ordinary attachment
named `encrypted-notes.txt`. [iWork format notes](https://github.com/den-frie-vilje/cupertino-files/blob/main/docs/FORMAT.md) · [Numbers package writer](https://github.com/masaccio/numbers-parser/blob/main/src/numbers_parser/iwork.py)

The AVIF test corrupts a media packet and injects an unwind at the Rust
decoder boundary to verify the Damaged result deterministically. The
vendored Rust adapter takes the native decode path inside that boundary.

The model tooling tests reject an oversized stream without a length header
and an unpinned crate under optimized Python. A cold fetch into a disposable
external XDG cache verified the four official assets. The package embeds
the exact verified bytes and the notices identify the PaddleOCR npm repackage.

```sh
python3 -O scripts/test-reader-models.py
python3 -O vendor/rav1d/check.py PATH_TO_RAV1D_1.1.0_CRATE
```
