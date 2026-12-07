# Application appearance

## Design

The visual thesis is a quiet, readable place to work whose materials and typography feel personal while
its navigation stays familiar. **Settings → Appearance** starts with a **Preview** — a small file
manager window drawn in the current choices, with **Undo** and **Reset** — and the built-in
**Presets**, then **Color**, **Interface**, **Conversations**, **Accessibility**, and **Saved
Presets**. At the end, **Customize This Connected Folder** opens the Connected Folder's own
identity popup.

Selection feedback is immediate; the preview follows the actual controls. Hover and focus use the
short shared transitions. Settings opens like every dialog, and each page fades up as it opens
([Motion](visual-design.md#motion)). Reduced motion removes those transitions and animations.

Application preferences describe the person's working environment. Connected Folder appearance
describes the working context. Changing the former never overwrites a Connected Folder's color, icon,
banner, or portable content. Native window controls, navigation order, minimum targets, action
semantics, and non-color status cues stay invariant.

## Contract and scope

Application appearance is a versioned, code-free preference record. It includes color mode, surface
palette, accent, interface font and text size, list density, conversation font, size, width, and line
spacing, code font, how the person's own messages look, which Worker steps stay visible while a turn
runs (every step, or only the current one), contrast, motion, and transparency. Semantic accent roles
reuse the Connected Folder appearance color solver against the chosen application surfaces. A raw
accent color is never used as both text and a button fill.

Preferences and named presets are saved on this device in renderer storage. The file manager window,
its dialogs, and the menu-bar conversation share them. Preferences do not synchronize through an
account or to another origin.

A built-in preset shows as selected when the current settings match all the choices it applies. Custom presets capture the current
preferences and can be saved under a name, replaced by saving with the same name, removed, exported,
and imported as validated JSON. Import adds a saved preset; applying it is a separate, explicit choice.
Import accepts only the current typed contract, bounded names, and known values; it never loads CSS,
scripts, fonts, URLs, or images. Connected Folder appearance proposals are a separate contract.

Every change is immediate. Undo keeps the most recent 20 preference changes in the current renderer
session; Reset restores the defaults and can itself be undone. Device accessibility preferences always
apply. The person can additionally choose reduced motion, opaque surfaces, or higher contrast inside
AmpleFile. Applying a preset cannot weaken those explicit preferences.

Reading never writes storage. The first explicit change saves `amplefile.application-appearance.v1`; a
second record holds up to 24 named presets. A record or preset from an earlier schema version reads
with the newer settings at their defaults, and the next explicit change rewrites it at the current
version. An unsupported future record stays untouched even after an explicit change: the UI marks such
changes as window-only. A storage failure never reports a successful save. Cross-window storage events
refresh the sibling renderer without writing back, and invalidate stale undo history.

Preset files are at most 16 KiB, have names of 1–60 characters, and contain only the current schema's
closed enums, integer reading size, and validated six-digit accent. Local font stacks have system
fallbacks and never trigger font downloads. Changing global surfaces re-solves each Connected Folder's
accent against those actual surfaces while preserving its underlying identity. Primary actions use the
solver's soft fill and text UI role, which is checked against that composited fill. Send and the
menu-bar primary action keep the matched solid/on-solid pair. Links, focus, and subtle selection use
their own roles. List density sets the row height of the folder list and other lists.

## Verification

Exercise invalid and future records, preset import/export, persistence failure, cross-window updates,
undo/reset, device accent changes, and both mode variants. Inspect Settings at narrow widths, enlarged
reading text, each palette, and high contrast. Verify actual conversation and file-list styling as
well as the illustrative preview. No provider calls are needed.

## Native desktop build

The Rust desktop keeps its machine-local v2 preferences in `native-window/appearance.json` and up to 24 named presets in `native-window/appearance-presets.json` under the selected application profile. On a profile with the released renderer's records, the native reader opens an in-memory snapshot of its LevelDB and reads the two Appearance keys from the AmpleFile origin. Opening Appearance leaves those records untouched. The first explicit save creates the corresponding native record. Preset import and export use the released inert JSON format.

All open native windows share preference changes. A Settings window retains up to 20 Undo steps from its own session and discards stale steps after a sibling changes preferences. File windows apply the palette, interface font, type size and density, while the Chat uses the reading font, size, measure, paragraph spacing, code font and message style. Device preferences are read locally. The [native Appearance qualification](../benchmarks/native/appearance/README.md) includes measured Linux pixels, both file windows, and the Settings Undo path.
