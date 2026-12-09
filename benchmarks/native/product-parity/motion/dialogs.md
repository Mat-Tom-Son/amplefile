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
LP_NUM_THREADS=8 bash benchmarks/native/product-parity/motion/capture.sh target/release/amplefile-desktop --dialog-components --dialog-size 1024 720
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
showed endpoints only on the sampled Settings and Tour paths. In the
1280×800 runs, software rendering skipped intermediate frames on several
normal Settings paths. [Settings and Tour frames](dialog-run-frames.json)

The Tour outline remained outside its highlighted control in the physical
Tour journey. A separate grouped capture read the inner ring opacity at the
Connected Folders step and fit the 180 ms ease-out with 0.0217 RMS error. App
and system Reduce Motion showed only resting endpoints for the outline,
About page, and remaining grouped components. The 1024×720 About capture
measured a 2 px offset at 0.4511 opacity and a 1 px offset at 0.7557. Its
sampled opacity fit the 180 ms Smooth curve with 0.0376 RMS error. The
Version History card edge measured x=848 on entrance and x=846 on exit.
The expected positions were 847.67 and 845.89. The Settings rail hover fill
fit 140 ms ease-out with 0.0070 RMS error.

The composer Model list settled above its trigger at both sizes. In the
1024×720 run, the list bottom was y=666 and the trigger top was y=684.
Solid patches within the menu fit the 150 ms Smooth entrance with 0.0215
RMS error and the 110 ms ease-out exit with 0.0419 RMS error. Both Reduce
Motion cases settled directly. Flipped scale and position still need
curve samples. [Follow-up frames](dialog-tour-outline-frames.json)

The GPUI fixture captured sharp shadow and brightness with RMS errors of
0.0093 and 0.0138 against the 110 ms ease-out track. The reduced fixture
reached both endpoints immediately. [Control frames](dialog-control-frames.json)

The release performance comparator alternates baseline and candidate order. Each launch uses a fresh profile and the same 100,000-file fixture. The List and Icons workloads measure the time from an X11 wheel detent to the first changed filename pixels. The stationary List workload reads desktop and Engine CPU ticks for 30 seconds.

Five release pairs compared `f3ec11c9` and `92fc7451` with four lavapipe
threads. One attempt ended when the Python driver segfaulted in `XGetImage`.
The five completed pairs came from a fresh invocation. Host load across
those trials ranged from 18.26 to 27.36 on 12 logical CPUs. CPU percentages
use one logical CPU as the denominator.

| Workload | Baseline median | Candidate median | Median paired change |
| --- | ---: | ---: | ---: |
| 100,000-file List wheel to first filename pixels | 76.703 ms | 66.535 ms | −18.474 ms |
| 100,000-file Icons wheel to first filename pixels | 62.831 ms | 74.514 ms | +7.778 ms |
| Stationary desktop CPU | 0.800% | 0.767% | −0.033 pp |
| Stationary Engine CPU | 0.033% | 0.033% | 0.000 pp |

Paired Icons changes ranged from −30.098 to +23.835 ms. The Icons-only
repeat measured +16.225 ms on five pairs. A five-pair control run comparing
the baseline binary against itself measured a +12.216 ms paired change.
Seven more interleaved Icons pairs ran after the host load fell to 8.12–10.14.
The baseline and candidate medians were 25.231 ms and 25.160 ms. The median
paired change was −0.071 ms, with changes from −7.369 to +1.238 ms. Those
lower-load pairs showed no repeatable Icons regression.
[Release pairs and control runs](dialog-performance.json)

The AccessKit and popover follow-up repeated the release comparison with
three interleaved pairs against `f3ec11c9`. Median wheel latency was 51.377
to 34.770 ms in List and 49.688 to 43.915 ms in Icons. Median paired changes
were −16.606 ms and −4.515 ms. Median idle desktop CPU was 0.367% on both
builds. The paired desktop CPU change was +0.033 percentage points, one
10 ms CPU tick over 30 seconds. Median idle Engine CPU was 0.033% on both
builds. [Follow-up release pairs](dialog-performance.json)

