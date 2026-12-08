# Domain2 review follow-up

The branch merged `codex/rust-rebuild` at `83d93981` in `fe4856c9`. The merge carries the component-owned Worker composer and Work Progress, direct Delete Now, and the managed-transfer retry. The preview still uses its own profile and package.

| Review item | Commit | Behavior and regression evidence |
| --- | --- | --- |
| 1. Private deletion recovery | `04667610`, `5fa698b0`, `0be5854c` | Metadata-sensitive items keep their original inode through Recently Deleted on the same filesystem. The verified cross-volume move refuses copies it cannot preserve. Tests check mode, uid, gid, inode, link count, extended attributes and a file beneath a restricted folder. Files restored from a byte-only deletion version use mode 0600, including when they replace a newer occupant. |
| 2. Restore during Worker work | `9e8dfeee` | An ordinary restore holds the shared work fence through placement. History uses the actual recovery destination, including a collision rename, to exclude the item from the Worker delta and created-files handoff. The regression test verifies that Undo removes the Worker’s file and leaves both the recovery and the existing occupant. |
| 3. Durable Automation queue | `ea6fdbc5` | Queue acknowledgement follows a durable receipt. Journal rotation retains unsettled entries. Restart writes one skipped terminal receipt for an abandoned admission and performs no step. |
| 4. Portable identity | `a893f274` | Explicit Connect refuses to overwrite an identity used by another registration and leaves both manifests intact. Adopt, reconnect and rename preserve newer manifest versions and unknown fields. |
| 5. Native request ownership | `c286e642`, `a646776e` | The native owner marker is recorded in the same recoverable transaction as turn admission. A matching saved native turn also repairs a missing marker from an earlier preview. The restart test verifies both cases preserve a pending continuation. |
| 6. Skips, queue eligibility and compaction | `cae4d37e`, `b568e7cb` | One-time Skip writes a terminal receipt before consuming its slot. Restart can finish the claim. A folder removal can hold its own admission while unrelated work drains in arrival order. The request-journal test verifies compaction drops an unparseable line. |

The permission-preservation choice supersedes the first pass’s BE-DOM-040 disposition. A 0600 file now recovers with its original access policy through Recently Deleted. The register’s literal route through History remains a parity exception. BE-DOM-039 and BE-DOM-054 remain covered. Versions missing a portable manifest version still get version 1, while the release-style version 2 case keeps version 2.

Commit `2c2c7451` attaches the Role fields, Save Role, and Recently Deleted controls to their painted accessibility nodes. Delete Now uses the shared accessible confirmation. The `domain-controls` AT-SPI journey saves a Role, cancels the destructive confirmation, and restores a file at its original mode. The existing `dialogs` journey checks the merged Settings and modal behavior. [Delete Now confirmation](review-delete-confirmation.png)

The broader Automation differences from the first pass remain, including the experimental kernel task projection and status visibility across an Engine restart. The review tests model suspension in the Engine. Physical suspend and wake were outside the run.

## Final checks

The workspace check and window build passed. The complete five-crate test command exited 0 on the direct rerun, with 319 passing tests and 11 ignored. The separate Engine `harness_protocols` runner reported all 32 scenarios passing. An earlier piped invocation reported the successful test summaries and returned a signal exit. The direct rerun confirmed the Cargo command's result.

All eight file-window journeys and both AT-SPI journeys passed against the final binaries. The Templates fixture initially timed out after the model answer reached Info because the Engine closed the peer before it could write its marker. Commit `74986ca9` records the marker before the reply. The rerun passed. The installed Linux 0.4.1 Settings observation also passed in a new private session.

Use the disposable Cargo environment and linker path from the [first-pass reproduction](README.md#reproduction).

```bash
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop -p amplefile-cli
git diff --check c502090d..HEAD
```

```bash
for action in rename move answer identity disconnect role recovery templates; do
    run=$(mktemp -d "$PWD/target/domain2-check/review-$action-XXXXXX")
    bash benchmarks/native/product-parity/domain2/run-window.sh "$run" target/debug "$action"
done
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json PYTHONDONTWRITEBYTECODE=1
bash benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop domain-controls
bash benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop dialogs
```
