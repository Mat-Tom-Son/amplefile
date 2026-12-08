# AccessKit common AT-SPI translation layer

This crate contains common logic for translating between AccessKit and AT-SPI. It is shared by the AccessKit Unix adapter and the new, experimental GNOME accessibility stack (code-named Newton) which is based on pushing AccessKit tree updates to the assistive technology.

AmpleFile vendors crates.io version 0.21.2 (AccessKit commit
`6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8`). The local changes map
popup, expansion and autocomplete states in `node.rs` and forward
active-descendant changes in `adapter.rs`. The private AT-SPI walks in
`benchmarks/native/accessibility` exercise the bridge through real controls.
