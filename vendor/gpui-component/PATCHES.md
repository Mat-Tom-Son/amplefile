# GPUI Component

AmpleFile uses [gpui-component 0.5.1](https://crates.io/crates/gpui-component/0.5.1) under the [Apache License 2.0](LICENSE-APACHE).
The workspace uses the same source on Mac and Linux.

[Text editing](patches/01-input.patch) keeps arrow movement, selection and deletion on extended grapheme boundaries across Rope chunks. InputState exposes the selection anchor and focus as byte offsets to the accessibility adapter. It interprets a marked-text selection relative to the replacement, keeps the input method's subrange while composing and normalizes the caret on commit. Hit testing and double-click selection respect complete characters. An external selection cannot split a grapheme or interrupt marked text.

Run `python3 scripts/check-gpui-vendor.py --from-tree` at the workspace root to check both GPUI packages offline. Pass the original `gpui-component-0.5.1.crate` in place of `--from-tree` to compare this directory with the checksum-pinned archive. Keep the upstream license, manifest, lockfile and fixtures intact.
