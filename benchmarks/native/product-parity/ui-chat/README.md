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

## Component mapping

| Shared component | Released classes |
| --- | --- |
| `ChatHeader` | `.fm-ph`, `.fm-ph-t`, `.popover-header`, `.popover-chat-title` |
| `Transcript` | `.message-list`, `.popover-transcript`, `.message-surface`, `.message-footer`, `.message-copy-button` |
| `Field` and `ComposerMeta` | `.fm-comp`, `.composer-input-shell`, `.agent-composer`, `.composer-field`, `.composer-panel-meta`, `.composer-controls`, `.composer-model-chip`, `.conversation-context-meter` |
| `ComposerMenu` | `.composer-model-menu`, `.composer-command-menu`, `.composer-model-provider`, `.composer-model-options`, `.composer-context-bar` |
| `WorkSteps` | `.work-steps-summary`, `.work-step`, `.work-step-verb`, `.work-step-target.file` |
| `WorkQuestion` | `.work-question`, `.work-question label`, `.work-question textarea` |
| `ChildChatRow` | `.child-work-row`, `.child-row-title`, `.child-breadcrumb` |
| `ChatPicture` | `.generated-image`, `.generated-image-loading` |

The gallery example accepts `--chat` with the existing `--dark` and `--large`
appearance switches.

## Reproduce

Build the Rust desktop, Engine, and CLI in one directory. Set `VISUAL_RELEASE`
to the extracted executable, `VISUAL_RUST` to the candidate, and
`VISUAL_OPENBOX` and `VISUAL_XDOTOOL` to the local tools when needed.
The harness launches with private HOME and XDG directories, Xvfb, and D-Bus.

```sh
for scale in 1.0 1.2; do
  benchmarks/native/visual/run.sh --text-scale "$scale" --measure-chat \
    --state worker-chat --state message-suggestions --state model-picker \
    --state context-control --state agent-popover
done
```

`--measure-chat` saves computed style and DOM bounds from the running release
alongside its raw captures. The geometry comparison still uses the checked-in
tolerances and AT-SPI bounds.

## Downloads

All packages were downloaded directly and extracted under the lane's
`target/` directory. [AmpleFile release RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm) · [Fluent UI Icons archive](https://registry.npmjs.org/@fluentui/react-icons/-/react-icons-2.0.333.tgz) · [Fedora 44 package mirror](https://nnenix.mm.fcix.net/fedora/linux/releases/44/Everything/x86_64/os/Packages/)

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
