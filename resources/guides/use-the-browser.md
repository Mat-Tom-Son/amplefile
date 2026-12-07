# Use the built-in browser

Open a page or choose its tab id from `browser_tabs`. The Chat remembers that tab across turns. A pop-up has its own tab id and lists its opener.

Use `browser_read` with `mode: "text"` for words, or `structure` for controls and refs. For an embedded form, read the listed `frame` and use its refs. For a PDF, read `mode: "pdf"` and continue with the next page number. Use a viewport screenshot for layout or a visual target.

If a ref is covered, scroll or close the named overlay and read the page again. Wait for a control with `browser_wait`, a CSS selector or ref, and `state: "visible"` or `"enabled"`. Then check what changed after the action.

Use `browser_dialog` to accept or dismiss a JavaScript alert, confirmation, or prompt listed in `browser_tabs`. If your action leaves or closes a page that asked to stay, the action runs immediately and its result tells you the page had asked. Site permission questions need the person. If a script’s outcome is uncertain, inspect the page before trying it again.
