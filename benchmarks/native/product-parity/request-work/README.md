# Work progress in a Worker Chat

The window journey runs at 1280 × 800 on private Xvfb and D-Bus with a disposable profile. Its Pi protocol fixture holds the parent and child at observable points while the real host admits and settles their turns. The fixture disables automatic continuation to expose **Continue with Saved Results**.

The driver reads the painted checklist, delegated Worker, question, status, continuation detail and selected result file. It uses the pointer to open the Work disclosure, answer in the child’s Chat and continue from the parent’s Chat. The durable request journal confirms one parent continuation and a finished request.

[Window receipt](receipt.json) · [Waiting for a Worker](waiting.png) · [Saved Results ready](ready.png)

Build the desktop, Engine and CLI in the same directory. From the repository root, with the linker path set for the GPUI libraries, run:

```sh
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export PYTHONDONTWRITEBYTECODE=1
env -u WAYLAND_DISPLAY xvfb-run -a -s '-screen 0 1280x800x24' dbus-run-session -- \
  python3 benchmarks/native/product-parity/request-work/journey.py target/request-work-evidence
```

The output directory must be new. The driver uses the XTest libraries, ImageMagick, Pillow and the Tesseract library with English recognition data.

For the no-provider send path, pass `--no-ai` and a new output directory. The driver types a draft, presses Return, sees **Connect Your AI**, dismisses it with Escape and verifies the same draft is still in the composer. The saved transcript remains byte-for-byte identical. [No-provider receipt](no-ai.json)

Pass `--question-card` to drive a structured question through the Claude fixture. The native window shows the Worker, field header, option descriptions and previews. One choice leaves Send Answer disabled. Two choices reach the harness as a single answer. [Question receipt](question-card.json) · [Question in the Worker Chat](question-card.png)

Pass `--steps` to verify the saved reply’s folded summary and its named read step. [Steps receipt](steps.json)

The panel3 steps journey expands a recorded thought, follows the exact read
step link through a disposable desktop opener, and expands the reply’s file
list beyond five files. [Panel3 steps receipt](../panel/panel3/work-steps.json)

Pass `--landing` to read the latest Turn Summary and fill the composer from
its suggested prompt. It checks that filling the composer leaves the saved
conversation unchanged. [Turn Summary receipt](../panel/panel3/turn-summary.json)

Pass `--interrupted-reply` to open a saved interruption and click **Continue**. The fixture supplies the persisted interruption record. The journey checks the real send path and the subsequent reply. [Interruption receipt](interrupted-reply.json)

The default journey also checks the sidebar while the delegated question arrives. Its Working Chats keep their order under the pointer. The Chat with the question rises to the top when the pointer leaves. It types an answer, switches Chats, and checks the draft on return. It verifies that Continue is absent while the child runs or waits, then attempts continuation twice in the first window and again from a second window. The durable journal contains one parent continuation. [Chat attention receipt](attention.json) · [Panel3 Work receipt](../panel/panel3/continued-work.json)

The steps journey also opens the command and the edit separately and reads their captured content. [Step details receipt](step-details.json)

The running continuation paints a quiet note in the transcript. The driver checks the saved note’s message kind and confirms that the host’s continuation payload stays out of the saved conversation.

Pass `--single-choice` to exercise a one-field single-choice harness question. Clicking the option delivers that answer immediately. [Single-choice receipt](single-choice.json)

Pass `--panel-history` to choose History, switch Connected Folders, quit and reopen the file window, then return to Info. [Panel history receipt](panel-history.json)

Pass `--acp-peer PATH` with the Engine’s `harness_protocols` test executable to check Compact Chat against a local Copilot session. The peer withdraws and then advertises the command. The window refuses the first click and the second creates a saved compaction note. [Compaction receipt](compaction.json)

Hovering the disabled Compact Chat control says **This harness does not offer compaction**. [Compaction tooltip receipt](compaction-hint.json)

Pass `--folder-size` to drive the Info panel with ordinary folders. The driver selects a folder and reads its size without clicking a measurement action. [Automatic measurement receipt](automatic-size.json)

The panel3 run starts on an ordinary folder and waits for **Calculate Size**
before looking for its size. It then checks automatic measurement for a
selection, the cache, and the partial and failed reads. [Panel3 Info receipt](../panel/panel3/folder-size.json)

The partial measurement checks **More than 2 items** and the tooltip after an unreadable child is skipped. [Partial size receipt](partial-size.json)

An unreadable folder shows **Couldn’t measure** and **Try Again**. Restoring access and clicking Try Again shows the measured item count. [Retry receipt](retry-size.json) · [Size row](retry-size.png)

After measuring two folders, the driver changes the first folder’s contents while the second is selected. Returning to the first shows its cached size. [Session cache receipt](cached-size.json)

The Info journey also selects a search result and checks its size and the same-folder Versions view. [Search result receipt](search-result-info.json)

Pass `--transcript-navigation` to open a Chat with 2,000 saved replies. Home and End move between the first and last replies without leaving transcript focus. [Keyboard receipt](transcript-keys.json)

The same long-Chat run scrolls away from the reply with the wheel, clicks **Latest**, and verifies that the last reply is visible again. [Latest jump receipt](latest-jump.json)

Pass `--tour` to replay the tour from About in an empty Connected Folder. The Settings step describes the Settings control and offers Done and Skip. The driver checks the rendered step and that the first Tab reaches Skip. [Tour Settings receipt](tour-settings.json)

The Chats step in the tour uses its empty-state copy when there are zero Chats. [Tour Chats receipt](tour-empty-chats.json)

Pass `--first-tour` to check the Standard Folders, the folder creation error, the file row opening the folder, and the Connect This Folder control in Info. After connecting the folder, the journey checks the primary Set Up for Me action. [First tour receipt](../panel/panel3/first-tour.json)

Pass `--customize-model` to choose a second fixture model in the Worker section of Customize. The host’s Worker settings read confirms the saved model. [Customize model receipt](customize-model.json)

Pass `--chat-notice` to dismiss a preparation error, retry its draft, and reopen and recover a Chat whose transcript is temporarily missing. [Chat recovery](../panel/panel4/chat-recovery.json)

Pass `--opening-send` to pause the journey’s Engine during a Chat read. Return submits the draft after the read completes, and the fixture receives one steer on the running turn. [Send during opening](../panel/panel4/opening-send.json)

Pass `--native-child-peer PATH` with the Engine’s `harness_protocols` test executable. The parent shows its Child Chat before its reply, and the nested Child Chat opens a recorded command and edit and receives a native answer. [Child Chat receipts](../panel/panel4/child-chats.json)

Pass `--tour-suggestions` to show a folder’s written suggestion in the Message step. [Tour receipt](../panel/panel4/tour-suggestions.json)
