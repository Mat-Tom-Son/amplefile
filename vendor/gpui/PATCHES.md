# GPUI patch set

This tree retains the contents of the crates.io archive `gpui-0.2.2.crate`,
including its Apache 2.0 license. The archive SHA-256 is
`979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707`.
Cargo records upstream commit `69e2130295c2649963eb639fc70b4f2ee8ea1624`
and marks its publication checkout as dirty.

There are no local patches yet.

Run `python3 scripts/check-gpui-vendor.py` from the repository root. It
checks the cached archive checksum, reapplies the recorded patches, and
verifies every file. It also accepts a path to the original archive.
