# Linux Worker Chat layout

The three 320 px panes show the same portable conversation on independent private X11 desktops. The first is the installed Linux 0.4.1 release, the second is Rust build `98769f632461`, and the third is the repaired native window. The screenshots use their original scale. Each pane starts directly below its window title bar.

![Linux release, prior Rust build and updated Rust build](comparison.png)

Resizing the open Rust conversation reflows the existing message. At 270 px its ending requires vertical scrolling. The check read the nested word “typefaces” and the ending “documented settings” from the captured viewport at each width.

![Same conversation at 270, 320 and 500 pixels](pane-widths.png)

The installed release uses Noto Sans for its sidebar and Chat. On this system GPUI resolved normal and bold Noto Sans to the same face, while Cantarell had separate faces. Normal UI and reading text keep their selected family. Markdown emphasis uses an installed bold face when Linux cannot provide the selected weight.

## Regression checks

- In the app, double-clicking “Blueprint” copied that word. A drag across four list items copied the selected excerpt. The message footer’s Copy action copied the complete original Markdown, including its URL.
- Opening the title menu, using Back to Info and reopening the sidebar Chat preserved the conversation. The private child-Chat journey followed two levels, answered the child question, and returned one level at a time. It also displayed the provider-native reviewer’s own steps.
- A deterministic local Codex app-server peer emitted individual deltas through the real engine. The Worker showed a partial response before completion and the final formatted answer was persisted in the conversation.
- The native long-Chat regression opens 2,000 messages, copies visible text at successive wrapped and nested bullet rows, moves Home, copies the first prompt, and returns to the last message with End. Run `cargo build --locked -p amplefile-desktop --bin amplefile-desktop --example window-smoke` and then `target/debug/examples/window-smoke --long-chat` on Linux with the repository’s X11 test dependencies. The reported selection time includes screen inspection and simulated mouse gestures.

The native Chat uses one Markdown document for paragraphs, lists, headings, quotes, tables, fenced code, images and link definitions. File links, external links and text selection share the layout used to paint each cell or paragraph. Fenced code keeps its literal text and syntax highlighting. Each block has its language name and a Copy action. Plain Text and Markdown wrap, while wide code in other languages and wide tables scroll horizontally within the reply.

The [mixed reply capture](rich-reply.png) shows the end of a second streamed Worker reply with a quote, table and Rust code. At the bottom of a short transcript, the window follows the rendered text through its final asynchronous layout and on reopening. A separate turn ran while the reader scrolled up to the first prompt. The first prompt and same visible list rows remained in place through completion.

## Connected Folder files in Worker prose

The [file-link capture](file-links.png) shows a click on “the project notes” opening the containing folder and selecting the actual file, `reports/Plan Notes.md`, while the Chat stays open. A plain filename selected a top-level file. The inline-code mention `budget.txt` selected the unique nested `reports/Budget.txt` despite the case difference. Dragging across a link copied the selected characters.

The same fixture contained an ambiguous basename, a nonexistent file, a hidden directory, and symlinks. None acquired an active link. After another `BUDGET.txt` was added, clicking the previously active mention removed its link and kept the existing selection. The core resolver test exercises nested Connected Folder ownership and replacement by a symlink between resolution and click. The desktop candidate test covers punctuation, relative destinations, percent encoding and external URLs.

## Connected Folder files in a table and a code sample

Private Worker replies on both builds contained a two-column table, a fenced snippet with a real filename, a quote, an image link and a reference definition. The native fixture also includes a wider table and a second line of fenced code. The installed Linux 0.4.1 window selected the unique nested `reports/budget.csv` when its inline-code mention in the table was clicked. The fenced `minutes.txt` had no link, and the reference label “Forecast” with a percent-encoded path and line fragment displayed as plain text. [Installed Linux window observations](linux-release-table-link.json)

The prior Rust package `linux-native-c0f8eb99473d` kept the Chat open but failed the first file-selection assertion. The updated native window selected `reports/Plan Notes.md` when “Forecast” was clicked, selected `reports/budget.csv` from the second cell, and selected `minutes.txt` from the quoted link. The fenced filename, missing file and ambiguous name preserved the existing selection. Introducing a second `budget.csv` before clicking the previously active link also preserved it. Dragging across both table cells copied the two labels separated by a tab. Dragging across two fenced lines copied just the selection. The block’s Copy action copied its full literal text, including indentation, trailing spaces and a final newline, and temporarily displayed “Copied”. The message footer copied the complete original Markdown, including both tables, fences and the reference definition. [Code Copy feedback](copied-code.png) [Native window observations](rich-file-links.json)

The table click selected the same file with the inspector at both widths. In the 270 px pane, scrolling the wider table horizontally revealed the right-aligned “Appendix” link. Clicking it selected `reports/appendix.md`. [320 px pane](table-file-reveal.png) · [270 px pane](table-file-narrow.png) · [Scrolled table](table-file-scrolled.png)

On Linux with the desktop build and X11 test dependencies available, run the regression on a private display and accessibility bus. The scenario creates a disposable Connected Folder and profile under the evidence directory.

```sh
cargo build --locked -p amplefile-desktop --bin amplefile-desktop --example window-smoke
cargo build --locked -p amplefile-host --bin amplefile-engine
evidence=$(mktemp -d)
runtime=$(mktemp -d)
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u AT_SPI_BUS_ADDRESS \
    XDG_SESSION_TYPE=x11 XDG_RUNTIME_DIR="$runtime" \
    xvfb-run -a -s '-noreset -screen 0 1440x900x24' dbus-run-session -- \
    target/debug/examples/window-smoke --rich-links-display "$evidence"
```
