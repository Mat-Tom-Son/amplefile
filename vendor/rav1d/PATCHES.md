# Rav1d patches

This copy retains the Rust sources, manifests, build script, README and BSD
license from the [rav1d 1.1.0 archive on crates.io](https://static.crates.io/crates/rav1d/rav1d-1.1.0.crate).
The archive SHA-256 is `1932f060d5e7bd49dc9f8b272c1dc5e9ce0ffe141c28be900265d3989b36c9ed`.
Its upstream revision is `782dab2135ea64a057c097088a13eb8ed3cc3320`.
The reader builds with assembly disabled.

The decoder change backports [upstream frame cleanup](https://github.com/memorysafety/rav1d/commit/6c6f463785a546dea18fd9ca0f14634c2ee0557c).
It lets the decoder return an error when a damaged frame reaches cleanup
after its header has been cleared. The upstream patch download has SHA-256
`fe23b7e4a76178ea8c22008df836800595e771c25261011d740fa986949bc814`.
Drop this copy once a crates.io release contains the fix and passes the
reader's malformed-input tests and offers a Rust decode entry point.

AmpleFile adds `single_frame.rs` and exports it from `lib.rs`. It calls
the crate's Rust decoder functions for one still frame, so the reader can
catch unwinds before any panic crosses a C ABI boundary.

[Rust 1.98 compatibility](patches/rust-1.98-warnings.patch) makes three
elided lifetimes explicit and removes an unused internal task type and
unused equality derives from decoder function-pointer wrappers.

Run `python3 vendor/rav1d/check.py PATH_TO_RAV1D_1.1.0_CRATE` to check the
digest, the retained file set, the backport, the local adapter, and the
compatibility patch against the recorded sources. The checks also run under
`python3 -O`.
