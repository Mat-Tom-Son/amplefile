# Baseline and branch comparison

These are the seven AT-SPI walks and 19 window journeys that failed in
the earlier gate. Each case ran on the baseline and the branch in separate
disposable profiles and Xvfb sessions, one at a time. Both builds used Cargo
dev line tables and `-j 2`. Both runs used the merged launchers and Python
drivers, including the updated Dialogs row lookup. The compiled Rust examples
came from their respective revisions. The incoming menu merge updated the
Background Menu and Open With examples.

The baseline is `92d6aee9`. The branch binary was built at `9dfbcfdd`,
with `codex/rust-rebuild` at `0562a0f2` merged in. The eject reference
uses the extracted Linux 0.4.1 executable. [Candidate build hash](provenance.json)

## AT-SPI walks

| Walk | Baseline | Branch | Error |
| --- | --- | --- | --- |
| `dialogs` | Pass | Pass | |
| `settings-controls` | Fail | Fail | `AssertionError: table row 'Parity note.txt': None` |
| `ordinary-notice` | Pass | Pass | |
| `folder-tabs` | Pass | Pass | |
| `listing-details` | Fail | Fail | `AssertionError: list item 'Sized': None` |
| `new-window-position` | Fail | Fail | `AssertionError: both file windows paint Downloads: None` |
| `request-work` | Fail | Fail | `AssertionError: button 'Actions for Brief Review in Workshop': None` |

## Window journeys

| Journey | Baseline | Branch | Error |
| --- | --- | --- | --- |
| `window-smoke` | Fail | Fail | Missing `appearance` in the real accessibility tree |
| `window-file-navigation` | Fail | Fail | Missing `Folder shortcut` in the real accessibility tree |
| `window-file-window` | Fail | Fail | Missing `10,000+ items` in the real accessibility tree |
| `window-background-menu` | Fail | Pass | Baseline: missing `Documents contents` in the real accessibility tree |
| `window-open-with` | Fail | Pass | Baseline: missing `Estimate.pdf` in the real accessibility tree |
| `window-archives` | Fail | Fail | Missing `blueprint.txt` in the real accessibility tree |
| `window-watch` | Fail | Fail | Missing `Sample.png` in the real accessibility tree |
| `window-rich-links` | Fail | Fail | Missing `Link Workshop contents` in the real accessibility tree |
| `window-setup` | Fail | Fail | Missing `Setup Workshop contents` in the real accessibility tree |
| `window-pictures` | Fail | Fail | Missing `Verified fixture.png` in the real accessibility tree |
| `window-eject-loop` | Pass on retry | Pass | The first baseline `sfdisk` timed out during a Btrfs transaction stall, before the app launched. |
| `window-eject-loop-reference` | Pass | Pass | Both runs launched Linux 0.4.1. |
| `window-recorder` | Fail | Fail | Set Up for Me and Organize: missing `Setup Workshop contents` in the real accessibility tree |
| `window-recorder-setup` | Fail | Fail | Set Up for Me and Organize: missing `Setup Workshop contents` in the real accessibility tree |
| `window-recorder-pictures` | Fail | Fail | Verified generated pictures: missing `Verified fixture.png` in the real accessibility tree |
| `window-dialog-motion` | Pass | Pass | |
| `window-pointer-feedback` | Pass | Pass on retry | The original branch run hit `Timeout at composer text cursor` at the driver's fixed pointer position. |
| `window-file-undo` | Pass | Pass | |
| `window-file-undo-burst` | Pass | Pass | |

The loop inventory was empty before and after the eject runs. The successful
native and release fixtures both mounted FAT and ext4, exercised the busy
eject path, then verified that both mounts and the loop device were gone.

The Pointer Feedback driver now locates the selected file's composer by
its `Work on this file` accessibility label. Its cursor checks passed in
both themes on the same baseline and branch executables used for the first
comparison. The original fixed point was outside the entry after aligning
the Info composer with 0.4.1.

## After merging `aa1a9a04`

The candidate at `3006aac3` includes the accessibility driver corrections
from the incoming backend merge. Settings Controls, Listing Details,
New Window Position and Request Work passed. Window Smoke, File Navigation,
File Window, Archives, Watch, Rich Links, Setup, Pictures, Recorder Setup,
and Recorder Pictures passed. Pointer Feedback and the native eject check
also passed on this build.

The aggregate Recorder timed out once waiting for Light appearance to save.
On the same binary, the standalone Window Smoke passed that step and the
aggregate Recorder passed all nine scenarios in a fresh session. All 17
post-merge checks had a passing result.
