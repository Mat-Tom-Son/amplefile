# Chat motion qualification

The baseline is `f3ec11c9`, the merge of the motion foundation into
`codex/rust-rebuild`. The reference is `linux-0.4.1`. The released Worker and
Agent journeys ran against the installed RPM in disposable X11 sessions.
The Rust probes use durable Chat fixtures, AT-SPI activation, XTest pointer
movement, and XDamage samples from the actual GPUI window. The running
fixture uses the local Pi protocol peer.

```sh
for scenario in '' '--working' '--agent' '--controls' '--pictures' '--question'; do
    for reduction in '' '--app-reduced' '--system-reduced'; do
        LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh \
            target/motion-chat-frozen/amplefile-desktop --chat $scenario $reduction
    done
done
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh \
    target/motion-chat-frozen/amplefile-desktop --chat --working --dark
```

The Worker probe follows the visible reply when Work Steps expand and
collapse. It measures the Turn Summary's translated ink and the outgoing
Chat's opacity from X11 pixels. The running probe sends a new prompt into
an already open Chat so panel motion cannot change the prompt's sampled
position. It measures the shimmer's period and the speed of the moving
glint. The Agent probe samples the title control's fill and foreground in
separate regions. The device-preference runs use a private Settings portal
with `enable-animations` set to false. The app-preference runs use a
disposable Appearance file. Substituting a linear curve rejected the
captured Work Steps height, Chat switch, Turn Summary and live prompt.

The picture trace measures one control while focus moves into a different
control in the same toolbar. This isolates the group's opacity from the
focused button's own changing appearance. The question trace measures
the answer field's border and ring separately from the choice button.

Child Chat probes send a real fixture turn through the desktop and Engine
using the local Claude protocol peer from `window-smoke`. They sample the
Worker menu branch and the Agent's Child Chat navigation and row exits.
The composer probe isolates the animated border from the expanding ring.
The [control captures](chat-control-frames.json) store deliberately wrong
curves rejected by the Worker branch height, Agent Child Chat switch and
entrance, Worker composer focus and blur, Copy ink, and the Work Choice
border. The capture errors identify effects that need a stronger trace.

```sh
for scenario in children agent-children composer controls; do
    for reduction in '' '--app-reduced' '--system-reduced'; do
        LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh \
            target/debug/amplefile-desktop --chat --compact-window "--$scenario" $reduction
    done
done
```

## Initial journey sweep

The AT-SPI sweep passed all 11 walks. The first window sweep passed 35
of 46 journeys. Seven additional journeys passed on fresh displays after
correcting the English OCR setup and the Child Chat breadcrumb hover.
The terminal drop, window smoke and two-window keyboard question also
passed on retry. The aggregate recorder passed on its final run after
initial accessibility and Go to Folder fixture timeouts. All 46 window
journeys passed across the sweep and retries.

The Work Steps journey opens the grouped disclosure before activating
the recorded reasoning. The keyboard question fixture gives the fake
harness up to 60 seconds to wait for its explicit release. On a loaded
host its earlier 15-second deadline ended the turn before the typed
answer reached it.

Additional release Worker and Agent reference runs passed. The extra native
Worker driver timed out finding its client window. The extra native Agent,
Turn Summary and structured-question drivers missed text in OCR. Their
observations do not replace the window and AT-SPI results.

## Follow-up journey sweep

The complete AT-SPI aggregate included the two caret CPU walks. It passed
26 walks in one run, and Nested Folders passed in a fresh session after its
initial tree timeout. The window sweep attempted 46 journeys. Smoke, File
Navigation, File Window, Recorder Pictures, Dialog Motion, and Panel Motion
passed on fresh retries. The aggregate Recorder reached Verified Generated
Pictures after the first eight scenarios, then timed out sampling the image
regions. The focused Recorder Pictures run passed, and a subsequent
aggregate Recorder run passed all nine of its scenarios. The sweep and
retries cover all 46 window journeys.

After merging `b801c6eb` in `02896b12`, the 27-walk AT-SPI aggregate
passed 26 walks. Notice Timeout passed on a fresh display after the
aggregate encountered a stale accessibility-tree proxy. Formatting,
workspace check, strict workspace Clippy, the complete workspace suite,
and both vendor drift checks passed on the merge. The merged shimmer
passed the four normal and reduced frame probes. The merged window sweep
passed 45 of 46 journeys. Smoke passed on a fresh display after its earlier
Settings focus and PDF preview timeouts, completing all 46.

```sh
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/debug/profile_journey" \
    bash benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
bash benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop nested-folders
bash benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop notice-timeout
bash benchmarks/native/run-all-journeys.sh 'window-*'
bash benchmarks/native/run-all-journeys.sh window-smoke
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2 --no-fail-fast
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
```

## Release performance

