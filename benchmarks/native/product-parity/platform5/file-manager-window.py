"""Check the native File Manager toggle with an isolated XDG profile."""
import os
import subprocess
import time
from pathlib import Path
import sys
sys.path.insert(0, str(Path(sys.argv[3]) / "benchmarks/native/product-parity/settings"))
import window as w
work = Path(sys.argv[1])
data = Path(os.environ["XDG_DATA_HOME"]).resolve()
config = Path(os.environ["XDG_CONFIG_HOME"]).resolve()
assert data == work.resolve() / "data" and config == work.resolve() / "config"
assert Path(os.environ["HOME"]).resolve() == work.resolve() / "home"
assert Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"]).resolve() == work.resolve() / "state"
assert os.environ["DBUS_SESSION_BUS_ADDRESS"].startswith("unix:")
assert "/run/user/" not in os.environ["DBUS_SESSION_BUS_ADDRESS"]
desktop = "com.amplefile.desktop.rust-development.desktop"
for name, label in [(desktop, "AmpleFile Rust Development"), ("test-files.desktop", "Fixture File Manager")]:
    (data / "applications" / name).write_text(
        f"[Desktop Entry]\nType=Application\nName={label}\nExec=/bin/true %U\nMimeType=inode/directory;\n"
    )
(config / "mimeapps.list").write_text("[Default Applications]\ninode/directory=test-files.desktop;\n")
w.prepare_standard_window()
app, win = w.launch(work / "folder")
def query():
    return subprocess.check_output(["xdg-mime", "query", "default", "inode/directory"], text=True).strip()
try:
    assert query() == "test-files.desktop"
    w.keys("Control_L+comma")
    time.sleep(.5)
    w.click(284, 335)
    time.sleep(.7)
    w.click(974, 239)
    w.settle(lambda: query() == desktop, "The preview did not become the folder handler")
    time.sleep(.35)
    w.click(974, 239)
    w.settle(lambda: query() == "test-files.desktop", "The previous handler was not restored")
    print("PASS File Manager window selected and restored the private XDG folder handler.")
finally:
    w.terminate(app, win)
