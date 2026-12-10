# Chat and AmpleFile Agent parity

This lane compares the Worker transcript, composer controls, and AmpleFile
Agent with Linux 0.4.1. The [visual harness](../../visual/README.md) uses
the same disposable fixture in both apps. It opens the Worker Chat, captures
a live Pi question, and verifies that sending a text answer and choosing an
option both resume the original turn. It also exercises generated message
suggestions, the model picker, the context control, and Ctrl+J.

## Baseline

The baseline used the three debug binaries present when the lane started at
`18d156ed`. The release and Rust executables were frozen before collection.
The full-window score includes sidebar, path, file list, native window
chrome, and differences in the two accessibility trees.

| State | Dark match | Light match | Dark same pixels | Light same pixels |
| --- | ---: | ---: | ---: | ---: |
| Worker Chat | 8.6% | 8.6% | 73.3% | 84.4% |
| Message suggestions | 11.8% | 11.8% | 75.3% | 86.9% |
| Model picker | 10.5% | 10.5% | 67.2% | 78.6% |
| Context control | 9.9% | 9.9% | 75.0% | 86.3% |
| Agent popover | 8.7% | 8.6% | 56.2% | 67.4% |

The Standard Text Size matrix completed with tolerance violations. The
first Large Text Size attempt encountered a release Engine startup timeout.

## First candidate at Standard Text Size

