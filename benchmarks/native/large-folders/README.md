# Large-folder qualification on Linux

The installed AmpleFile 0.4.1 RPM and an optimized GPUI candidate opened real Connected Folders with 10,000 and 100,000 files. Both selected the first file, scrolled and reached the last filename in every measured launch.

| Median, released → native | 10,000 files | 100,000 files |
| --- | ---: | ---: |
| Directory service, full results | 320.53 → 42.33 ms | 1,336.62 → 242.80 ms |
| Launch to first three filenames painted | 2,397.7 → 176.9 ms | 3,538.6 → 670.9 ms |
| Launch to selected file and matching Info | 2,605.4 → 236.7 ms | 3,995.2 → 744.6 ms |
| Whole-process-family PSS at selection | 634.5 → 127.1 MiB | 988.6 → 150.5 MiB |
| Wheel to first changed filenames | 16.7 → 41.8 ms | 16.6 → 37.6 ms |
| Wheel to first changed filenames, p95 | 54.1 → 56.4 ms | 166.0 → 62.5 ms |

The native window had **slower median scroll response** at both sizes. It also traveled fewer rows for the same input. After 12 wheel notches, the first fully visible row was approximately Item-0056 in the release and Item-0030 in GPUI. At 100,000 entries native peak delays in this sample were shorter. These results cover one X11 software-rendering stack. A physical display, Wayland and macOS require separate input measurements.

## What the measurements cover

The GUI ran three process-cold, filesystem-cache-warm launches per app and size, alternating which app ran first. Each launch used a returning private profile after a discarded warmup. The two apps saw the same tmpfs fixture, portable Connected Folder identity, file names, sizes and private 1440 × 900 Xvfb display with Openbox. Each client was 1280 × 800. A Ryzen 5 PRO 7540U ran Fedora 44, kernel 7.3.6, with Mesa lavapipe software rendering. The machine also ran development workloads. The raw receipt includes a load sample, application/Engine and released application archive hashes, and process-family members per launch.

As in the 1,000-file window probe, a real mouse click had to select the first file and paint its known name and size in Info. A monotonic clock then timed each individual XTEST wheel event to the first observed change of at least 65 bright filename pixels in a 98 × 108 region of the list. With ~8 ms polling, input-to-observation timings are quantized. There were 12 events per launch, with at least 220 ms to settle before each event. The p95 is nearest rank across the 36 events per app and size. The wheel measurements do not record frame rate. After End, filename-column OCR had to find “END OF FOLDER” in the marker's visible filename. Each captured frame is preserved by SHA-256. Eight distinct frames cover the 24 screenshots recorded across the 12 trials. The OCR crop includes the bottom visible row on both platforms.

The separate directory-service test ran the released compiled folder scanner under Node 24.21.0 and release-mode Rust on the same real tmpfs directory of fixed-width zero-byte filenames. Eight paired enumerations followed a discarded warmup at each size. Each interval includes listing, file metadata and the service's sorting. Every pair matched the count and SHA-256 of **every ordered name and size**, and each released result reported complete. The GUI fixture also contains a 4,321-byte first file, a distinct last file and ordinary small files. The service test and window workloads compare the implementations separately.

The full frame-pacing, keyboard sequence, tab restoration, 2,000-message Chat and thumbnail workloads in the native scorecard have separate acceptance criteria.

## Reproduce

Build the window pilot, the Rust desktop and Engine, and the isolated OCR reader. Use the Openbox, xdotool and Mesa setup from the managed window pilot. Place the optimized desktop and Engine in the same directory. Set the scratch location to a filesystem with room for 110,000 files.

```sh
cargo build --locked --release --manifest-path benchmarks/native/window/Cargo.toml
cargo build --locked -p amplefile-core --features document-reader --bin amplefile-document-reader
export TMPDIR=/dev/shm
export AMPLEFILE_BENCH_DOCUMENT_READER="$PWD/target/debug/amplefile-document-reader"
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
benchmarks/native/window/run-with-window-manager.sh --large-folders \
  /opt/AmpleFile/amplefile-desktop target/release/amplefile-desktop /path/to/empty-results 3
```

Re-read the saved frames using the OCR helper and compare the result with the committed receipt. This check can run without a display.

```sh
benchmarks/native/window/target/release/amplefile-window-pilot \
  --read-large-frames benchmarks/native/large-folders > /tmp/rechecked-large-folders.json
cmp /tmp/rechecked-large-folders.json benchmarks/native/large-folders/window-linux.json
(cd benchmarks/native/large-folders && sha256sum -c SHA256SUMS)
```

Point the following test at an independently compiled release checkout. The release fixture used here identifies itself as 0.4.1.

```sh
TMPDIR=/dev/shm AMPLEFILE_REFERENCE_NODE=/path/to/node24 \
AMPLEFILE_REFERENCE_FOLDER_SERVICE=/path/to/release/dist/desktop/src/local/connected-folder.js \
AMPLEFILE_LARGE_FOLDER_EVIDENCE=/path/to/new-service.json \
  cargo test --locked --release -p amplefile-core --test large_folder_benchmark -- --ignored
```

[Window trials](window-linux.json) · [Frame captures](frames/) · [Service trials](service-linux.json) · [Managed 1,000-file probe](../window/README.md) · [Native scorecard](../scorecard.json)
