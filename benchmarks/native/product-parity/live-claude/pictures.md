# Claude Code picture steps

BE-ENG-113 meets the same-step check. Live Claude Code called the real
AmpleFile `generate_image` MCP tool. A scripted Codex app-server peer
supplied the 96 × 36 PNG to the Engine's picture maker. Claude's
`tool_result` carried the stored image ID and metadata, the same result
shape used by the released tool. The reply had one image-bearing
`generate_image` step in both the Engine record and the portable Chat. The
picture step used the originating call ID, and the stored PNG matched the
fixture byte for byte. [Picture receipt](picture.json)

At 1120 × 700, the Rust window painted one picture from the live Worker
Chat. The installed 0.4.1 window also painted one picture after opening
the same saved transcript and PNG in a fresh release profile. This
qualifies the live Claude transport and the two window renders. The Codex
image backend was scripted, and a live ACP picture result remains
unqualified. [Rust Worker window](live-worker-picture.png) · [0.4.1 Worker window](release-worker-picture.png)

## Stored-picture replay

The zero-pixel result was a first-paint failure in the private
software-rendered X11 session. The initial 400 × 560 Agent capture was
entirely black, including its toolbar and transcript. Moving the pointer
inside the window and clicking repainted the same window and exposed
23,450 pink pixels and 23,852 green pixels. The separate live Worker
window also started black, then painted the picture after a resize.
[Black capture](initial-agent-frame.png) · [Painted Agent window](stored-agent-picture.png)

The replay script drives resize and pointer events on both window
activations until it captures a painted frame, then runs the existing
picture assertions. The Agent window painted both verified fixture
colors and zero blue pixels for the tampered image. The Worker Chat's
**Add to Folder** wrote the original PNG bytes. **Show in Files** selected
the file URI, verified from the clipboard. This workaround is limited to
the Xvfb benchmark. The original driver's first-paint assumption is at
`crates/amplefile-desktop/examples/window-smoke/pictures.rs:83`.
[Picture receipt](picture.json)

Build the desktop, Engine and driver together. Run with Openbox, xdotool,
Xvfb, ImageMagick and Mesa's lavapipe available. The script creates a private
profile, X display and D-Bus session.

```sh
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host --bins --example window-smoke
bash benchmarks/native/product-parity/live-claude/replay-stored-picture.sh \
  target/debug/examples/window-smoke target/claude-picture-replay
```
