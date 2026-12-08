# AmpleFile visual system

AmpleFile uses a quiet desktop-tool aesthetic. The interface should feel native, legible, and deliberate before it feels customizable.

## Brand

- The mark is **Manila**: a manila folder with one Signal dot, the Worker. Its sources live in `desktop/assets/brand/` (see its README): flat SVG masters (full, optically redrawn small, and the menu-bar outline), the outlined wordmark and lockup, and the Icon Composer app icon `AmpleFile.icon` with Apple's own exports. `npm run desktop:icons` builds every installed icon, the dark-theme lockup, and the favicons from them; no surface keeps a private or redrawn copy of the mark.
- Brand colors: Manila `#EFCB7E` (folder front), Manila Deep `#D4A14F` (folder back), Ink `#16202B` (lettering), Signal Blue `#1F63D6` (the dot and the i's tittle), and Light `#F4F5F6` (the icon field). They belong to the mark, the website, and launch moments; the interface keeps its own native palette.
- The Original palette uses a white window and gray sidebar in Light and a charcoal window and lighter sidebar in Dark. Active file selection uses `#0a64d6` with white text by default. The native surfaces and accent roles come from [the appearance module](../crates/amplefile-desktop/src/appearance.rs) and [its theme](../crates/amplefile-desktop/src/appearance/theme.rs).
- The app icon and the tour use AmpleFile artwork. The title bar follows the Linux desktop’s window-control order.

## Information hierarchy

- The window is the file manager; see the [product model](product-model.md#the-file-manager-window).
- Selecting a Standard Folder or Connected Folder in the sidebar shows its contents. Below **Drives**, each top-level **Chats** row leads with its Connected Folder’s symbol in the folder’s color, or a plain tinted folder when no symbol is chosen. An activity badge sits at the icon’s lower right. Beside the icon, the detail line under the Chat title shows the colored status first, followed by a middle dot and the folder name, which takes the ellipsis. On hover or focus, the **⋯** button overlays the trailing edge of the text.
- Child Chats sit beneath their parent in the sidebar and the Chat title menu. A neutral branch mark leads each row. Status and model share the detail line, which wraps when space is tight. The tooltip and accessible name include the harness. Working and Question carry color.
- A child opens as a Chat. The header names it, the breadcrumb names its parent, and the metadata shows status, harness, model, and elapsed time when available. The assignment, steps, reply, and question use the same components as a Worker Chat. Both the breadcrumb and the header chevron return one level.
- The contents list the folder's Files. The Worker panel beside them holds **Info**, the Chats a person opens from it, and **History**, with the message box for the folder or file shown.
- Settings opens as a dialog from the **Settings** row at the sidebar's foot: a gear in the sidebar's icon style, at the section headings' inset, with no rule above it or above the update indicator over it. Sign-ins and keys live in Settings → AI Providers; model choices live in Settings → AI Models.

## Iconography

- Use Fluent System Icons for shell navigation, commands, status, and empty states.
- Use regular icons at rest and the matching filled icon for a selected navigation item.
- Use 16px icons for inline actions, 20px for section markers, and no more than 24px for empty states.
- File-type icons use the vscode-icons artwork and matching light variants where available. Connected Folder symbols use the released Fluent System Icons.
- Keep icon-library exceptions limited to those named controls. Connected Folders carry their symbol stamped on their tinted folder. In sidebar Chats the symbol stands alone.
- Connected Folder color may appear as the folder's tint, a small accent, or an active indicator, never as a frame around the application.

## Typography and spacing

- The file window and Settings use the desktop UI font with **App Font: Default**. The app includes Inter Variable for toolkit surfaces. Chat prose follows **Reading Font**. **Text Size** scales labels and rows, with 13px interface text at Standard.
- Headings, navigation, tab labels, menu items, buttons, field labels, options, and status words are Title Case; sentences, hints, placeholders, toasts, and errors are sentence case. **Connected Folder** is capitalized everywhere, in labels and in sentences, like **Worker**; **AmpleFile Agent** keeps "agent" lowercase in sentences.
- User-selected fonts and text sizes may change type, but must not change shell geometry or push controls out of bounds.
- Use the 4, 8, 12, 16, 24, and 32px spacing scale, with 2, 6, 10, and 20px half-steps inside dense controls.
- Text colors come from the palette (`--ui-text`, `--ui-text-muted`), not hard-coded grays. Muted text keeps at least 4.6:1 contrast on every surface it sits on, in every palette and theme; disabled controls stay legible (about 3.5:1) instead of fading.
- Controls come in three heights (`--amplefile-control-sm/md/lg` in `brand.css`): 24px small icon actions, 30px buttons, toolbar icons, and pane search fields, and 36px form fields and search in dialogs and Settings, with 5px radii. List density scales the file manager's rows (0.86× compact, 1.2× spacious), with larger touch targets when the platform requests them.
- Controls keep the arrow pointer, as in a native app; hover and press states show they are clickable. Only links inside Chat messages show the pointing hand.
- Menus and popovers in dark mode carry a hairline light edge and a deeper shadow so they read as containers above the window.
- Every text button has a visible shape at rest: a fill and a hairline edge (`--ui-button-fill`, `--ui-button-edge`), clearly lighter than the surface in dark mode, and the shared control hover fill. Destructive buttons keep that shape with red text. Icon-only toolbar buttons, list rows, tabs, chips, and menu items stay flat until hovered. Labels that could wrap at the minimum window width stay on one line, shortened with an ellipsis and a tooltip where needed.
- Avoid all-caps labels, weight 800+, text shadows, ornamental whole-app gradients, and oversized hero headers.

## Layout

- Color and icon identity follow the Connected Folder that owns the content. Content belonging to another Connected Folder carries that Connected Folder's own identity rather than the one shown.
- Hover and press change the fill of the existing hit area. Keyboard focus keeps its own outline. The active file selection uses the accent, and an unfocused selection uses a gray fill.
- Floating menus have an opaque palette surface and one shared shadow. Settings groups use spacing instead of nested frames; editable fields and data tables keep their visible boundaries.
- Settings → AI Models is rows of a name on the left and its model on the right: the **Worker Model** and the AmpleFile Agent in one card, then a **Connected Folders** heading over a card with each Connected Folder drawn with its symbol and color as in the sidebar, then the Image Model. A muted line under each name says whether it follows the Worker Model or uses its own model; a row with its own model has **Use Default** beside its model. Each model is a dropdown that shows the chosen model closed, opens with a search box at the top and provider headings, closes again on a choice, and saves immediately. Settings → Automations keeps Limits collapsed under a disclosure by default.
- AI Providers and the tour's AI Agent Apps step share one row: the name with its account (under it in Settings, beside it in the tour), the status at the right with **Ready** in green, then the action in one column of equal-width buttons. Image Providers uses the same row.
- Every disclosure (Limits, Icon Credits, Other AI Agent Apps, Technical Details, an Automation's runs) is the shared `Disclosure`: a chevron that points right while closed and turns down as it opens, its label to the right, the row lighting on hover, and the body sliding open, as the Info panel's Automations heading does.
- Settings → Appearance starts with a labeled Preview, followed by Presets, without a reserved success-notice strip. AI Providers places AI Agent Apps above Image Providers. Each AI agent app shows its name and status, with its version available on hover. An app that needs setup shows the next step beneath it. Image Providers lists Google and OpenAI with key status and **Add Key** or **Change Key** and **Remove**. The key field opens beneath the row.
- In the panel and the menu-bar popover a person's Chat bubble is a soft tint of the accent (14 percent in light mode, 30 percent in dark) with the window's own text color on it; **Your Messages: Quiet** draws it as a neutral card with a hairline. Copy sits at the right edge beneath the user bubble, with its timestamp revealed to its left on hover or keyboard focus. Agent message headers are text-only and do not repeat a decorative agent avatar.
- Forms use stacked labels and hints with an explicit action row.
- Notices use `icon | copy | action` and stack only when their own pane becomes narrow.
- Empty states are centered, restrained, and no wider than 440px.
- Resizable panes must adapt to their own width; prefer container queries to viewport-only breakpoints.

## Motion

[The native motion module](../crates/amplefile-desktop/src/motion.rs) defines shared timings and reduced-motion behavior. A modal’s backdrop fades over 180ms and its surface rises 8px and fades over 260ms. Settings pages rise 4px and fade over 180ms. Either reduced-motion preference skips these effects.

The Info and History panel follows the selected tab. Opening a Chat or going back changes panels with directional motion. Worker receipts, suggestions, and expanded child branches use the same timing helpers. The tour uses a cutout and an accent ring to identify the real control, with Skip and Escape available from its card.

## macOS chrome

- Use the hidden-inset native macOS title bar, traffic lights, application menu, and Window menu.
- Reserve one 32px drag strip above the panes, without stacking the normal 12px page gutter below it.
- Keep Settings and About in the application menu, standard editing roles in Edit, and minimize/zoom/front roles in Window.
- Use sidebar vibrancy only for structural chrome when reduced transparency is off. Keep work surfaces opaque and fall back to theme-matched solid chrome.
- Use the macOS system accent color, shortcut glyphs, and native overlay scrollbars without changing the shared interaction contract.
- Support Finder-oriented file behavior: Show in Finder, Quick Look, represented Connected Folders, and recent Connected Folder documents. Keep all host actions path-confined to the owning Connected Folder.

## Visual acceptance

Before a handoff, exercise every primary surface and every Settings section in light and dark themes at 1440×900, 1280×800, and a tall/narrow desktop window. Reject the candidate for:

- overlapping or concatenated copy;
- clipped labels or controls;
- horizontal page overflow;
- full-width buttons without an intentional form layout;
- mixed shell icon weights or sizes;
- repeated decorative identity graphics;
- empty states that leave unexplained split-pane chrome;
- focus, hover, active, and disabled states that are not visually distinct.

For Electron-integrated changes, repeat a packaged-app pass that confirms sidebar vibrancy or its solid fallback, light/dark/system transitions, native menus, updater state, and the minimum window size. Browser fixtures cannot prove native material or titlebar behavior.

## Appearance scopes

- **Settings → Appearance** controls the application theme, font, and text size.
- **Customize Connected Folder** controls one Connected Folder's name, accent, and Fluent identity icon, and holds its Worker's model and instructions, its Role, and its Smart Search, each a heading over a card as in Settings.
- Customize Connected Folder opens a popup from the Action menu, a Connected Folder's right-click menu, or Settings → Appearance, pinned to that Connected Folder. Changes repaint every identity consumer immediately.
- Per–Connected Folder appearance is personal application state. It is not written into the user's ordinary folder and does not travel with shared files.
- The editor previews the Connected Folder's tinted folder and warns when the accent fails the semantic contrast audit.
- The preview, the name, and the appearance's Undo, Reset, and More keep the same position; the
  Icon, Color, Worker, Role, and Smart Search sections scroll. Color offers labeled accent swatches
  and a Custom Color row. Icons start with a small Popular selection and add Nature, Life, Creative,
  Travel, Work, and All filters. Keep utility copy short. The Worker section edits the Connected
  Folder–scoped model and instructions in place and links to Settings → AI Models for every other
  model choice.
- Malformed stored values are rejected.
- Every Connected Folder appearance control updates the preview, saves immediately, and offers Undo and Reset. Import/export uses the same typed, code-free proposal format as the agent harness.
- Layout order, native chrome, permission UI, target sizes, and non-colour state indicators are invariants, not customization options.

See [Connected Folder customization](connected-folder-customization.md) for the resolver, persistence, and harness contract,
[the product model](product-model.md) for the window's interaction contract, and
[Architecture](architecture.md) for the native/renderer boundary.

## Stylesheets and preferences

`web-local/src/styles.css` is the canonical desktop stylesheet, with the file manager's own rules in `web-local/src/components/file-manager/file-manager.css`. Shared actions use `ui-control` with primary, quiet, or icon variants; feature classes own their layout. Brand artwork and the shared application preference sheet keep their separate contracts.

`src/shared/application-appearance.ts` is authoritative for palettes, custom accents, fonts, reading size/measure/spacing, density, and accessibility. `application-appearance.css` projects those same preferences into the desktop and menu-bar renderer. Connected Folder colors and icons stay independent; no design selector overrides saved palette variables. The message box owns its complete focus boundary, using the owning Connected Folder's contrast-solved state border.
