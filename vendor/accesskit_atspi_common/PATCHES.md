# AccessKit AT-SPI patch set

This tree uses the crates.io archive `accesskit_atspi_common-0.21.2.crate`.
Its SHA-256 is
`49d8189d4f4ea662799d2ecfc5274643d6c00ae0537f3b117e59cb71674ebb0a`.
Cargo's archive metadata identifies AccessKit commit
`6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8`. The retained archive files are
`Cargo.toml`, `README.md`, and `src/`. The MIT, Apache 2.0, and Chromium
license files come from the root of that same upstream commit.

Apply these patches in order.

1. [01-atspi-states.patch](patches/01-atspi-states.patch) maps AccessKit's
   popup property to AT-SPI HasPopup, explicit expansion to Expandable
   and Expanded or Collapsed, and autocomplete to SupportsAutocompletion.
   Screen readers can identify menu triggers, disclosures, and completion
   fields through their states.
2. [02-active-descendant-events.patch](patches/02-active-descendant-events.patch)
   emits ActiveDescendantChanged from the focused owning control when its
   exposed active descendant changes. Comboboxes can announce the
   highlighted suggestion while text input keeps keyboard focus.

Both changes are candidates for upstream AccessKit. Drop the vendored copy
at the next AccessKit update and verify these states and events with the
AT-SPI walks.

Run `python3 scripts/check-accesskit-vendor.py` from the repository root.
It checks the archive checksum, reapplies the patches, and verifies every
retained source and license file. It reads the archive from the local Cargo
cache or accepts the path to the original `.crate` as an argument.
