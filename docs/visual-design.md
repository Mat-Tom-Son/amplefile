# AmpleFile visual system

## Brand

The AmpleFile mark is Manila, a manila folder with a Signal dot for the Worker.
Its masters live in [desktop/assets/brand](../desktop/assets/brand/). The native
window, tour, and packaged icons use AmpleFile artwork. The interface palette
is independent of the brand colors.

## Color and typography

The native [appearance module](../crates/amplefile-desktop/src/appearance.rs) and
[theme tokens](../crates/amplefile-desktop/src/appearance/theme.rs) resolve the
window, sidebar, panel, card, text, border, and button colors. Settings and the modal dialogs take their colors from the same roles. Original uses a
white window and light gray sidebar in Light and a charcoal window and lighter
sidebar in Dark. The Linux title bar takes the application palette's surface,
text, and outline. File and Settings content use the file-manager palette
mapping, including the dark card and button mixes. A focused file selection uses `#0a64d6` with white text at
the default accent setting. Selection has a gray treatment when the listing
loses focus.

**App Font → Default** follows the available desktop UI font on Linux. The
native bundle includes Inter Variable. **Text Size** scales labels and rows,
with 13px interface text at Standard. **Reading Font** applies to Chat prose.
See [Application appearance](application-appearance.md) for preference storage
and the read-only migration path.

Use Title Case for labels and status words and sentence case for hints,
notices, and errors. Write Connected Folder, Worker, and AmpleFile Agent in
both labels and prose. Align nearby controls and make room for larger text
before adding new spacing or text styles.

## Window and Settings

The [file manager window](product-model.md#the-file-manager-window) places its
sidebar beside the file listing and its Info, History, and Chat panel. Color
and symbol identify the Connected Folder that owns the content. List, Icons,
Search, Trash, Recents, and Info use the released file window’s folder shapes
and type badges. The native file chooser uses vscode-icons file-type artwork.
Connected Folder symbols come from Fluent System Icons. About → Icon Credits
lists the projects and licenses.

The [shared controls](../crates/amplefile-desktop/src/controls.rs) provide
hover and press feedback. The file listing and Settings share a 10px overlay
scrollbar with a 42px minimum thumb. It appears near the edge, during
scrolling, and while its content has focus. Unselected shared toolbar icon
buttons are flat at rest. Text actions keep a visible shape. The Linux title
bar reads the desktop's window-control order.

Settings opens inside its owning file window and blocks input behind it. The
dialog is capped at 880×640 and uses a side rail for its sections at desktop
widths. At narrower widths the rail is horizontal. The current section
scrolls independently. AI Providers places AI Agent Apps above Image Providers
and opens the image-key field below its row. AI Models groups the Worker Model
and AmpleFile Agent above Connected Folders and the Image Model. Each
Connected Folder can follow the Worker Model or use its own choice. Automations
shows details beside the selection and starts with Limits collapsed.

## Motion

The [native motion module](../crates/amplefile-desktop/src/motion.rs) contains
the shared timing and easing. Modal entrance fades the backdrop over 180ms
and rises the dialog 8px over 260ms. Closing the last modal fades its
backdrop over 150ms. Settings pages rise 4px over 180ms with a fade.
Reduced motion skips these effects. The panel transitions between
Info and Chat, and expanded Chat branches and Worker receipts use the same
timing module.

## Connected Folder appearance

**Customize Connected Folder** edits one Connected Folder's identity and
keeps the Worker's model, instructions, Role, and Smart Search in the same
surface. Its appearance stays in the app's personal state. The appearance
proposal format, validation, and undo behavior are in
[Connected Folder customization](connected-folder-customization.md).

## Visual acceptance

Exercise the window and every Settings section in both themes. Compare
screenshots at the same desktop size and use a narrow window to check that
controls remain reachable. Check keyboard focus, scroll position, disabled
controls, and errors with the corresponding real action or saved state. Use
a native desktop session when checking its fonts, title-bar preferences, or
accessibility settings.
