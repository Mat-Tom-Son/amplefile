# AccessKit macOS patch set

The source archive is `accesskit_macos-0.27.3.crate` with SHA-256
`1b39619ee890fc2143aea1eb3463c27a7bbf345c8d26d3e95ccb7493f1fa70e8`.
It records AccessKit commit `6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8`.
The retained files are `Cargo.toml`, `README.md` and `src/`. The MIT, Apache
and Chromium licenses are from that commit, shared with the AT-SPI adapter.

[01-grid-selection.patch](patches/01-grid-selection.patch) exposes the
dimensions and rows of a grid on macOS. In List view a file is a selectable
row. In Icons view a file is a selectable cell in a row of icons. The patch
reports selected rows, cells and children and notifies the owning grid about
selection changes. It leaves the adapter’s pick and selection actions alone.
The host supplies the full counts and the currently materialized rows.

Run `python3 scripts/check-accesskit-vendor.py --adapter macos` from the
repository root. The check reads the pinned archive from Cargo’s cache or
an optional path, applies the patch and verifies all sources and licenses.

When updating AccessKit, drop this patch once upstream exposes both kinds
of selection. Verify a three-file range in List and Icons with macOS
Accessibility, including a move past the initial viewport. The selected
names must agree with Info in each view.
