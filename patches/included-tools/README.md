# Reviewed dependency patches

The manifest pins each patched package's upstream version, source, license, every input/output file digest, and the patch digest. `scripts/prepare-included-tools.mjs` refuses mixed or unknown source states and verifies the result. These are narrow runtime and build-tool corrections; Computer Control is AmpleFile's own code (`src/local/computer-control/`, `native/computer-control/`), not a patched package.

## Document dependency review

ExcelJS and PptxGenJS are development dependencies: tests use them to write
real workbooks and presentations. Neither ships in the app, so the image-size
patch below is applied at install and is not part of the packaged checks.

ExcelJS 4.4.0 uses only the CommonJS `uuid.v4()` API in its extended conditional
formatting writer. The narrowly scoped `exceljs → uuid@11.1.1` override retains
that API and fixes the [buffer-bounds advisory](https://github.com/advisories/GHSA-w5hq-g745-h8pq).

PptxGenJS 4.0.1 depends on image-size 1.2.1. As of 2026-09-12, neither the
legacy 1.2.1 nor latest 2.0.2 release fixes
[GHSA-w3rx-r6r6-pgpr (ICNS)](https://github.com/advisories/GHSA-w3rx-r6r6-pgpr) or
[GHSA-5p2g-fcmc-qvqq (JXL/HEIF)](https://github.com/advisories/GHSA-5p2g-fcmc-qvqq).
The manifest's `image-size-1.2.1.patch` fixes the installed CommonJS parsers:
ICNS file and entry headers must be complete; each entry advances at least
eight bytes within the declared file length. Shared JXL/HEIF box traversal
requires a complete eight-byte header and an explicit size between eight bytes
and the remaining input length. Matching boxes obey that bound too, closing
the partial-JXL zero-size loop. Unsupported zero/extended-size boxes reject
rather than claiming a parsed size. Bounded ICNS header-only file probing is
preserved; this remains dimension detection, not full image validation.

Upstream image-size 2.0.3 and later fix both advisories, but PptxGenJS 4.0.1
still requires `^1.2.1`, so the reviewed patch stays. `npm audit` matches by
version and still lists image-size and pptxgenjs as high; the installed parsers
are the patched ones above.

The source patch replaces the former worker-only format disabling, so ordinary
imports of the bundled dependency receive the fix as well. The normal install
lane verifies patch, upstream version and before/after file hashes. Regression tests
run malformed entry/box lengths in a worker with a deadline and memory bound,
verify real upstream ICNS, JXL container/codestream, AVIF and HEIC fixtures, and
write a PowerPoint containing actual PNG/JPEG bytes.

Package metadata is unchanged. Raw `npm audit` still reports the two upstream
advisories and their PptxGenJS dependency path because it checks version ranges,
not the verified source patch. This is a local remediation with explicit
source evidence, not a clean upstream audit or a guarantee for separately
installed copies. Do not suppress the advisories or apply npm audit's obsolete
PptxGenJS 1.1.5 downgrade. Remove the patch only after a reviewed upstream fix
passes the same compatibility and packaged checks.

The September 30, 2026 release review advances brace-expansion to 5.0.12 for
bounded expansion.
Electron advances within major 42 to 42.11.10, which includes the sandboxed
preload-cache fix and upstream Chromium fixes. The reviewed image-size source
patch remains in place with its malformed-input and packaged-byte tests.
Upstream references: [brace-expansion 5.0.12](https://github.com/juliangruber/brace-expansion/releases/tag/v5.0.12) and
[Electron 42.11.10](https://github.com/electron/electron/releases/tag/v42.11.10).

The October 23, 2026 Mac release review advances Electron within major 42 to
42.11.18. It includes the block for compromised eMudhra intermediate certificates in both
Chromium and Node TLS clients, as required by
[GHSA-jr5w-w6x2-84p9](https://github.com/electron/electron/security/advisories/GHSA-jr5w-w6x2-84p9).
The reviewed document patches above remain unchanged;
this is not a claim that the remaining upstream audit advisories are resolved.

## Native build tools and tar 8

The reviewed cmake-js 8.0.0 and node-gyp 12.4.0 patches pass downloaded Node
headers to tar 8 through its async input interface. The tools still filter
headers and calculate the checksum of the downloaded archive. Both wait for
extraction to finish before reporting success. Electron Builder uses tar’s
file-based API directly. node-gyp is a development dependency and its patch
applies when the package is installed.
