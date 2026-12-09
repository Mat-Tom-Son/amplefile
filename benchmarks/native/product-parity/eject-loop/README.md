# Two-Partition Eject

**FE-WIN-013** uses a disposable loop disk. The window journey creates an
82 MiB sparse DOS disk image under `target/` with a 40 MiB FAT32 partition
and a 40 MiB ext4 partition. It attaches and mounts them as the regular user
through UDisks2. It identifies the loop by its exact backing file in sysfs
before any mount or teardown. The driver unmounts both partitions and deletes
the loop through UDisks in its cleanup path whenever they are still present.
It checks both sysfs and `losetup -l` before deleting the image.

```sh
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
benchmarks/native/run-all-journeys.sh 'window-eject-loop*'
```

Use a Linux session that permits `udisksctl loop-setup` without root.
The runner starts a private Xvfb display and D-Bus **session** bus for each
window. UDisks2 uses the real system bus. The driver requires `sfdisk`,
`mkfs.fat`, `mkfs.ext4`, `losetup`, `findmnt`, PyGObject, AT-SPI and
ImageMagick. Keep the 0.4.1 release available for the reference case. On
a system with another version installed, set
`AMPLEFILE_JOURNEY_RELEASE_DESKTOP` to the absolute path of the verified
0.4.1 executable in a private RPM extraction. The runner writes screenshots,
window text and `result.json` under `target/`.

Both windows in the [recorded pair](observed.json) ran at 1100 × 740. The
reference RPM was `amplefile-desktop-0.4.1-1.x86_64`.

| Check | Observed behavior |
| --- | --- |
| Rust, ext4 file held open | Clicking FAT's Eject names both drives with the companion-drive wording from 0.4.1. Both partitions remain mounted and the window still shows the ext4 file. |
| Rust, retry after closing the file | Both sidebar rows disappear, both folder tabs return Home, and the success notice matches the release. Neither partition is mounted and the image is detached before fixture cleanup. |
| Installed 0.4.1, ext4 file held open | Clicking ext4's Eject shows “is in use. Close the files and apps using it, then try again.” Both partitions remain mounted and the window still shows the ext4 file. The private session uses the release's UDisks fallback with `GIO_USE_VFS=local`. |
| Installed 0.4.1, retry after closing the file | The selected row disappears, the window returns Home, and the success notice appears. FAT and the backing image remain attached until fixture cleanup. This loop exports a UDisks2 Loop object without a physical Drive object. |

The hardware case uses UDisks2 `Drive.Eject` or `Drive.PowerOff` when
advertised. The Platform test exercises both selections and verifies that
PowerOff is refused if another drive shares the enclosure. The live loop
case exercises the real `Filesystem.Unmount` and `Loop.Delete` methods
and the kernel's busy-file refusal without a USB stick.

## Window sweep tools

The Fedora 44 window sweep used these signed RPMs, extracted under
`target/eject-loop/window-deps` and exposed only to the journey runner. No
system package was installed. The installed Tesseract libraries and English
training data supplied the OCR runtime.

| Fedora RPM | License | SHA-256 |
| --- | --- | --- |
| [xdotool 3.20211022.1-10.fc44](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/x/xdotool-3.20211022.1-10.fc44.x86_64.rpm) | LicenseRef-Callaway-BSD | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` |
| [libxdo 3.20211022.1-10.fc44](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/l/libxdo-3.20211022.1-10.fc44.x86_64.rpm) | LicenseRef-Callaway-BSD | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` |
| [Openbox 3.6.1-30.fc44](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| [openbox-libs 3.6.1-30.fc44](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-libs-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| [imlib2 1.12.5-2.fc44](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/i/imlib2-1.12.5-2.fc44.x86_64.rpm) | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |
| [Tesseract 5.5.4-1.fc44](https://dl.fedoraproject.org/pub/fedora/linux/updates/44/Everything/x86_64/Packages/t/tesseract-5.5.4-1.fc44.x86_64.rpm) | Apache-2.0 | `8b23290fbe9683dd87ec0239bfa5c4322081da4c52c64a6a4b31102db0b2e0c7` |
