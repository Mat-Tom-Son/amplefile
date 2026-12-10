# File window design-system parity

The file window uses the shared List and Icons geometry, file artwork,
column headers, path footer, Search and Best Matches, Trash, Recents,
Preview, Info rows, and folder tabs. Folder tabs sit under the file toolbar.
The release renderer measurements cover dark and light at Standard and Large
Text Size. [Measured geometry](../design-system/linux-0.4.1-geometry.json) ·
[Component mappings and gallery](../design-system/README.md#file-window)

The baseline is the design-system foundation at `18d156ed`. The comparison
uses the extracted Linux 0.4.1 executable and optimized Rust binaries. Each
pair shows 0.4.1 on the left and Rust on the right. The score includes all
named on-screen AT-SPI elements. The gate uses the existing tolerance of
±2 px for position and size and 0 pt for font size when both trees report it.
[Visual harness](../../visual/README.md) · [Tolerance](../../visual/tolerances.json)

## Reproduce

Build the desktop, Engine and CLI with Cargo. Set `VISUAL_RELEASE` to the
extracted Linux 0.4.1 executable and `VISUAL_RUST` to the optimized Rust
executable. When Openbox or xdotool are installed privately, set
`VISUAL_OPENBOX` and `VISUAL_XDOTOOL` to their executable paths.

```sh
cargo build --release --locked --offline -j 4 \
  -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins \
  --example gallery --example window-smoke

for scale in 1.0 1.2; do
  benchmarks/native/visual/run.sh --text-scale "$scale" \
    --state list-selection --state icons-selection \
    --state info-file --state info-folder --state info-standard \
    --state search --state trash --state recents --state folder-tabs \
    --state preview \
    --evidence-dir "benchmarks/native/product-parity/ui-filelist/$scale"
done
```