## Final checks

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --locked --offline -j 2 -p amplefile-desktop --no-fail-fast
cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2 --no-fail-fast
cargo test --manifest-path vendor/gpui/Cargo.toml --target-dir target/motion-dialogs/gpui-tests-target --locked --offline -j 2 --no-fail-fast
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
bash benchmarks/native/accessibility/run-parity.sh target/motion-dialogs/qualified-bin/amplefile-desktop all
bash benchmarks/native/run-all-journeys.sh 'window-*'
git diff --check f3ec11c9..HEAD
```

Format, workspace check, desktop tests, window test targets, and both
vendor drift checks passed. The desktop suite had 134 passes and one
ignored test. The standalone GPUI suite could not resolve the pinned
`backtrace` dependency offline. The workspace and the X11 primitive
fixture exercised the patched renderer.

The window sweep initially passed 37 of 46 journeys. Fresh sessions
and frozen desktop bundles cleared the failures. The installed reference
Eject fixture needed a short disposable `TMPDIR` alias and GVFS enabled.
The Wayland terminal-drop fixture passed with an extracted `foot` binary.
All 46 journeys passed across the sweep and retries.

All 27 AT-SPI walks passed across the final run and fresh follow-ups. The
dialogs walk passed in a quieter session. Earlier attempts reached a
duplicate AccessKit child panic when opening the file Context Menu with
Shift+F10 before Version History. The same walk reproduced the panic with
the frozen baseline and the final debug executable. The physical
dialog-motion journey passed.

### AccessKit folder-alias regression

Tracing the rejected frame showed two `ListBoxOption` descriptions named
`Parity note.txt` under `Accessibility Folder contents`. Both had the same
path-based node ID. The watcher keyed an incremental update by the folder
alias while the file listing used the canonical path. The edit appended a
second copy of the same row before the Context Menu opened.

The listing watch now uses the canonical folder path for patch keys and
rename endpoints. Before publishing, `Frame::merge` keeps the first
reachable attachment in tree order and drops duplicate definitions,
repeated or missing child edges, cycles and detached nodes. Debug builds
report malformed frames by node ID. The focused tests cover editing and
removing the aliased file and publishing the original duplicate-row frame.
The dialogs walk edits the file through a private symlink, requires one
updated row and opens and dismisses its Context Menu before proceeding to
the existing Version History checks. The instrumented pre-fix executable
panicked at the duplicate child. The repaired executable passed the walk.

The follow-up workspace suite and workspace strict Clippy passed. A
separate aggregate ran all 27 AT-SPI walks successfully on the frozen
release build with no panic. Its bounded retry budget applied only before
the first accessibility tree appeared.

The follow-up window sweep passed 42 of 46 on its first run. Fresh
sessions passed File Navigation, Transfer Jobs and the Tour. The dialog
motion replay first mapped and dismissed Go to Folder, then measured the
next entrance and both dismissal paths. The first map still checked input
focus and real paint. The detector read both the card edge and backdrop.
The replay passed in Light and Dark with normal and reduced motion,
bringing the sweep and its retries to 46 of 46.

```sh
cargo test --workspace --locked --offline -j 2 --no-fail-fast
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
AMPLEFILE_ATSPI_STARTUP_ATTEMPTS=7 AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/debug/profile_journey" \
  bash benchmarks/native/accessibility/run-parity.sh target/motion-dialogs/final-merge-bin/amplefile-desktop all
```

### Flipped popovers, swatches and picture actions

In the 900×650 release capture, the Model list ended at y=570 above
its trigger at y=614. The Context panel ended at y=610, 7 px above its
trigger, and the right edges were within 1 px. The popover uses the
trigger's top edge when placed above. Model entrance opacity fit the
150 ms Smooth curve. Replaying the same frames against a 150 ms linear
curve crossed the probe's error threshold. In the 920×680 replay the
Model popover's moving side and top edges measured (302, 14), against
(303.14, 12.21) predicted from opacity. The Context exit opacity fit the
110 ms ease-out curve with 0.0349 RMS error, compared with 0.0552 for
linear. A 760×560 capture sampled the Context border at its anchor.
The entrance and exit opacity fits rejected linear interpolation. The
moving side and top edges measured (16, 12), compared with (16.54, 12.69)
predicted from the entrance opacity. The Context trigger hover also fit
the 110 ms CSS Ease curve. The 820×600 replay checked exit geometry too.
The Model edges measured (299, 13) against (299.68, 13.57), and Context's
measured (15, 9) against (15.04, 9.49). The Context trigger's open-state
tint and other specialty variants still need qualification.

Picture actions now overlay the bottom right of the image and reveal
on hover and keyboard focus. The 760×560 pointer capture fit the 120 ms
CSS Ease curve with 0.0404 RMS error on reveal and 0.0260 on hide. A
linear fit gave 0.0907 and 0.1197 on the same frames. Both Reduce Motion
sources showed only the resting and revealed endpoints.

The grouped probes also sample the color on a Customize swatch and
the angle of the Settings Icon Credits caret. Both reduced runs showed
their expected endpoints. The caret angle fit 180 ms Smooth with 0.0035
RMS error and rejected linear interpolation. The caret's hover opacity
and the swatch background still need qualified normal-motion samples.
[Specialty frames](dialog-specialty-frames.json)

## Fixture tools

The lane built xdotool 3.20211022.1 from its BSD 3-Clause source and used libXinerama 1.1.5 headers under the X11 license. It extracted Fedora's Openbox 3.6.1-30 and imlib2 1.12.5-2 RPMs under the disposable target, and used the already cached Tesseract 5.5.4-1 executable. The versions, licenses, download sources and checksums are recorded in the [motion qualification tool table](README.md#local-verification-tools). The Wayland input helper came from the Fedora wtype 0.4-11 MIT package with SHA-256 `97646d188ca009d47297227d8832657d052c19c2670d976e1619a13ecfcac348`. [Fedora archive](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/w/wtype-0.4-11.fc44.x86_64.rpm)

The Wayland terminal-drop journey used Fedora's signed foot 1.26.1-1 RPM,
extracted under the disposable target. Its license is MIT AND CC-BY-SA-4.0
and its SHA-256 is `9ad86a78e3b8bdeee4227f18c2d4c249366abfbb6810c9507f671bfce0eeebcd`.
[Fedora archive](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/f/foot-1.26.1-1.fc44.x86_64.rpm)