The 0.4.1 screenshot is on the left in every pair. This iteration improved
the Worker header and field geometry. The Agent reached the right edge of
the window, with a remaining 40 px vertical offset. The strict gate still
found whole-window geometry and accessibility differences. Both builds
answered the live question and continued the original turn in both themes.
Separate release and Rust captures document the folded and expanded historical
work trail introduced in the base branch. [Historical Chat pairs](../../visual/missing-features-2.md#original-lane-captures)

The media fixture reached the image, then the Rust driver timed out waiting
for the Markdown label. Rust had exposed the linked file's filename.

| Theme | State | Within tolerance | Same pixels | Evidence or capture failure |
| --- | --- | ---: | ---: | --- |
| dark | worker-chat | 11.5% | 72.8% | [Pair](standard-first/dark/worker-chat-pair.png) · [Geometry](standard-first/dark/worker-chat.tsv) |
| dark | worker-chat-media | — | — | Rust Timed out waiting for field notes |
| dark | message-suggestions | 15.0% | 76.4% | [Pair](standard-first/dark/message-suggestions-pair.png) · [Geometry](standard-first/dark/message-suggestions.tsv) |
| dark | model-picker | 12.3% | 67.4% | [Pair](standard-first/dark/model-picker-pair.png) · [Geometry](standard-first/dark/model-picker.tsv) |
| dark | context-control | 13.2% | 74.8% | [Pair](standard-first/dark/context-control-pair.png) · [Geometry](standard-first/dark/context-control.tsv) |
| dark | agent-popover | 10.4% | 76.7% | [Pair](standard-first/dark/agent-popover-pair.png) · [Geometry](standard-first/dark/agent-popover.tsv) |
| light | worker-chat | 11.4% | 83.9% | [Pair](standard-first/light/worker-chat-pair.png) · [Geometry](standard-first/light/worker-chat.tsv) |
| light | worker-chat-media | — | — | Rust Timed out waiting for field notes |
| light | message-suggestions | — | — | 0.4.1 Timed out waiting for Field notes\.txt |
| light | model-picker | 12.1% | 78.8% | [Pair](standard-first/light/model-picker-pair.png) · [Geometry](standard-first/light/model-picker.tsv) |
| light | context-control | 13.1% | 85.8% | [Pair](standard-first/light/context-control-pair.png) · [Geometry](standard-first/light/context-control.tsv) |
| light | agent-popover | 10.3% | 86.9% | [Pair](standard-first/light/agent-popover-pair.png) · [Geometry](standard-first/light/agent-popover.tsv) |

The [released Chat measurements](../design-system/linux-0.4.1-chat-geometry.json)
extend the design-system fixture with the computed styles and geometry
collected in these states. Worker and Agent transcript insets, composer menu
surfaces, and the Worker message footer use the measured dimensions.

## Standard Text Size at the merged base

Rust product source is `06428092`, which includes the merge of base
`cf5651ee`. The 0.4.1 screenshot is first in each pair. The gate reported
1,799 selected element violations across the first sweep. The whole-window
score includes the file table and sidebar. The separate Standard suggestions
captures reported 111 violations per theme. Both apps showed the generated
suggestions immediately when returning from History. Rust’s subsequent
refresh after a fixture change timed out waiting for **Weekly Tidy-Up**.

| Theme | State | Before | After | Same pixels after | Evidence |
| --- | --- | ---: | ---: | ---: | --- |
| dark | worker-chat | 8.6% | 22.2% | 75.3% | [Pair](standard/dark/worker-chat-pair.png) · [Geometry](standard/dark/worker-chat.tsv) |
| dark | worker-chat-media | — | 24.4% | 77.4% | [Pair](standard/dark/worker-chat-media-pair.png) · [Geometry](standard/dark/worker-chat-media.tsv) |
| dark | message-suggestions | 11.8% | 27.9% | 76.0% | [Pair](standard/dark/message-suggestions-pair.png) · [Geometry](standard/dark/message-suggestions.tsv) |
| dark | model-picker | 10.5% | 25.7% | 71.8% | [Pair](standard/dark/model-picker-pair.png) · [Geometry](standard/dark/model-picker.tsv) |
| dark | context-control | 9.9% | 25.6% | 76.2% | [Pair](standard/dark/context-control-pair.png) · [Geometry](standard/dark/context-control.tsv) |
| dark | agent-popover | 8.7% | 25.0% | 80.1% | [Pair](standard/dark/agent-popover-pair.png) · [Geometry](standard/dark/agent-popover.tsv) |
| dark | older-chat | — | 24.4% | 78.0% | [Pair](standard/dark/older-chat-pair.png) · [Geometry](standard/dark/older-chat.tsv) |
| dark | older-chat-steps | — | 23.5% | 77.9% | [Pair](standard/dark/older-chat-steps-pair.png) · [Geometry](standard/dark/older-chat-steps.tsv) |
| light | worker-chat | 8.6% | 22.2% | 90.5% | [Pair](standard/light/worker-chat-pair.png) · [Geometry](standard/light/worker-chat.tsv) |
| light | worker-chat-media | — | 24.4% | 92.2% | [Pair](standard/light/worker-chat-media-pair.png) · [Geometry](standard/light/worker-chat-media.tsv) |
| light | message-suggestions | 11.8% | 27.9% | 91.9% | [Pair](standard/light/message-suggestions-pair.png) · [Geometry](standard/light/message-suggestions.tsv) |
| light | model-picker | 10.5% | 25.7% | 86.5% | [Pair](standard/light/model-picker-pair.png) · [Geometry](standard/light/model-picker.tsv) |
| light | context-control | 9.9% | 25.6% | 90.4% | [Pair](standard/light/context-control-pair.png) · [Geometry](standard/light/context-control.tsv) |
| light | agent-popover | 8.6% | 25.0% | 94.1% | [Pair](standard/light/agent-popover-pair.png) · [Geometry](standard/light/agent-popover.tsv) |
| light | older-chat | — | 24.4% | 93.1% | [Pair](standard/light/older-chat-pair.png) · [Geometry](standard/light/older-chat.tsv) |
| light | older-chat-steps | — | 18.7% | 92.2% | [Pair](standard/light/older-chat-steps-pair.png) · [Geometry](standard/light/older-chat-steps.tsv) |

The Agent frame was 400 × 560 at screen position (1028, 46) in both apps.
The Standard dark Agent entry measured 322 × 28 in 0.4.1 and 321 × 28 in
Rust. The Context **Compact Chat** button was 220 × 30 at (1185, 821)
in both apps, and the context dialog still differed by 12 px in width
and 14 px in height in this sweep. The model picker lacked the released
fixture's **Pi default** row. The media pair shows a 24 px vertical difference
for the generated picture and different bounds for the connected file link.

Each app relayed both answers and continued the original question turn in
both themes. Rust also recorded both answers on the originating Engine turn.
[Dark 0.4.1](standard/dark/worker-question-release.json) · [Dark Rust](standard/dark/worker-question-rust.json) ·
[Light 0.4.1](standard/light/worker-question-release.json) · [Light Rust](standard/light/worker-question-rust.json)

## Large Text Size at the merged base

The harness produced all 16 pairs at Text Size Large (scale 1.2). The strict
gate reported 2,062 selected element violations. The lane terminal ended
after the report was written. Two of the four live question continuations
timed out in this sweep. The frozen baseline retry produced four comparable
pairs. The other baseline states missed a control or failed to capture a
populated accessibility tree.

| Theme | State | Before | After | Same pixels | Evidence |
| --- | --- | ---: | ---: | ---: | --- |
| dark | worker-chat | — | 21.1% | 74.0% | [Pair](large/dark/worker-chat-pair.png) · [Geometry](large/dark/worker-chat.tsv) |
| dark | worker-chat-media | — | 22.0% | 76.6% | [Pair](large/dark/worker-chat-media-pair.png) · [Geometry](large/dark/worker-chat-media.tsv) |
| dark | message-suggestions | 5.9% | 27.9% | 75.7% | [Pair](large/dark/message-suggestions-pair.png) · [Geometry](large/dark/message-suggestions.tsv) |
| dark | model-picker | 5.2% | 23.7% | 70.6% | [Pair](large/dark/model-picker-pair.png) · [Geometry](large/dark/model-picker.tsv) |
| dark | context-control | — | 25.0% | 75.5% | [Pair](large/dark/context-control-pair.png) · [Geometry](large/dark/context-control.tsv) |
| dark | agent-popover | — | 21.4% | 77.0% | [Pair](large/dark/agent-popover-pair.png) · [Geometry](large/dark/agent-popover.tsv) |
| dark | older-chat | — | 23.7% | 77.3% | [Pair](large/dark/older-chat-pair.png) · [Geometry](large/dark/older-chat.tsv) |
| dark | older-chat-steps | — | 24.7% | 77.2% | [Pair](large/dark/older-chat-steps-pair.png) · [Geometry](large/dark/older-chat-steps.tsv) |
| light | worker-chat | — | 21.1% | 88.9% | [Pair](large/light/worker-chat-pair.png) · [Geometry](large/light/worker-chat.tsv) |
| light | worker-chat-media | — | 23.0% | 89.4% | [Pair](large/light/worker-chat-media-pair.png) · [Geometry](large/light/worker-chat-media.tsv) |
| light | message-suggestions | — | 27.9% | 90.9% | [Pair](large/light/message-suggestions-pair.png) · [Geometry](large/light/message-suggestions.tsv) |
| light | model-picker | — | 23.7% | 85.1% | [Pair](large/light/model-picker-pair.png) · [Geometry](large/light/model-picker.tsv) |
| light | context-control | 3.7% | 25.0% | 89.5% | [Pair](large/light/context-control-pair.png) · [Geometry](large/light/context-control.tsv) |
| light | agent-popover | 3.1% | 23.8% | 90.7% | [Pair](large/light/agent-popover-pair.png) · [Geometry](large/light/agent-popover.tsv) |
| light | older-chat | — | 23.7% | 92.2% | [Pair](large/light/older-chat-pair.png) · [Geometry](large/light/older-chat.tsv) |
| light | older-chat-steps | — | 23.5% | 92.1% | [Pair](large/light/older-chat-steps-pair.png) · [Geometry](large/light/older-chat-steps.tsv) |

## Child Chat window journey

The running 0.4.1 release provided Child Chat row and breadcrumb measurements
through its built-in Connected Folder fixture. The Rust journey followed two
real delegations, opened the nested question, sent one answer, and returned one
level at a time. The native-provider child displayed its recorded reply and
result. The release and Rust examples use different fixtures, so a matched set
of Child Chat captures remains open.
[0.4.1 question](child-chats/released-question.png) · [Rust nested question](child-chats/child-question.png) ·
[Rust native child result](child-chats/provider-child.png) ·
[Delegation receipt](child-chats/child-journey.json) · [Provider projection](child-chats/provider-child.json)

## Final product refinements

Revision `63dad68b` restores the generated-picture step and exposes the
full Context surface to AT-SPI. The Standard dark Context dialog has the
released x position and 248 px width. Its y position and height differ by
2 px at Standard Text Size and 3 px at Large. The picture step is visible
in both apps, and the remaining Standard dark picture offset is 12 px.
The refreshed Light Standard and both Large model-picker captures timed out
in the release. The final rechecks reported 617
violations in the five Standard pairs and 498 in the four Large pairs.

| Size | Theme | State | Within tolerance | Same pixels | Evidence |
| --- | --- | --- | ---: | ---: | --- |
| Standard | dark | worker-chat-media | 24.1% | 77.8% | [Pair](refined/standard/dark/worker-chat-media-pair.png) · [Geometry](refined/standard/dark/worker-chat-media.tsv) |
| Standard | dark | model-picker | 24.6% | 72.5% | [Pair](refined/standard/dark/model-picker-pair.png) · [Geometry](refined/standard/dark/model-picker.tsv) |
| Standard | dark | context-control | 26.2% | 76.2% | [Pair](refined/standard/dark/context-control-pair.png) · [Geometry](refined/standard/dark/context-control.tsv) |
| Standard | light | worker-chat-media | 24.1% | 92.6% | [Pair](refined/standard/light/worker-chat-media-pair.png) · [Geometry](refined/standard/light/worker-chat-media.tsv) |
| Standard | light | context-control | 26.2% | 90.4% | [Pair](refined/standard/light/context-control-pair.png) · [Geometry](refined/standard/light/context-control.tsv) |
| Large | dark | worker-chat-media | 23.5% | 77.3% | [Pair](refined/large/dark/worker-chat-media-pair.png) · [Geometry](refined/large/dark/worker-chat-media.tsv) |
| Large | dark | context-control | 23.8% | 75.5% | [Pair](refined/large/dark/context-control-pair.png) · [Geometry](refined/large/dark/context-control.tsv) |
| Large | light | worker-chat-media | 23.5% | 91.8% | [Pair](refined/large/light/worker-chat-media-pair.png) · [Geometry](refined/large/light/worker-chat-media.tsv) |
| Large | light | context-control | 23.8% | 89.5% | [Pair](refined/large/light/context-control-pair.png) · [Geometry](refined/large/light/context-control.tsv) |

## Component mapping

| Shared component | Released classes |
| --- | --- |
| `ChatHeader` | `.fm-ph`, `.fm-ph-t`, `.popover-header`, `.popover-chat-title` |
| `Transcript` | `.message-list`, `.popover-transcript`, `.message-surface`, `.message-footer`, `.message-copy-button` |
| `Field` and `ComposerMeta` | `.fm-comp`, `.composer-input-shell`, `.agent-composer`, `.composer-field`, `.composer-panel-meta`, `.composer-controls`, `.composer-model-chip`, `.composer-action`, `.conversation-context-meter` |
| `ComposerMenu` | `.composer-model-menu`, `.composer-command-menu`, `.composer-model-provider`, `.composer-model-options`, `.composer-context-bar` |
| `WorkSteps` | `.work-steps-summary`, `.work-step`, `.work-step-verb`, `.work-step-target.file` |
| `WorkQuestion` | `.work-question`, `.work-question-field > small`, `.work-question label`, `.work-question textarea`, `.work-primary-button` |
| `ChildChatRow` | `.child-work-row`, `.child-row-title`, `.child-breadcrumb` |
| `ChatPicture` | `.generated-image`, `.generated-image-loading` |

The gallery example accepts `--chat` with the existing `--dark` and `--large`
appearance switches. [Standard dark](gallery/dark-1.png) · [Standard light](gallery/light-1.png) ·
[Large dark](gallery/dark-1.2.png) · [Large light](gallery/light-1.2.png)

## Reproduce

Build the Rust desktop, Engine, and CLI in one directory. Set `VISUAL_RELEASE`
to the extracted executable, `VISUAL_RUST` to the candidate, and
`VISUAL_OPENBOX` and `VISUAL_XDOTOOL` to the local tools when needed.
The harness launches with private HOME and XDG directories, Xvfb, and D-Bus.

```sh
for text_size in standard large; do
  benchmarks/native/visual/run.sh --text-size "$text_size" --measure-chat \
    --state worker-chat --state worker-chat-media --state worker-chat-header \
    --state chat-menu --state message-suggestions --state model-picker \
    --state context-control --state agent-popover --state agent-model-picker \
    --state older-chat --state older-chat-steps
done
```

`--measure-chat` saves computed style and DOM bounds from the running release
alongside its raw captures. The geometry comparison still uses the checked-in
tolerances and AT-SPI bounds.

Child Chats use the released Connected Folder fixture and the native
Engine delegation journey. Build the `window-smoke` example next to the Rust
desktop, then capture the four appearance combinations under an unused
output directory in `target/`.

```sh
/usr/bin/python3 benchmarks/native/product-parity/ui-chat/capture-child.py target/chat-child-pairs
```

## Qualification

The latest workspace check, geometry lint, and GPUI patch drift check passed.
The isolated Engine protocol executable passed after the first workspace run
exceeded its 15-minute isolation limit. The complete Desktop, Host, and
Platform crate suites passed against the final product revision `63dad68b`.

The X11 Agent frame was 400 × 560 at (1028, 46) in all four appearance
combinations. Escape dismissed it in the native window journey. Child Chats,
Chat focus, the 2,000-message transcript, pointer and accessible questions,
and Worker model customization passed their focused journeys. The transcript
navigation retry passed. The separate Settings Controls AT-SPI retry passed
attachment removal, model selection, context disclosure, and recorded steps.
The final Picture and Request Work Steps journeys passed. The rich-link
journey followed the linked files and reached its code-copy assertion, where
the **Copied** label remained unverified. The Worker fixture timed out looking
for its 1280 × 800 client window. Accessibility Smoke still expects the old
**Search** name after the toolbar moved the field in place.

The full AT-SPI sweep had 19 passes and six failures on the first attempt.
The Settings Controls retry recovered one. File-list and window assertions
remain open in Dialogs, Folder Tabs, Listing Details, and New Window Position.
Request Work also remains open after its retry could not find the fixture Chat.

### Qualification after the backend merge

On `c6774920`, which merges `a0012dfc`, formatting, the workspace check,
the geometry lint, and the vendored GPUI drift check passed. The resumed
run used `CARGO_PROFILE_DEV_DEBUG=line-tables-only` and
`CARGO_PROFILE_TEST_DEBUG=line-tables-only`.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --workspace --locked --offline -j 2 --no-fail-fast
```

The workspace run reported 655 passing tests and 21 ignored tests. The
Engine protocol target hit the Wayland helper's 128 MiB size limit because
its fixture copies the running executable. The exact test build was
177,724,136 bytes. Removing debug sections from a disposable copy reduced
it to 93,084,864 bytes. The complete Engine protocol executable passed in
a fresh Xvfb and D-Bus session using that copy.

Child Chats, the Agent popover, and accessible questions passed their
post-merge window journeys. The Standard dark Worker replay recorded both
answers on the original turn in both apps. The visual report found a 15.9%
whole-window match and 159 selected element violations. The largest measured
deltas were file-table cell widths. The two captures also contained different
drive inventories. The published pair crops to the Chat pane.
[Chat pane pair](resumed/standard/dark/worker-chat-pair.png) ·
[0.4.1 answers](resumed/standard/dark/worker-question-release.json) · [Rust answers](resumed/standard/dark/worker-question-rust.json)

### Qualification after the Settings merge

The branch includes `26258a83`, the Settings merge `87190641`, the
vendor hygiene merge `ca566a08`, and the File List merge `7c9b69c8`.
The four-appearance captures preceded the vendor and File List merges.
The two full X11 sweeps emitted all 44 pairs at Standard (1.0) and Large
(1.2). Every pair places 0.4.1 on the left. The published images crop to
the Chat or popover under review. The harness scores use the full window.
[Capture provenance and executable hashes](final/capture-provenance.json) ·
[Per-state scores and Chat bounds](final/metrics.tsv)

| State | Standard before (dark / light) | Standard after (dark / light) | Large after (dark / light) |
| --- | ---: | ---: | ---: |
| Worker Chat | 8.6% / 8.6% | 21.1% / 21.1% | 21.6% / 21.6% |
| Message suggestions | 11.8% / 11.8% | 30.5% / 30.5% | 29.9% / 29.9% |
| Model picker | 10.5% / 10.5% | 26.6% / 26.6% | 26.0% / 24.9% |
| Context control | 9.9% / 9.9% | 26.2% / 26.2% | 25.0% / 25.0% |
| Agent popover | 8.7% / 8.6% | 25.0% / 25.0% | 24.5% / 24.2% |

The strict gate reported 2,770 selected element violations at Standard
and 2,798 at Large across the full sweeps. The largest deltas came from
file-table accessibility bounds. Chat also has outstanding differences.
The released model picker exposes **Pi default** with this fixture. Its
additional provider heading and row place **Field Notes Model** 60 px
above Rust at Standard. The closed historical step chip is 7 px higher
in Rust than in 0.4.1 at Standard. The geometry files record these
differences alongside the matched composer controls and header button.

The focused dark Standard recheck after the File List merge captured all
five primary states and reported 507 selected element violations.
Whole-window match scores were 34.3% for Worker Chat, 46.7% for message
suggestions, 39.6% for the model picker, 40.4% for Context, and 37.2% for
the Agent. Both apps completed the live Worker answers. The Copy Message
controls still had position differences as large as 91 px.
[Scores and counts](final/integrated-dark/metrics.tsv) ·
[Worker](final/integrated-dark/worker-chat-pair.png) ·
[Suggestions](final/integrated-dark/message-suggestions-pair.png) ·
[Models](final/integrated-dark/model-picker-pair.png) ·
[Context](final/integrated-dark/context-control-pair.png) ·
[Agent](final/integrated-dark/agent-popover-pair.png)

The final Worker recheck reported 292 selected element violations at
Standard and 290 at Large. The short question heading stays on one line
at Standard, and the answer placeholder starts at the top left at both
sizes. In both Large pairs **Send Answer** starts at (1157, 738) and is
122 px wide. The accessible height differs by 1 px. At Standard the
Rust answer button is 34 px higher in the transcript. The Rust answer
field is wider and the released textarea shows a resize grip.

The Worker title ellipsizes beside the disclosure arrow. **Rename…**
in the Chat actions menu differs by at most 1 px at Standard and has
identical bounds at Large. The model trigger points down, the Stop glyph
is outlined, and the Agent's disabled Send arrow stays visible.

Both apps completed the typed and offered answers in the full sweeps.
The final Large dark 0.4.1 repeat captured the question and timed out
waiting for the follow-up. Its attached continuation receipt comes
from the full sweep. Rust completed both answers in all four final
rechecks.

Formatting, geometry lint, the workspace check, strict Clippy, and the
complete workspace test suite passed again after the File List merge.
That run reported 662 passing tests, 21 ignored tests, and 34 successful
standalone Engine protocol checks. Development builds used
`CARGO_PROFILE_DEV_DEBUG=line-tables-only`. Test builds left
`CARGO_PROFILE_TEST_DEBUG` unset, producing a 95,311,744-byte Engine
protocol executable. [Build and test commands](final/checks.tsv)

All 25 AT-SPI walks passed. The checks covered Chat rename and creation,
transcript links, model selection, Context disclosure, Work checklists,
delegated questions, and saved continuations. [AT-SPI results](final/atspi.tsv)

Seventeen of the 18 selected window journeys passed. The integrated
window smoke exposed a duplicate hover style on the Search action that
asks a Worker. The smoke and all 147 enabled Desktop tests passed after
the fix. The standalone Worker replay reached the host session but
could not map its Workshop window in private Xvfb. Its diagnostic frame
was blank. The separate paired Worker journeys and AT-SPI Chat walks
completed. [Window journey results](final/window-journeys.tsv)

The Child Chat pairs compare the same surfaces in two fixtures. 0.4.1
opens **Compare Prices** from its built-in contractor estimates Chat.
Rust opens **Compare Prices** and its nested **Tax Detail** question from
a real Engine delegation. The pair crops show the breadcrumb, read-only
transcript and answer controls. The fixture wording and hierarchy differ.
In all four Rust journeys one answer resumed the nested turn and Back
returned one level at a time.

### Optimized 100,000-file trials

The paired performance run isolates this lane by comparing optimized
`ca566a08` and `c2f4cb99`. The File List merge `7c9b69c8` landed
after those revisions were selected. Both builds used the same release
profile with one Cargo job. The driver alternated order across three
pairs, used fresh private displays and profiles, and used eight wheel
detents per scroll trial. Stationary CPU samples ran for 30 seconds.
[Raw paired samples and binary hashes](final/release-motion.json)

| Measurement | Baseline median | Chat median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to changed filename pixels | 24.937 ms | 25.906 ms | +0.969 ms |
| Icons wheel to changed filename pixels | 25.005 ms | 24.993 ms | +0.026 ms |
| Stationary desktop CPU | 0.500% | 0.400% | −0.067 pp |
| Stationary Engine CPU | 0.067% | 0.033% | 0.000 pp |

The paired List shifts ranged from −0.277 to +1.581 ms. The driver polls
for changed pixels every 8 ms. These samples show a small increase in
the List median and lower stationary desktop CPU. Three pairs give a
descriptive comparison at this polling resolution.

A separate three-pair run held a real fixture Worker turn open for each
30-second sample. Desktop CPU was 202.331% on the baseline and 201.664%
with the Chat changes, with a median paired shift of −0.667 percentage
points. Engine CPU was 0.300% and 0.333%, with a paired shift of +0.033
points. CPU is expressed as a percentage of one logical core. The Worker
desktop shifts ran from −2.967 to +3.168 points.
[Raw waiting-Worker samples](final/release-worker-idle.json)

## Paired screenshots

| State | Standard dark | Standard light | Large dark | Large light |
| --- | --- | --- | --- | --- |
| Worker Chat | [Pair](final/standard/dark/worker-chat-pair.png) | [Pair](final/standard/light/worker-chat-pair.png) | [Pair](final/large/dark/worker-chat-pair.png) | [Pair](final/large/light/worker-chat-pair.png) |
| Worker pictures and links | [Pair](final/standard/dark/worker-chat-media-pair.png) | [Pair](final/standard/light/worker-chat-media-pair.png) | [Pair](final/large/dark/worker-chat-media-pair.png) | [Pair](final/large/light/worker-chat-media-pair.png) |
| Worker title and Chat switcher | [Pair](final/standard/dark/worker-chat-header-pair.png) | [Pair](final/standard/light/worker-chat-header-pair.png) | [Pair](final/large/dark/worker-chat-header-pair.png) | [Pair](final/large/light/worker-chat-header-pair.png) |
| Chat rename control | [Pair](final/standard/dark/chat-menu-pair.png) | [Pair](final/standard/light/chat-menu-pair.png) | [Pair](final/large/dark/chat-menu-pair.png) | [Pair](final/large/light/chat-menu-pair.png) |
| Message suggestions | [Pair](final/standard/dark/message-suggestions-pair.png) | [Pair](final/standard/light/message-suggestions-pair.png) | [Pair](final/large/dark/message-suggestions-pair.png) | [Pair](final/large/light/message-suggestions-pair.png) |
| Worker model picker | [Pair](final/standard/dark/model-picker-pair.png) | [Pair](final/standard/light/model-picker-pair.png) | [Pair](final/large/dark/model-picker-pair.png) | [Pair](final/large/light/model-picker-pair.png) |
| Context control | [Pair](final/standard/dark/context-control-pair.png) | [Pair](final/standard/light/context-control-pair.png) | [Pair](final/large/dark/context-control-pair.png) | [Pair](final/large/light/context-control-pair.png) |
| AmpleFile Agent | [Pair](final/standard/dark/agent-popover-pair.png) | [Pair](final/standard/light/agent-popover-pair.png) | [Pair](final/large/dark/agent-popover-pair.png) | [Pair](final/large/light/agent-popover-pair.png) |
| Agent model picker | [Pair](final/standard/dark/agent-model-picker-pair.png) | [Pair](final/standard/light/agent-model-picker-pair.png) | [Pair](final/large/dark/agent-model-picker-pair.png) | [Pair](final/large/light/agent-model-picker-pair.png) |
| Historical Chat, folded | [Pair](final/standard/dark/older-chat-pair.png) | [Pair](final/standard/light/older-chat-pair.png) | [Pair](final/large/dark/older-chat-pair.png) | [Pair](final/large/light/older-chat-pair.png) |
| Historical Chat, expanded | [Pair](final/standard/dark/older-chat-steps-pair.png) | [Pair](final/standard/light/older-chat-steps-pair.png) | [Pair](final/large/dark/older-chat-steps-pair.png) | [Pair](final/large/light/older-chat-steps-pair.png) |
| Child Chat | [Pair](final/standard/dark/child-chat-pair.png) | [Pair](final/standard/light/child-chat-pair.png) | [Pair](final/large/dark/child-chat-pair.png) | [Pair](final/large/light/child-chat-pair.png) |
| Child Chat question | [Pair](final/standard/dark/child-chat-question-pair.png) | [Pair](final/standard/light/child-chat-question-pair.png) | [Pair](final/large/dark/child-chat-question-pair.png) | [Pair](final/large/light/child-chat-question-pair.png) |

## Downloads

All packages were downloaded directly and extracted under the lane's
`target/` directory. [AmpleFile release RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm) · [Fluent UI Icons archive](https://registry.npmjs.org/@fluentui/react-icons/-/react-icons-2.0.333.tgz) · [Fedora 44 package mirror](https://nnenix.mm.fcix.net/fedora/linux/releases/44/Everything/x86_64/os/Packages/)

The rich-link OCR journey used the extracted Fedora Tesseract executable.
[Fedora Tesseract package](https://packages.fedoraproject.org/pkgs/tesseract/tesseract/fedora-44-updates-testing.html) · [Downloaded RPM](https://dl.fedoraproject.org/pub/fedora/linux/updates/44/Everything/x86_64/Packages/t/tesseract-5.5.4-1.fc44.x86_64.rpm)

| Package and version | License | SHA-256 |
| --- | --- | --- |
| AmpleFile 0.4.1-1 | MIT | `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c` |
| Fluent UI React Icons 2.0.333 | MIT | `5e2b66658efed7583d84dd83930f99ee347590364b71f786f71380f336d5d1f8` |
| openbox 3.6.1-30.fc44 | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| openbox-libs 3.6.1-30.fc44 | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| xdotool 3.20211022.1-10.fc44 | LicenseRef-Callaway-BSD | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` |
| libxdo 3.20211022.1-10.fc44 | LicenseRef-Callaway-BSD | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` |
| imlib2 1.12.5-2.fc44 | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |
| libXmu 1.2.1-5.fc44 | MIT-open-group AND SMLNJ AND X11 AND ISC | `2810116564da08ab75c8ff275ee2ffba2d20a200ac674a5e90bfdb85c39d0510` |
| startup-notification 0.12-33.fc44 | LGPL-2.0-or-later AND MIT | `6d099369affd42841472df5280d3e63027f85e2ef7b58a6a20cc222461ab960b` |
| Tesseract 5.5.4-1.fc44 | Apache-2.0 | `8b23290fbe9683dd87ec0239bfa5c4322081da4c52c64a6a4b31102db0b2e0c7` |
