# Native guided tour

The guided tour runs in the file manager. A fresh profile can create an ordinary folder in Documents, select and open it, and connect it through the same receipted action as Info. Settings → About → Take the Tour replays it. The AI Agent Apps step renders the same provider status and setup actions as Settings. Its searchable Worker Model control saves the same global default that Settings → AI Models uses. The highlighted region follows the bounds of the actual GPUI control.

## Tour checks

Run `xvfb-run -a -s '-noreset -screen 0 1280x800x24' dbus-run-session -- target/debug/examples/window-smoke --tour-display "$empty_tour_evidence"`. Use an empty evidence directory, Openbox, Tesseract, xdotool, ImageMagick, and the Linux AT-SPI registry. Set `AMPLEFILE_PILOT_OPENBOX` to the private window manager launcher if needed.

The test opens the actual native desktop and Engine on a private display, presses keys, reads the real AT-SPI tree and captures rendered windows. It checks Escape on first launch, persistence across Quit and relaunch, About replay, actual folder creation and registration, preservation of a sibling file, expansion of Other AI Agent Apps, and the shorter returning-user tour. An inline Install click routes the documented Claude installer to a private terminal double, which records the script without executing it. After a fixture harness appears on the isolated PATH, Check Again updates its row to Ready. Search and Return in the inline chooser save the selected Worker Model. The test checks both the Engine preference and the rendered 744 × 460 window. The fixture has no live credentials. The released Chromium LevelDB completion key is covered separately by `cargo test -p amplefile-desktop released_completion_uses_the_product_origin`.

## Worker message-box shortcut

Run `xvfb-run -a -s '-noreset -screen 0 1280x800x24' dbus-run-session -- target/debug/examples/window-smoke --chat-focus-display "$empty_chat_evidence"`. This test opens two genuine saved Worker Chats and suspends only the Engine child it launched. The visible file window switches Chats while the Engine is paused. With the actual typed draft painted and the Send action exposed, the test presses Return twice, resumes the child and checks the host turn records and both portable logs. It then presses Ctrl+L in the already-front Chat, types another message and presses Return immediately. The UI and Engine use their normal entry points and an isolated Claude protocol fixture.


## Installed Fedora comparison

The released screenshots come from the installed Fedora 0.4.1 RPM, launched with a private profile on Xvfb/Openbox. The test opened the real first-launch UI, clicked Start Tour and Make the Folder, double-clicked the selected folder, connected it, and advanced into the AI step. The second release profile advertised the isolated Claude protocol fixture. Both applications use their own system accent selection and window chrome. After a 744 × 460 X11 resize request the release rendered at 1100 × 760; GPUI accepted 744 × 460. The narrow captures show those actual dimensions.

| State | Installed Fedora 0.4.1 | Native GPUI |
| --- | --- | --- |
| First launch | [Opening](released/opening.png) | [Opening](tour-opening.png) |
| No account | [AI Agent Apps](released/ai-agent-apps.png) | [AI Agent Apps](tour-provider-control.png) |
| Model chooser | [Saved model list](released/model-chooser.png) | [Filtered model list](tour-inline-model-chooser.png) |
| Narrow window | [Released](released/narrow.png) | [Native](tour-ready-narrow.png) |

The separate [Niri account check](../../engine/linux-niri-codex-tour.png) used the existing ChatGPT login with the released managed Codex executable and rendered the native tour row and GPT-6.2-Sol choice. No model request was sent in that check.
