#!/usr/bin/env python3
"""Exercise vendor checks with a tiny crate, independently of the Cargo cache."""

import hashlib
import io
from pathlib import Path
import runpy
import subprocess
import sys
import tarfile
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("check-gpui-vendor.py")
CHECKER = runpy.run_path(str(SCRIPT))
PATCH = """diff --git a/src/state.rs b/src/state.rs
--- a/src/state.rs
+++ b/src/state.rs
@@ -1,3 +1,3 @@
 fn select() {
-    byte();
+    cluster();
 }
diff --git a/src/graphemes.rs b/src/graphemes.rs
new file mode 100644
--- /dev/null
+++ b/src/graphemes.rs
@@ -0,0 +1 @@
+fn cluster() {}
"""


class VendorChecks(unittest.TestCase):
    def test_tree_and_archive_replay_edits_and_new_files(self):
        with tempfile.TemporaryDirectory() as temp:
            vendor = Path(temp)
            original = b"fn select() {\n    byte();\n}\n"
            archive = io.BytesIO()
            with tarfile.open(fileobj=archive, mode="w:gz") as out:
                member = tarfile.TarInfo("sample-1/src/state.rs")
                member.size = len(original)
                out.addfile(member, io.BytesIO(original))
            tree = hashlib.sha256(b"src/state.rs\0" + hashlib.sha256(original).digest())
            crate = CHECKER["Crate"](
                vendor, "sample-1", hashlib.sha256(archive.getvalue()).hexdigest(),
                tree.hexdigest(), ("patches/01-input.patch",),
            )
            (vendor / "PATCHES.md").write_text("Input selection")
            (vendor / "patches").mkdir()
            (vendor / crate.patches[0]).write_text(PATCH)
            (vendor / "src").mkdir()
            (vendor / "src/state.rs").write_bytes(original.replace(b"byte()", b"cluster()"))
            (vendor / "src/graphemes.rs").write_text("fn cluster() {}\n")
            for data in (None, archive.getvalue()):
                CHECKER["verify"](crate, data)
            (vendor / "extra").write_text("unrecorded")
            with self.assertRaisesRegex(SystemExit, "pinned sample-1 tree"):
                CHECKER["verify"](crate, None)
            (vendor / "extra").unlink()
            (vendor / "extra").symlink_to("src/state.rs")
            with self.assertRaisesRegex(SystemExit, "Unexpected link"):
                CHECKER["verify"](crate, archive.getvalue())

    def test_unpinned_archive_and_conflicting_modes_are_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            archive = Path(temp) / "gpui-component-0.5.1.crate"
            archive.write_bytes(b"invalid")
            for args, message in (([], "checksum"), (["--from-tree"], "cannot be combined")):
                result = subprocess.run(
                    [sys.executable, "-I", "-O", SCRIPT, *args, archive],
                    capture_output=True, text=True,
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(message, result.stderr)


if __name__ == "__main__":
    unittest.main()
