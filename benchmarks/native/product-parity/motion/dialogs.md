# Dialog, menu and control motion

The lane baseline is `f3ec11c9`, the starting `codex/rust-rebuild` merge. The installed Linux 0.4.1 Settings capture reached intermediate backdrop and card paint on open and close. With Chromium's system Reduce Motion override, Settings and the context menu reached their settled endpoints directly. The same isolated renderer supplied the computed transitions for the Settings rail, Close Settings button and appearance presets. [Reference captures and computed styles](dialog-reference.json)

The reference draws Version History with the Publish Review styles. Go to Folder names a menu exit explicitly. The Chat rename action in this tag mounts a Text Input dialog. The old rename, Connected Folder switcher and breadcrumb popover selectors occur in the exit selector list without corresponding markup in the tag. The native path bar context menu uses the shared file menu lifecycle. [Motion inventory](inventory.md)

The Settings rail uses the shipped 140 ms ease-out cascade. The earlier 160 ms and 120 ms tab declarations are overridden there. The appearance preset swatch declares a 150 ms ease transition for its border color and shadow. The selected outline is separate from those properties.

## Reproduce

Build one Cargo target at a time. Freeze the baseline and its sibling Engine and CLI before building the candidate. When the baseline build used an archived checkout in the same Cargo target directory, clean the GPUI release artifacts before building the candidate so Cargo resolves the new vendored sources.

```sh
cargo build --release --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example motion-paint
LP_NUM_THREADS=8 bash benchmarks/native/product-parity/motion/capture.sh target/release/examples/motion-paint --paint-primitives
LP_NUM_THREADS=8 bash benchmarks/native/product-parity/motion/capture.sh target/release/examples/motion-paint --paint-primitives --reduced
LP_NUM_THREADS=6 bash benchmarks/native/product-parity/motion/capture.sh target/release/amplefile-desktop --dialog-components
LP_NUM_THREADS=6 bash benchmarks/native/product-parity/motion/capture.sh target/release/amplefile-desktop --dialog-components --reduced
LP_NUM_THREADS=6 bash benchmarks/native/product-parity/motion/capture.sh target/release/amplefile-desktop --dialog-components --system-reduced
/usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-dialogs/base-bin/amplefile-desktop \
  target/motion-dialogs/qualified-bin/amplefile-desktop target/motion-dialogs/performance-retry \
  --mode list --mode icons
```

The component probe takes a single X11 image per damage event. It compares successive raster samples to the reference easing using one fitted clock offset for each transition. The system reduction case serves the Linux Settings portal on the private session bus with GNOME animations disabled. The app reduction case seeds the disposable app preference. The renderer fixture also samples the shared brightness and shadow tracks at the same instant.

The optimized Settings run sampled `(1078, 82)` for the right and top
edges at backdrop progress 0.892. The tagged curves predicted
`(1078.43, 82.10)`. The file context menu captured intermediate scale and
opacity in both directions. The 69 px Cancel button measured 67 px while held
and accepted release inside the original hitbox. [Window frames](dialog-run-frames.json)

The Tour capture aligned the departing paint to its new callout before
comparing opacity with the reversed Smooth curve. RMS error was 0.0102.
The Settings disclosure collapse opacity fit the 180 ms ease-out with RMS
error 0.0422 in a separate run. The app and system Reduce Motion passes
showed endpoints only on the sampled Settings and Tour paths. Software
rendering skipped intermediate frames on the normal Settings rail and
catalog entrance. The review card's timing and the position, scale and opacity of flipped
composer placement still need a qualifying window
sample. [Settings and Tour frames](dialog-run-frames.json)

The Tour outline remained outside its highlighted control in the physical
Tour journey. A separate grouped capture read the inner ring opacity at the
Connected Folders step and fit the 180 ms ease-out with 0.0217 RMS error. App
and system Reduce Motion showed only resting endpoints for the outline,
About page, and remaining grouped components. The normal About transition
still needs enough frames to qualify its 4 px displacement against the
Smooth curve. [Follow-up frames](dialog-tour-outline-frames.json)

The GPUI fixture captured sharp shadow and brightness with RMS errors of
0.0093 and 0.0138 against the 110 ms ease-out track. The reduced fixture
reached both endpoints immediately. [Control frames](dialog-control-frames.json)

The release performance comparator alternates baseline and candidate order. Each launch uses a fresh profile and the same 100,000-file fixture. The List and Icons workloads measure the time from an X11 wheel detent to the first changed filename pixels. The stationary List workload reads desktop and Engine CPU ticks for 30 seconds.

## Fixture tools

The lane built xdotool 3.20211022.1 from its BSD 3-Clause source and used libXinerama 1.1.5 headers under the X11 license. It extracted Fedora's Openbox 3.6.1-30 and imlib2 1.12.5-2 RPMs under the disposable target, and used the already cached Tesseract 5.5.4-1 executable. The versions, licenses, download sources and checksums are recorded in the [motion qualification tool table](README.md#local-verification-tools). The Wayland input helper came from the Fedora wtype 0.4-11 MIT package with SHA-256 `97646d188ca009d47297227d8832657d052c19c2670d976e1619a13ecfcac348`. [Fedora archive](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/w/wtype-0.4-11.fc44.x86_64.rpm)
