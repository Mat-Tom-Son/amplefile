import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "desktop/linux/file-picker"))
from configure import preference
from model import Selection, listing, matches_filter


class PickerTest(unittest.TestCase):
    def test_configuration_round_trip(self):
        for original in ("[preferred]\ndefault=gnome;gtk;\n",
                         "[preferred]\norg.freedesktop.impl.portal.FileChooser = kde;gtk;\n# other\n",
                         "[preferred]\norg.freedesktop.impl.portal.Settings=carbon-accent;gnome;gtk;\n"):
            enabled, previous = preference(original, "enable")
            self.assertFalse(previous)
            self.assertEqual(preference(enabled, "enable"), (enabled, True))
            self.assertEqual(preference(enabled, "disable"), (original, True))

    def test_filters_and_existing_file_path(self):
        self.assertTrue(matches_filter("photo.JPG", [(0, "*.[jJ][pP][gG]")]))
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "note.txt"
            path.touch()
            result = listing(str(path), False, False, [(1, "text/plain")])
            self.assertEqual((result["path"], result["focus"]), (temp, path.name))

    def test_selection_validates_kind_and_never_creates_save_targets(self):
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            another = folder / "elsewhere"
            another.mkdir()
            (folder / "existing").touch()
            (folder / "broken").symlink_to(folder / "missing")
            for method, options, items, name in [
                ("OpenFile", {}, ["elsewhere"], ""), ("OpenFile", {"directory": True}, ["existing"], ""),
                ("OpenFile", {}, ["missing"], ""), ("SaveFile", {}, [], "../escape"),
                ("SaveFile", {}, [], "broken"), ("SaveFile", {}, [], "elsewhere")]:
                with self.assertRaises(ValueError):
                    Selection(method, options).chosen_paths(temp, items, name)
            self.assertEqual(Selection("SaveFile", {}).chosen_paths(temp, [], "new"), [folder / "new"])
            self.assertFalse((folder / "new").exists())
            with self.assertRaises(ValueError):
                Selection("SaveFiles", {"files": [b"../elsewhere\0"]})


if __name__ == "__main__":
    unittest.main()
