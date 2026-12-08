# Managed Connected Folder recovery in the window

The retained Xvfb run put the profile on Btrfs and `AMPLEFILE_CONTENT_DIR` on a disposable tmpfs. The scripted Worker starts and holds a real accepted turn. The window refuses deletion while it runs. After Stop, the sidebar action confirms the removal and the two tabs move to the fallback folder. Settings → Recently Deleted restores the same content bytes, portable manifest, and History checkpoint. The sidebar can reopen Studio after Settings closes. The scenario also verifies Cancel and linked disconnect. The core round-trip test uses a second filesystem with a symlink and xattr. Separate fault tests inject changes around publication and source claiming, interrupt publication and partial release, and abandon verified stages in both directions. A missing second filesystem is a fixture setup failure. Appearance tests check the primary and backup preference files.

The earlier driver could click the old sidebar position while the new tab and tab strip were being painted. The driver now waits for the strip and the sidebar row at its new position. Settings also refreshes the file windows’ registrations after recovery, so the returned folder is immediately available.

Build the desktop, Engine and `window-smoke` as in [Open With](../open-with/README.md). Pass `--folder-actions-display "$scratch"` to the example under Xvfb with the same profile isolation. For the cross-volume scenario, point `AMPLEFILE_CONTENT_DIR` to a new disposable folder on a filesystem distinct from the profile, such as a directory created with `mktemp -d /dev/shm/amplefile-window.XXXXXX`. Keep that directory until the driver exits.

```sh
TMPDIR="$PWD/target" cargo test --locked --offline -j 3 -p amplefile-core \
  --test managed_cross_volume --test folder_identity_settings
TMPDIR="$PWD/target" cargo test --locked --offline -j 3 -p amplefile-core \
  --lib managed_recovery
```
