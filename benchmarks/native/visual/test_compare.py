"""Focused checks for failures the real paired pixel runs cannot isolate."""
import itertools
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageDraw

from compare import USER, assignment, compare_elements, images, privacy_boxes, underlay_boxes


def node(name, box, font=None, mapped=True):
    return {"role": "button", "name": name, "text": "", "box": box, "showing": True, "mapped": mapped, "path": [0],
            "font_runs": [{"size": font}] if font else []}


class ComparisonTest(unittest.TestCase):
    def test_path_sheet_redaction_keeps_the_completion_fill(self):
        entry = dict(node("Folder or file path", (15, 4, 45, 8)), role="combo box")
        completions = dict(node("Completions", (15, 15, 45, 30)), role="list box")
        nodes = [entry, completions]
        well = (25, 25, 28)
        with tempfile.TemporaryDirectory() as root:
            work = Path(root)
            raw = work / "app.png"
            fixture = Image.new("RGB", (90, 60), (58, 58, 60))
            draw = ImageDraw.Draw(fixture)
            draw.rectangle((15, 15, 59, 44), fill=well)
            draw.rectangle((23, 21, 51, 39), fill=(255, 255, 255))
            fixture.save(raw)
            images(raw, raw, work / "path", work, nodes, nodes, ([], []))
            with Image.open(work / "path-pair.png") as pair:
                left, right = (pair.convert("RGB").getpixel(point) for point in [(25, 20), (85, 20)])
                self.assertEqual((left, right), (well, well))

    def test_trash_description_masks_only_the_original_location_column(self):
        header = dict(node("Original Location", (560, 142, 290, 26)), role="column header", path=[0, 1])
        listing = dict(node("Trash contents", (228, 169, 892, 703)), role="list box", path=[0, 2])
        item = dict(node("Old Sketch.txt", (236, 173, 876, 26)), role="list item", path=[0, 2, 0],
                    description=f"Was in /home/{USER}/Documents/Project Notes, deleted Yesterday, 23 B")
        self.assertEqual(privacy_boxes([header, listing, item]), [(560, 173, 290, 26)])

    def test_mounted_volume_labels_are_masked_in_both_sidebar_trees(self):
        system = dict(node("File System", (10, 410, 207, 28)), path=[0, 1, 0, 0])
        mounted = dict(node("Fixture volume", (10, 438, 207, 28)), path=[0, 1, 1, 0])
        for role in ("list", "panel"):
            drives = dict(node("Drives", (10, 410, 207, 56)), role=role, path=[0, 1])
            self.assertEqual(privacy_boxes([drives, system, mounted]), [(10, 438, 207, 28)])

    def test_modal_masks_account_fields_at_the_underlying_items_positions(self):
        owner = dict(node(f"Owner, {USER}", (1201, 351, 210, 18)), path=[0, 1])
        where = dict(node("Where, Project Notes", (1201, 144, 210, 18)), path=[0, 2])
        fallback = [(1201, 144, 210, 260)]
        with tempfile.TemporaryDirectory() as work:
            capture = Path(work) / "preview"
            self.assertEqual(underlay_boxes(capture, fallback), fallback)
            capture.with_name("preview-underlay.json").write_text(json.dumps([owner, where]))
            self.assertEqual(underlay_boxes(capture, fallback), [(1201, 351, 210, 18)])

    def test_duplicate_assignment_has_the_minimum_total_delta(self):
        matrices = (
            [[4, 7, 8], [1, 2, 2], [1, 6, 9]],
            [[5, 1, 6, 2], [7, 3, 0, 4], [0, 4, 8, 7]],
            [[4, 1, 2, 3, 4], [9, 1, 0, 2, 3]],
        )
        for matrix in matrices:
            pairs = assignment(matrix)
            cost = sum(matrix[i][j] for i, j in pairs)
            expected = min(sum(matrix[i][j] for i, j in enumerate(columns)) for columns in
                           itertools.permutations(range(len(matrix[0])), len(matrix)))
            self.assertEqual(cost, expected)

    def test_sidebar_does_not_pair_with_breadcrumb_of_same_name(self):
        sidebar = dict(node("Sidebar", (0, 30, 220, 800)), role="landmark", path=[0, 1])
        path = dict(node("Path", (220, 870, 870, 28)), role="landmark", path=[0, 2])
        breadcrumb = dict(node("Research Atlas", (500, 873, 80, 24)), path=[0, 2, 1])
        sidebar_button = dict(node("Research Atlas", (10, 340, 200, 28)), path=[0, 1, 1])
        rows = compare_elements([sidebar, path, breadcrumb], [sidebar, path, sidebar_button],
                                lambda *_: True, {"position_px": 2, "size_px": 2, "font_size_pt": 0})
        self.assertEqual({(row["region"], row["status"]) for row in rows if row["name"] == "Research Atlas"},
                         {("Path", "reference only"), ("Sidebar", "rust only")})

    def test_tolerance_keeps_boundary_font_and_unmatched_distinct(self):
        reference = [node("Border", (0, 0, 40, 30), "12px"), node("Font", (10, 10, 40, 30), "10pt"),
                     node("Only in release", (20, 20, 40, 30)), node("Hidden", (0, 0, 40, 30), mapped=False)]
        rust = [node("Border", (2, -2, 38, 32), "9pt"), node("Font", (10, 10, 40, 30), "11pt"),
                node("Only in Rust", (20, 20, 40, 30))]
        rows = compare_elements(reference, rust, lambda role, name: name != "Only in Rust",
                                {"position_px": 2, "size_px": 2, "font_size_pt": 0})
        by_name = {row["name"]: row for row in rows}
        self.assertEqual(set(by_name), {"Border", "Font", "Only in release", "Only in Rust"})
        self.assertEqual(by_name["Border"]["status"], "within")
        self.assertEqual(by_name["Border"]["delta"], (2, -2, -2, 2))
        self.assertEqual(by_name["Font"]["status"], "outside")
        self.assertTrue(by_name["Only in release"]["gated"])
        self.assertFalse(by_name["Only in Rust"]["gated"])


if __name__ == "__main__":
    unittest.main()