The comparator alternates base-first and candidate-first pairs for the
100,000-file List, Icons and waiting Worker workloads. Each trial uses
a private X11 display, profile, and D-Bus. The report includes per-trial
measurements, pair order, desktop and Engine hashes, and paired medians.
The running Worker is a separate diagnostic. One base trial could not
initialize its AT-SPI tree after three attempts. The two complete scroll
pairs from that run were retained, and a third pair used List and Icons
only.

[Performance samples and paired medians](chat-performance.json)

### Active Worker redraws

The active-turn profile used per-thread CPU accounting from procfs and six
GDB stack snapshots of each frozen optimized binary. The earlier shimmer
added 466 clock ticks across the Lavapipe raster threads and 83 on the UI
thread in those observations. The retained scene with a full-window copy
shader still added a median 18.13 CPU percentage points across five pairs.
[Worker profile](chat-worker-profile.json)

Blade keeps the static scene in a texture and rasterizes the traveling
highlight in a small scratch rectangle. The texture-transfer build measured
24.30% base and 27.40% candidate desktop CPU, with a +3.33 percentage point
median paired change across five pairs. On compatible software X11 windows,
animation-only updates briefly read back the rectangle and upload just those
pixels to the display server. Other configurations transfer the retained
scene and the small highlight rectangle to the swapchain.

GPUI reuses the shaped glyphs and samples at up to about 24 Hz while the
glint crosses the run. It schedules the next pass when the glint leaves,
and covered glyphs preserve their paint order in the retained scene. The
checks record light and dark glint position and period and the still ink
under both Reduce Motion settings.

The scroll check exposed a cost worth removing from ordinary text. Blade
now uses separate entry points for the glyph ramp. Naga's stage validation
shows the original monochrome vertex and fragment stages have no ramp
binding, and both animated stages use it.

The [release comparison](chat-worker-performance.json) includes five
30-second active Worker pairs on the merge against `f3ec11c9`. Median
desktop CPU was 24.10% at base and 24.03% on the candidate. The median
of the paired changes was +0.53 percentage points. Each paired change
was between −1.00 and +1.43 points.

The same builds ran five pairs against the 100,000-file fixture. Median
paired wheel latency improved by 0.78 ms in List and 0.11 ms in Icons.
Idle desktop CPU shifted by +0.05 percentage points, one process clock
tick per 20-second sample.

```sh
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
    target/motion-chat-base/amplefile-desktop target/motion-chat-frozen/amplefile-desktop \
    target/motion-chat-perf-frozen --pairs 3 --seconds 20
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
    target/motion-chat-base/amplefile-desktop target/motion-chat-frozen/amplefile-desktop \
    target/motion-chat-perf-scroll-pair --pairs 1 --seconds 20 --mode list --mode icons
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
    target/motion-chat-base/amplefile-desktop target/motion-chat-x11/amplefile-desktop \
    target/motion-chat-x11-perf --mode worker --pairs 5 --seconds 30
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
    target/motion-chat-base/amplefile-desktop target/motion-chat-merged-bin/amplefile-desktop \
    target/motion-chat-merged-worker --mode worker --pairs 5 --seconds 30
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
    target/motion-chat-base/amplefile-desktop target/motion-chat-merged-bin/amplefile-desktop \
    target/motion-chat-merged-scroll --mode list --mode icons --pairs 5 --seconds 20
```

The active-turn comparator confirms the fixture received the prompt and
shows Working before and after each sample. It waits 1.25 seconds after
the turn starts to clear GPUI's post-input presentation burst. Each pair
gets fresh private sessions, with base and candidate order reversed in
every other pair.

## Isolated journey tools

These Fedora 44 packages were downloaded using the signed Fedora and Updates
repositories and extracted under `target/motion-chat-tools` for the window
journeys. The binaries ran through wrappers scoped to the extracted
libraries and English OCR data. Tesseract used the host's installed
output-format definitions for TSV.

| RPM | License | SHA-256 |
| --- | --- | --- |
| foot-1.27.0-1.fc44.x86_64 | MIT AND CC-BY-SA-4.0 | `72a73c1a5241765b7a7944ffe676626db8d7848cfa983e2e10f46ef8bb03d019` |
| imlib2-1.12.5-2.fc44.x86_64 | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |
| libxdo-3.20211022.1-10.fc44.x86_64 | LicenseRef-Callaway-BSD | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` |
| openbox-3.6.1-30.fc44.x86_64 | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| openbox-libs-3.6.1-30.fc44.x86_64 | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| tesseract-5.5.4-1.fc44.x86_64 | Apache-2.0 | `8b23290fbe9683dd87ec0239bfa5c4322081da4c52c64a6a4b31102db0b2e0c7` |
| tesseract-langpack-eng-4.1.0-12.fc44.noarch | Apache-2.0 | `7402c225bff8833d406326bd8d27a7d4bb7b6520a0848ac11a3bbc449ec269f9` |
| xdotool-3.20211022.1-10.fc44.x86_64 | LicenseRef-Callaway-BSD | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` |
