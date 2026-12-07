# Linux profile upgrade and rollback

A genuine Fedora 0.4.1 installation created the fixture with its installed-smoke driver and external Pi. Each phase runs one desktop and its own CLI against the same disposable HOME, registrations and files. The model is a scripted loopback HTTP server. The production app and the native desktop each finish their process family before the next one opens the profile.

| Phase | Observed at the product boundary |
| --- | --- |
| Native upgrade | Read the released Chat and answer, completed request, saved Worker model, History object and exact file bytes. Wrote an ordinary file, a new checkpoint, a portable Role and an act receipt. [Receipt](upgrade.json) |
| Release rollback | Read the Rust-written Role, receipt, checkpoint and exact working file bytes. The released installed-smoke verification also completed a further Pi turn. [Receipt](rollback.json) |
| Native continuation | Continued the same Chat with the Pi executable in the released installation's managed tools directory. The model peer verified that the prior assistant answer reached its prompt. The new exact assistant reply appeared once. [Receipt](continue-worker.json) |
| Release task lookup | Read the Rust-created request and receipt, the same exact assistant reply, and a succeeded task in the shared turn journal. [Receipt](rollback-worker.json) |

Build the Rust probe with `cargo build --release --locked --manifest-path benchmarks/native/window/Cargo.toml --bin profile_journey`. Create the disposable profile with the Linux release's `scripts/linux-installed-smoke.mjs --phase seed`. For each phase below launch the probe on a fresh private Xvfb display and session D-Bus, with the lavapipe ICD selected. The five positional arguments are phase, desktop binary, CLI binary, seeded profile root and a new receipt filename.

1. Run `native` with the optimized native binaries.
2. Run `release` with the installed release binaries and rerun its installed-smoke driver with `--phase verify`.
3. Run `native-turn` with the optimized native binaries.
4. Run `release-turn` with the installed release binaries.

The four receipts include executable digests and observed CLI calls. This fixture covers one linked folder and one external harness on Linux. Managed-folder moves, personal credentials, signed Mac upgrades and other operating systems need additional fixtures.
