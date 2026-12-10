"""Drive and assert the same user-visible states in both real windows."""
import json
import os
from pathlib import Path
import re
import subprocess
import time

from gi.repository import GLib
from PIL import Image

from atspi import WIDTH, HEIGHT, accessible, elements, get, on_screen, wait
from fixture import PARENT, STANDARD, write_json
from feature_states import FEATURE_STATES, activate, feature_states
from peer import FOLLOW_UP, QUESTION, REFRESHED_SUGGESTION, SUGGESTION_MARKER
from x11 import expose, maximize

SETTINGS = ("Appearance", "AI Providers", "AI Models", "Computer Control", "Search",
            "Automations", "Command Line", "File Manager", "Recently Deleted", "Shortcut Keys", "About")
SETTINGS_STATES = tuple(f"settings-{label.lower().replace(' ', '-')}" for label in SETTINGS)
STATES = (
    "first-launch", "list-selection", "icons-selection", "sidebar", "folder-tabs", "connected-folder-kind",
    "info-file", "info-folder", "info-connected", "info-standard", "history", "customize",
    "worker-chat", "worker-chat-media", "worker-chat-header", "message-suggestions", "model-picker",
    "context-control",
    *SETTINGS_STATES, "rename", "new-folder", "new-connected-folder", "delete", "go-to-folder",
    "copy-conflict", "move-conflict", "connect-ai", "recently-deleted-confirmation", "context-menu",
    "action-menu", "folder-menu", "drive-menu", "chat-menu", "path-completions", "notice", "tooltip",
    "search", "best-matches", "agent-popover", "agent-model-picker", "trash", "recents", "preview", "tour", "tour-intro", "tour-model",
    *FEATURE_STATES,
)


class Journey:
    def __init__(self, pid, build, profile, output, only, text_size):
        self.pid, self.build, self.profile, self.output, self.only = pid, build, profile, output, only
        self.text_size = text_size
        self.fixture = {}
        if (profile / "fixture.json").is_file():
            self.fixture = json.loads((profile / "fixture.json").read_text())

    def xdo(self, *args):
        return subprocess.check_output([os.environ["VISUAL_XDOTOOL"], *map(str, args)],
                                       text=True, timeout=5).strip()

    def key(self, *keys):
        self.xdo("key", "--clearmodifiers", *keys)
        time.sleep(0.17)

    def click_at(self, x, y, button=1, repeat=1):
        self.xdo("mousemove", x, y, "click", "--repeat", repeat, "--delay", 90, button)
        time.sleep(0.18)

    def mapped_sizes(self):
        try:
            windows = self.xdo("search", "--onlyvisible", "--pid", self.pid).split()
        except subprocess.CalledProcessError:
            return None
        sizes = set()
        for window in windows:
            try:
                geometry = dict(line.split("=") for line in self.xdo(
                    "getwindowgeometry", "--shell", window).splitlines())
            except subprocess.CalledProcessError:
                continue
            sizes.add((int(geometry["WIDTH"]), int(geometry["HEIGHT"])))
        return sizes

    def rows(self, detailed=False):
        return elements(self.pid, detailed, self.mapped_sizes() if detailed else None)

    def find(self, pattern, role=None, x=None, seconds=5):
        return wait(pattern, lambda: get(self.rows(), pattern, role, x), seconds)[0]

    def click(self, pattern, role=None, x=None, button=1, repeat=1):
        node = self.find(pattern, role, x)
        left, top, width, height = node.box
        if x is not None:
            width = min(left + width, x[1]) - left
        self.click_at(left + width // 2, top + height // 2, button, repeat)
        return node

    def type(self, content):
        self.xdo("type", "--clearmodifiers", "--", content)
        time.sleep(0.2)

    def maximize(self):
        def visible_window():
            try:
                windows = self.xdo("search", "--onlyvisible", "--pid", self.pid).split()
            except subprocess.CalledProcessError:
                return None
            try:
                active = self.xdo("getactivewindow")
                if active in windows:
                    return active
            except subprocess.CalledProcessError:
                pass
            return next((window for window in windows if self.xdo(
                "getwindowname", window) == "AmpleFile"), None)

        window = wait("the mapped AmpleFile window", visible_window, seconds=18)
        self.xdo("windowactivate", "--sync", window)
        def maximized():
            wm = subprocess.check_output(["xprop", "-id", window, "_NET_WM_STATE"], text=True)
            return "_NET_WM_STATE_MAXIMIZED_HORZ" in wm and "_NET_WM_STATE_MAXIMIZED_VERT" in wm
        if not maximized():
            maximize(int(window))
            wait("maximized window", maximized, seconds=4)
        expose(int(window))
        self.xdo("mousemove", WIDTH // 2, HEIGHT - 40)
        geometry = self.xdo("getwindowgeometry", "--shell", window)
        if f"WIDTH={WIDTH}" not in geometry or f"HEIGHT={HEIGHT}" not in geometry:
            raise RuntimeError(f"Expected a {WIDTH} × {HEIGHT} window. Got {geometry!r}")

    def capture(self, state, *expected, focus=True):
        if self.only and state not in self.only:
            return
        for pattern in expected:
            self.find(pattern, seconds=12)
        if focus:
            self.xdo("mousemove", 0, HEIGHT - 1)
        time.sleep(0.35)
        def settled_tree():
            rows = self.rows(detailed=True)
            if (sum(row.showing and row.mapped and on_screen(row.box) for row in rows) >= 3
                    and all(get(rows, pattern) for pattern in expected)):
                return rows

        rows = wait(f"the populated {state} accessibility tree", settled_tree)
        path = self.output / f"{state}.png"
        subprocess.run(["import", "-window", "root", path], check=True, timeout=10)
        with Image.open(path) as img:
            if img.size != (WIDTH, HEIGHT):
                raise RuntimeError(f"Expected a {WIDTH} × {HEIGHT} capture for {state}")
        write_json(path.with_suffix(".json"), [row.record() for row in rows])
        if state == "sidebar" and self.build == "release":
            geometry = subprocess.check_output(
                [os.environ["VISUAL_NODE"], Path(__file__).with_name("sidebar-geometry.mjs"), self.profile],
                text=True, timeout=40)
            write_json(self.output / "sidebar-layout.json", json.loads(geometry))
        elif state == "sidebar" and "AMPLEFILE_VISUAL_SIDEBAR" in os.environ:
            columns = self.sidebar_columns()
            if not columns:
                raise RuntimeError("The sidebar geometry gate requires a debug Rust build")
            write_json(self.output / "sidebar-layout.json", columns)
        if self.build == "release" and os.environ.get("VISUAL_MEASURE_CHAT") == "1":
            measure = Path(__file__).resolve().parents[1] / "product-parity/design-system/capture-chat.mjs"
            subprocess.run([os.environ["VISUAL_NODE"], measure, state,
                            path.with_suffix(".geometry.json")], check=True, timeout=15)
        print(f"captured {self.build}/{state}", flush=True)

    def sidebar_columns(self):
        columns = {}
        for line in (self.output / "states-app.log").read_text().splitlines():
            if line.startswith("sidebar-layout\t"):
                _, part, key, *box = line.split("\t")
                columns.setdefault(key, {"id": key})[part] = list(map(float, box))
            elif line.startswith("sidebar-style\t"):
                _, key, *style = line.split("\t")
                columns.setdefault(key, {"id": key})["style"] = list(map(float, style))
        return list(columns.values())

    def failure(self, state, error):
        message = str(error)
        print(f"{self.build}/{state}: {message}", flush=True)
        write_json(self.output / f"{state}.error.json", {"error": message})
        try:
            write_json(self.output / f"{state}.diagnostic.json", [row.record() for row in self.rows()])
            subprocess.run(["import", "-window", "root", self.output / f"{state}.diagnostic.png"],
                           check=True, timeout=10)
        except (RuntimeError, OSError, subprocess.SubprocessError, GLib.Error):
            pass

    def stage(self, state, navigation, *expected, focus=True):
        if self.only and state not in self.only:
            return
        try:
            navigation()
            self.capture(state, *expected, focus=focus)
        except (RuntimeError, OSError, subprocess.SubprocessError, GLib.Error) as error:
            self.failure(state, error)

    def captured(self, state):
        return (not self.only or state in self.only) and (self.output / f"{state}.json").is_file()

    def place(self, name):
        self.click(name, "button|list item|tree item|toggle button", (0, 228))

    def standard(self):
        self.place("Project Notes")
        try:
            self.find(r"Field Brief\.pdf", x=(228, 1120), seconds=3)
        except RuntimeError:
            self.place("Project Notes")
            self.find(r"Field Brief\.pdf", x=(228, 1120))

    def connected(self):
        listing = r"Field notes\.txt|Archives|Field Studies"
        content = (228, 1120)
        if get(self.rows(), listing, x=content):
            return
        self.place("Research Atlas(?: Working)?")
        try:
            self.find(listing, x=content, seconds=2)
        except RuntimeError:
            # The first click can activate the file window after a popover closes.
            self.place("Research Atlas(?: Working)?")
            self.find(listing, x=content)

    def view(self, label):
        self.click(label, "button|toggle button", (220, 1400))

    def select(self, label):
        def selected():
            return any(row.selected for row in get(self.rows(), label + r"(?: .*)?", x=(220, 1100)))

        for attempt in range(3):
            if selected():
                return
            self.click(label, r"table cell|table row|list item|button|icon|static", (220, 1100))
            try:
                wait(f"{label} to be selected", selected, seconds=2)
                return
            except RuntimeError:
                if attempt == 2:
                    raise

    def enter_info(self):
        self.key("ctrl+i")
        self.find("Hide Panel|Show or hide the panel", "button|toggle button")

    def go_to_folder(self):
        self.connected()
        self.key("ctrl+shift+g")
        field = self.find("Folder or file path", "combo box")
        value = str(self.profile / PARENT) + "/"
        if self.build == "rust":
            node = accessible(field)
            if not node.queryComponent().grabFocus() or not node.queryEditableText().setTextContents(value):
                raise RuntimeError("The Go to Folder field did not accept the fixture path")
        else:
            self.key("ctrl+a")
            self.type(value)

    def info_item(self, label):
        self.standard()
        self.view("List")
        self.select(label)
        self.enter_info()

    def open_action(self):
        self.connected()
        self.click("Action", "button|toggle button", (220, 1400))

    def action_tooltip(self):
        self.connected()
        action = self.find("Action", "button|toggle button", (220, 1400))
        x, y, width, height = action.box
        self.xdo("mousemove", x + width // 2, y + height // 2)
        time.sleep(1.3)

    def sidebar(self):
        self.standard()
        self.connected()
        self.find("Field Studies", "button", x=(0, 228))
        self.find("Update Pi", "button", (0, 228), seconds=25)
        self.find(r".*Review the Field Notes and Prepare a Long Summary.*", x=(0, 228))

    def sidebar_actions(self):
        from check_sidebar import chat_actions_visible

        sidebar = (0, 228)
        title = re.escape(self.fixture["title"])
        chat = self.find(title + r" — Research Atlas.*", "button", sidebar)
        action = self.find("Actions for " + title + " in Research Atlas", "button", sidebar)
        x, y, w, h = chat.box
        pointer_x, pointer_y = x + w // 2, y + h // 2
        self.xdo("mousemove", pointer_x, pointer_y)
        capture = self.output / "sidebar-hover.png"

        def hover_painted():
            subprocess.run(["import", "-window", "root", capture], check=True, timeout=10)
            with Image.open(capture) as frame:
                if chat_actions_visible(frame, action.box):
                    return True
            # A newly settled window can consume the first motion update.
            self.xdo("mousemove", pointer_x + 1, pointer_y, "mousemove", pointer_x, pointer_y)
            return False

        wait("the hovered Chat Actions glyph to paint", hover_painted)
        left, top, width, height = action.box
        clearances = {}
        if self.build == "rust" and "AMPLEFILE_VISUAL_SIDEBAR" in os.environ:
            def clearance():
                for record in self.sidebar_columns():
                    if "title" in record and "icon" in record:
                        _, iy, _, ih = record["icon"]
                        tx, _, tw, _ = record["title"]
                        if y <= iy + ih / 2 < y + h:
                            return round(left - tx - tw, 2)
                return None

            def reserved():
                gap = clearance()
                return gap if gap is not None and gap >= 2 else None

            clearances["hover"] = wait("Chat title to clear the hovered action", reserved)
            wait("the cleared Chat action and title to paint together", hover_painted)
            self.xdo("mousemove", 0, HEIGHT - 1)
            wait("the resting Chat title to use the label column",
                 lambda: (gap := clearance()) is not None and gap < 2)
            if not accessible(chat).queryComponent().grabFocus():
                raise RuntimeError("Could not focus the Chat row through AT-SPI")
            clearances["keyboard_focus"] = wait("Chat title to clear the focused action", reserved)
            self.xdo("mousemove", pointer_x, pointer_y)
        self.click_at(left + width // 2, top + height // 2)
        self.find(r"Rename.*", "menu item|button", seconds=5)
        self.find(r"Delete.*", "menu item|button", seconds=5)
        self.key("Escape")
        self.click_at(x + w // 2, y + h // 2, button=3)
        self.find(r"Rename.*", "menu item|button", seconds=5)
        self.key("Escape")
        self.click("Hide Connected Folders inside Research Atlas", "button", sidebar)
        self.find("Show Connected Folders inside Research Atlas", "button", sidebar)
        wait("nested row to close", lambda: not get(self.rows(), "Field Studies", "button", sidebar))
        self.click("Show Connected Folders inside Research Atlas", "button", sidebar)
        self.find("Field Studies", "button", sidebar)
        write_json(self.output / "sidebar-actions.json", {
            "hover_menu": "pass",
            "right_click_menu": "pass",
            "folder_caret": "pass",
            **({"label_clearance_px": clearances} if clearances else {}),
        })

    def tabs(self):
        self.standard()
        self.key("ctrl+t")
        self.connected()
        self.find("Project Notes", "page tab")
        self.find("Research Atlas", "page tab")
        self.find("Close Research Atlas", "button")

    def connected_folder_kind(self):
        self.connected()
        self.view("List")
        self.find("Kind", "column header", (220, 1120))
        self.select(r"Field Studies")
        def correct_kind():
            rows = self.rows()
            return any(cell.role == "table cell" and cell.name == "Connected Folder"
                       and cell.path[:-1] == row.path
                       for row in rows if row.role == "table row"
                       and row.name.startswith("Field Studies")
                       for cell in rows)
        wait("the Field Studies table row to expose Connected Folder in Kind", correct_kind)

    def rename(self):
        self.standard()
        self.view("List")
        self.select(r"Meeting Notes\.txt")
        self.key("Return")

    def new_folder(self):
        self.standard()
        self.click_at(500, 650, button=3)
        self.click(r"New Folder.*", "menu item|button")

    def new_connected_folder(self):
        self.standard()
        self.key("ctrl+alt+n")

    def transfer_conflict(self, move):
        self.standard()
        self.view("List")
        self.select(r"Meeting Notes\.txt")
        self.key("ctrl+c")
        self.click("Drafts", r"table cell|table row|list item|button|static", (228, 1100), repeat=2)
        self.find(r"Meeting Notes\.txt", x=(228, 1100))
        self.key("ctrl+alt+v" if move else "ctrl+v")

    def delete(self):
        self.connected()
        self.view("List")
        self.select("Archives")
        self.key("ctrl+BackSpace")

    def context_menu(self):
        self.standard()
        self.view("List")
        name = self.find(r"Meeting Notes\.txt", r"table row|table cell|list item|button|static",
                         (220, 1100))
        # Use a point shared by the two Name cells in the fixture. Deriving
        # the point separately from each AT-SPI box moves the menu by the
        # difference in cell margins before its geometry can be compared.
        left, top, width, height = name.box
        x, y = 270, 263 if self.text_size == "large" else 241
        if not (left <= x < left + width and top <= y < top + height):
            raise RuntimeError(f"Meeting Notes.txt does not cover the fixture pointer at {(x, y)}: {name.box}")
        self.click_at(x, y, button=3)

    def path_completions(self):
        self.standard()
        self.key("ctrl+shift+g", "ctrl+a")
        self.type("~/Documents/Pro")
        self.find(r"Project Notes(?:\s.*)?", "list item|list box option", x=(400, 1050))

    def copied_path_notice(self):
        self.context_menu()
        self.click("Copy File Path", "menu item")

    def chat_menu(self):
        self.connected()
        self.click(r"(?!Actions for).*Review the Field Notes and Prepare a Long Summary.*",
                   "button|list item|tree item", (0, 228), button=3)

    def released_child(self, theme):
        if theme == "dark" or self.text_size == "large":
            self.click("Settings", "button|list item", (0, 228))
            self.find("Appearance", "page tab")
            if theme == "dark":
                self.click("Color Mode", "combo box")
                self.key("End", "Return")
            if self.text_size == "large":
                pane = self.find("Appearance", "scroll pane")
                left, top, width, _ = pane.box
                self.click_at(left + width // 2, top + 320, button=5, repeat=3)
                self.click("Text Size", "combo box")
                self.key("End", "Return")
            close = self.find("Close Settings", "button")
            activate(close)
            wait("Settings to close", lambda: not get(self.rows(), "Close Settings", "button"))
        self.find(r"Compare contractor estimates.*", "button", (0, 300), seconds=25)
        self.click(r"Compare contractor estimates.*", "button", (0, 300))
        expand = "Show Children of Compare contractor estimates"
        if get(self.rows(), expand, "button", (0, 228)):
            self.click(expand, "button", (0, 228))
        self.click(r"Compare Prices —.*", "button", (0, 228))
        question = r".*Should the comparison include sales tax.*"
        self.find(question, seconds=20)
        self.capture("child-chat-question", question)

    def search(self):
        self.standard()
        self.key("ctrl+f")
        self.type("Field Budget")
        self.find("Search results", "table|list box|panel")
        self.find(r".*Field Budget\.xlsx.*", x=(220, 1120))

    def best_matches(self):
        self.standard()
        self.connected()
        self.click_at(850, 630)
        self.key("ctrl+f")
        self.type("twelve samples")
        self.find("Best Matches", "heading|label", (220, 1120), seconds=30)
        self.find(r".*Field notes\.txt.*", x=(220, 1120))

    def clear_search(self):
        entry = "Search Project Notes"
        if get(self.rows(), "Icons|List", "toggle button", (228, 1120)):
            raise RuntimeError("The file view switch was offered during Search")
        self.click("Clear search", "button", (220, 1120))
        wait("the cleared Search field to remain focused", lambda: any(
            row.focused and not row.text
            for row in get(self.rows(detailed=True), entry, "entry", (220, 1120))))
        self.find(r"Field Brief\.pdf", x=(220, 1120))
        self.type("Meeting Notes")
        self.find("Search results", "table|list box|panel")
        self.find(r".*Meeting Notes\.txt.*", x=(220, 1120))

    def step_retention(self):
        self.click("Keep Deleted Items", "spin button")
        self.key("Up")
        self.click("Save", "button")
        saved = self.profile / "state/recently-deleted/settings.json"

        def stepped():
            return saved.is_file() and json.loads(saved.read_text()).get("retentionDays") == 31

        wait("the new retention of 31 days to be saved", stepped)
        write_json(self.output / "step-retention.json", {"retention_days": 31})

    def customize(self):
        self.connected()
        panel_action = r"Customize(?: Connected Folder)?"
        panel = (1000, 1440)
        if get(self.rows(), panel_action, "button", panel):
            self.click(panel_action, "button", panel)
        else:
            self.open_action()
            self.click(r"Customize Connected Folder.*", "menu item|button")

    def suggestions(self):
        self.connected()
        tabs = "page tab|button|toggle button|radio button"
        panel = (1000, 1440)
        # A historical Chat can leave Research Atlas open with its Chat pane.
        if not get(self.rows(), "History", tabs, panel):
            self.enter_info()
        self.find(r"Change the model saved for Research Atlas\. Selected model: Field Notes Model",
                  "button", panel, seconds=35)
        # A cold request may have run before the fixture model was ready.
        self.click("History", tabs, panel)
        self.find(".*Before the field visit.*")
        self.click("Info", tabs, panel)
        self.find("Compare the north and south plots", seconds=20)

    def sample_warm_suggestions(self):
        if not self.captured("message-suggestions"):
            return
        self.click("History", "page tab|button|toggle button", (1000, 1440))
        self.find(".*Before the field visit.*")
        info = self.find("Info", "page tab|button|toggle button", (1000, 1440))
        x, y, width, height = info.box
        started = time.monotonic()
        self.xdo("mousemove", x + width // 2, y + height // 2, "click", 1)
        samples = []
        while time.monotonic() - started < 4:
            rows = self.rows()
            sample = {
                "elapsed_ms": round((time.monotonic() - started) * 1000),
                "generated_request": bool(get(rows, "Compare the north and south plots")),
                "fallback_request": bool(get(rows, r"What.s in here\?")),
                "fallback_automation": bool(get(rows, "Organize New Files")),
                "weekly_tidy": bool(get(rows, "Weekly Tidy-Up")),
            }
            if any(value for name, value in sample.items() if name != "elapsed_ms"):
                samples.append(sample)
            if sample["generated_request"] and sample["weekly_tidy"]:
                break
            time.sleep(0.035)
        write_json(self.output / "warm-suggestions.json", samples)
        if (not samples or not samples[0]["generated_request"] or not samples[0]["weekly_tidy"]
                or any(sample["fallback_request"] or sample["fallback_automation"] for sample in samples)):
            raise RuntimeError(f"The warm Info return showed a fallback or missed a generated suggestion: {samples}")

    def refresh_warm_suggestions(self):
        if (self.build != "rust" or not self.captured("message-suggestions")
                or not (self.output / "warm-suggestions.json").is_file()):
            return
        tabs = "page tab|button|toggle button"
        self.click("History", tabs, (1000, 1440))
        self.find(".*Before the field visit.*")
        marker = self.profile / PARENT / SUGGESTION_MARKER
        marker.write_text("Six new field samples are ready for review.\n")
        try:
            self.click("Info", tabs, (1000, 1440))
            self.find("Compare the north and south plots")
            self.find("Weekly Tidy-Up")
            self.find(REFRESHED_SUGGESTION, seconds=8)
            self.find("Keep Screenshots Together")
            if get(self.rows(), r"What.s in here\?|Organize New Files|Weekly Tidy-Up"):
                raise RuntimeError("The refreshed Info still showed an old or generic suggestion")
            write_json(self.output / "suggestion-refresh.json", {
                "cached_request": True, "cached_automation": True,
                "refreshed_request": REFRESHED_SUGGESTION, "refreshed_automation": "Keep Screenshots Together",
            })
        finally:
            marker.unlink()

    def open_model(self):
        self.connected()
        model = r".*(Field Notes Model|visual-model).*"
        roles = "button|toggle button"
        if not get(self.rows(), model, roles, (1000, 1440)):
            panel = get(self.rows(), "Show Panel|Show or hide the panel", roles)
            info = get(self.rows(), "Info", "page tab|button|toggle button|radio button", (1000, 1440))
            if panel and not info:
                self.click(panel[0].name, roles)
            if get(self.rows(), "Info", "page tab|button|toggle button|radio button", (1000, 1440)):
                self.click("Info", "page tab|button|toggle button|radio button", (1000, 1440))
        model_button = self.find(model, roles, (1000, 1440), seconds=20)
        activate(model_button)
        selected = self.find("Field Notes Model", "list item", (1000, 1440), seconds=12)
        if not selected.selected:
            raise RuntimeError("The saved Field Notes Model should be selected in the picker")

    def search_settings(self):
        def aligned_details():
            rows = self.rows()
            heading, card, status, details = (
                get(rows, label, role, (500, 1126)) for label, role in (
                    ("Research Atlas", "heading"),
                    ("Smart Search", "landmark"),
                    ("Search Is Up to Date", "status bar|static"),
                    ("Details", "button"),
                )
            )
            if not (heading and card and status and details):
                return None
            cx, cy, cw, ch = card[0].box
            sx, sy, _, sh = status[0].box
            dx, dy, dw, dh = details[0].box
            heading_bottom = heading[0].box[1] + heading[0].box[3]
            if (abs(heading_bottom - cy) <= 2 and cy <= sy < cy + ch and sh <= 24
                    and sx < dx and 20 <= cx + cw - (dx + dw) <= 36
                    and abs((sy + sh / 2) - (dy + dh / 2)) <= 2):
                return details[0]

        activate(wait("the Search status and Details aligned in their folder card", aligned_details))
        activate(self.find("Hide Details", "button", (500, 1126)))
        self.find("Details", "button", (500, 1126))

    def open_context(self):
        self.click(r"Context\..*", "button|toggle button", (1000, 1440))

    def worker(self):
        self.connected()
        self.find(re.escape(f"Actions for {self.fixture['title']} in Research Atlas"), "button")
        self.click(r"(?!Actions for).*Review the Field Notes and Prepare a Long Summary.*",
                   "button|list item|tree item", (0, 228))
        self.find(".*Both plots recorded the same oak species.*")
        self.click(r"Message( Box| Worker| your Worker| the Worker)?|Message.*Research Atlas.*",
                   "entry|text|paragraph", (1000, 1440))
        self.type("Prepare the next field visit")
        self.click("Send Message", "button", (1000, 1440))

    def answer_worker_question(self):
        def press(label):
            target = self.find(label, "button", (1000, 1440))
            try:
                activate(target)
            except RuntimeError:
                self.click(label, "button", (1000, 1440))

        self.find("North Plot North Plot", "button")
        self.find("South Plot South Plot", "button")
        answer = "Use the plots with the most recent samples."
        self.click(re.escape(QUESTION), "entry|text", (1000, 1440))
        self.type("  " + answer + "  ")
        press("Send Answer")
        self.find(re.escape(FOLLOW_UP), "entry|text", (1000, 1440))
        press("South Plot South Plot")
        outcome = "The fixture received both field visit answers."
        self.find(f".*{re.escape(outcome)}.*", seconds=12)
        record = self.profile / "data/visual-question-answers.jsonl"
        answers = [json.loads(line) for line in record.read_text().splitlines()]
        expected = [("field-priority", answer), ("field-filing", "South Plot")]
        if [(row["id"], row.get("value")) for row in answers] != expected:
            raise RuntimeError(f"Incorrect live Pi answer callbacks: {answers}")
        transcript = self.profile / PARENT / ".amplefile/conversations" / (
            self.fixture["conversationId"] + ".jsonl")

        def settled():
            messages = [json.loads(line) for line in transcript.read_text().splitlines()]
            if any(row.get("role") == "assistant" and outcome in row.get("content", "") for row in messages):
                return messages

        messages = wait("the continued turn to appear in the Chat record", settled)
        replies = [row["content"] for row in messages if row.get("role") == "user"]
        if replies != ["Compare the notes from the north and south plots.", "Prepare the next field visit"]:
            raise RuntimeError(f"The live answer created an unexpected Chat turn: {replies}")
        result = {"answers": answers, "assistant_outcome_recorded": True, "user_messages": replies}
        if self.build == "rust":
            directory = self.profile / "state/native-engine-v1/turns"
            records = [json.loads(path.read_text()) for path in directory.glob("*.json")]
            recorded = [entry["answers"] for row in records
                        if row["request"]["chatId"] == self.fixture["conversationId"]
                        for entry in row.get("interactionAnswers", [])]
            if [list(row.values()) for row in recorded] != [[answer], ["South Plot"]]:
                raise RuntimeError(f"The active turn did not record both answers: {recorded}")
            result["engine_records"] = recorded
        write_json(self.output / "worker-question.json", result)

    def run(self):
        if self.only == {"sidebar"}:
            self.stage("sidebar", self.sidebar)
            if (self.output / "sidebar-layout.json").is_file():
                try:
                    self.sidebar_actions()
                except (RuntimeError, OSError, subprocess.SubprocessError) as error:
                    self.failure("sidebar-actions", error)
            return
        feature_states(self)
        self.stage("list-selection", lambda: self.info_item(r"Field Brief\.pdf"), r"Field Brief\.pdf")
        self.stage("info-file", lambda: self.info_item(r"Field Brief\.pdf"), r"Field Brief\.pdf")
        self.stage("info-folder", lambda: self.info_item("Drafts"), "Drafts")

        def icons():
            self.standard()
            self.view("Icons")
            self.select(r"Field Brief\.pdf")
        self.stage("icons-selection", icons, r"Field Brief\.pdf")

        def standard_info():
            self.standard()
            self.click_at(850, 630)
            self.key("Escape")
            self.enter_info()
            self.find("Show or hide the panel", "toggle button")
            if get(self.rows(), r"(Where|Created|Modified|Permissions),.*", "label", (1100, 1440)):
                raise RuntimeError("The unselected Standard Folder displayed item details")
            if get(self.rows(), r".*\bavailable|\d+ of \d+ selected", "status bar"):
                raise RuntimeError("The ordinary folder path bar still displayed a count or disk space")
        self.stage("info-standard", standard_info, "Connect This Folder", "Calculate Size")
        def preview():
            self.standard()
            self.view("List")
            self.select(r"Meeting Notes\.txt")
            self.find(r"(Group,.*|Group)", x=(1100, 1440))
            write_json(self.output / "preview-underlay.json",
                       [row.record() for row in self.rows(detailed=True)])
            self.key("space")
            self.find("Close Preview", "button")

        self.stage("preview", preview, "Close Preview")
        if self.captured("preview"):
            self.key("Escape")
        self.stage("sidebar", self.sidebar)

        self.stage("action-menu", self.open_action, "Customize Connected Folder.*")
        self.key("Escape")

        def connected_info():
            self.connected()
            self.key("Escape")
            self.enter_info()
        self.stage("info-connected", connected_info, "Research Atlas")
        self.stage("message-suggestions", self.suggestions, "Compare the north and south plots", "Weekly Tidy-Up")
        try:
            self.sample_warm_suggestions()
            self.refresh_warm_suggestions()
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            self.failure("warm-suggestions", error)
        self.stage("model-picker", self.open_model, "Model for Next Message")
        self.key("Escape")

        def history():
            connected_info()
            self.click("History", "page tab|button|toggle button|radio button", (1000, 1440))
        self.stage("history", history, r"Undo Before the field visit, .+")
        self.stage("customize", self.customize, ".*Customize.*", "Connected Folder name for Research Atlas")
        self.key("Escape")
        self.stage("rename", self.rename, "Rename")
        self.key("Escape")
        self.stage("new-folder", self.new_folder, "New Folder")
        self.key("Escape")
        self.stage("new-connected-folder", self.new_connected_folder, "Create Folder")
        self.key("Escape")
        self.stage("delete", self.delete, r".*Delete.*Archives.*")
        if "delete" in self.only or not self.only:
            confirmation = r".*Delete.*Archives.*"
            if get(self.rows(), confirmation, "dialog"):
                self.click("Cancel", "button")
                wait("Delete confirmation closed", lambda: not get(self.rows(), confirmation, "dialog"))
        self.stage("go-to-folder", self.go_to_folder, "Go to Folder",
                   "Tab completes a name · Return opens it")
        self.key("Escape")
        self.stage("path-completions", self.path_completions, "Go to Folder")
        self.key("Escape")
        for state, move in (("copy-conflict", False), ("move-conflict", True)):
            self.stage(state, lambda: self.transfer_conflict(move), "Keep Both", "Replace", "Stop")
            self.key("Escape")
        self.stage("context-menu", self.context_menu, "Rename.*")
        self.key("Escape")
        self.stage("tooltip", self.action_tooltip, "Action", focus=False)
        self.stage("folder-menu", lambda: (self.standard(), self.click(
            "Project Notes", "button|list item|tree item", (0, 228), button=3)),
            "Open in New Tab")
        self.key("Escape")
        self.stage("drive-menu", lambda: self.click("File System", "button", (0, 228), button=3),
                   "Open in New Tab", "Open in New Window")
        self.key("Escape")
        self.stage("chat-menu", self.chat_menu, "Rename…")
        self.key("Escape")

        def worker_history():
            connected_info()
            self.click(r"(?!Actions for).*Review the Field Notes and Prepare a Long Summary.*",
                       "button|list item|tree item", (0, 228))

        def worker_header():
            worker_history()
            self.click("Review the Field Notes and Prepare a Long Summary for the Planning Meeting",
                       "button|toggle button", (1100, 1440))
        self.stage("worker-chat-header", worker_header, "New Chat")
        self.key("Escape")

        def context():
            worker_history()
            self.open_context()
        self.stage("context-control", context, "Context")
        self.key("Escape")
        self.stage("worker-chat", self.worker, "North Plot North Plot", "South Plot South Plot")
        if self.captured("worker-chat"):
            try:
                self.find(r"Field notes\.txt", "button", (1000, 1440))
                self.answer_worker_question()
            except (RuntimeError, OSError, subprocess.SubprocessError) as error:
                self.failure("worker-question", error)
        self.stage("search", self.search, r".*Field Budget\.xlsx.*")
        if self.captured("search"):
            try:
                self.clear_search()
                write_json(self.output / "clear-search.json", {"clear_kept_focus": True})
            except (RuntimeError, OSError, subprocess.SubprocessError) as error:
                self.failure("clear-search", error)
        self.key("Escape")
        self.stage("trash", lambda: self.place("Trash"), r".*Old Sketch\.txt.*")
        self.stage("recents", lambda: self.place("Recents"), r".*Field notes\.txt.*")
        self.stage("connected-folder-kind", self.connected_folder_kind)
        self.stage("best-matches", self.best_matches, "Best Matches")
        if self.captured("best-matches"):
            self.key("Escape")
        self.stage("folder-tabs", self.tabs)
        def agent():
            self.key("ctrl+j")
            wait("the mapped Agent popover", lambda: "AmpleFile Agent" in self.xdo(
                "getactivewindow", "getwindowname"))
        self.stage("agent-popover", agent, "AmpleFile Agent", "Message AmpleFile Agent")
        def agent_model():
            if "AmpleFile Agent" not in self.xdo("getactivewindow", "getwindowname"):
                agent()
            self.click(r"Change the model saved for (the )?AmpleFile Agent\..*", "button|toggle button")
        self.stage("agent-model-picker", agent_model, "Model for Next Message")
        if not self.only or "agent-model-picker" in self.only:
            self.key("Escape")
        self.key("Escape")

        def media():
            self.connected()
            self.click(r"(?!Actions for).*Sort the Quarterly Research Notes.*",
                       "button|list item|tree item", (0, 228))
            self.find(r"Survey Picture\.png", "image", (1000, 1440), seconds=12)
            self.find(r"Field notes\.txt", "link|button", (1000, 1440))
        self.stage("worker-chat-media", media, r"Survey Picture\.png", "Used Generate Image")

        settings_requested = not self.only or self.only.intersection(
            (*SETTINGS_STATES, "tour", "tour-intro", "tour-model", "recently-deleted-confirmation"))
        if settings_requested:
            self.standard()
            self.click("Settings", "button|list item", (0, 228))
            def pane(label):
                def selected():
                    return any(row.selected for row in get(self.rows(), label, "page tab"))
                if not self.find(label, "page tab").selected:
                    self.click(label, "page tab")
                    try:
                        wait(f"{label} Settings to be selected", selected, seconds=2)
                    except RuntimeError:
                        self.click(label, "page tab")
                        wait(f"{label} Settings to be selected", selected)
                if label == "AI Providers":
                    self.find("Update Pi|Update", "button", seconds=25)
                    if get(self.rows(), "Check Again|Copy|Show Command", "button"):
                        raise RuntimeError("AI Providers displayed extra Terminal or refresh controls")
                if label == "Search":
                    self.search_settings()
            for label, state in zip(SETTINGS, SETTINGS_STATES):
                self.stage(state, lambda label=label: pane(label), label)
                if state == "settings-recently-deleted" and (self.output / f"{state}.json").exists():
                    try:
                        self.step_retention()
                    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
                        self.failure("step-retention", error)
                if state == "settings-recently-deleted" and (
                        not self.only or "recently-deleted-confirmation" in self.only):
                    def review_deletion():
                        pane(label)
                        self.click("Delete (?:Retired Note.txt )?Now", "button")
                    self.stage("recently-deleted-confirmation", review_deletion,
                               r"Delete “Retired Note\.txt” for Good\?", "Cancel")
                    self.key("Escape")
            def tour():
                self.click("About", "page tab|button|list item|radio button|toggle button")
                self.click("Take the Tour", "button")
            self.stage("tour", tour, "Start Tour|Connect Any Folder")
            def intro():
                if not get(self.rows(), "Start Tour", "button"):
                    tour()
                self.click("Start Tour", "button")
            self.stage("tour-intro", intro, "Connect Any Folder")
            def tour_model():
                if not get(self.rows(), "Connect Any Folder", "dialog"):
                    intro()
                activate(self.find("Next", "button"))
                self.find("Connected Folders", "dialog")
                activate(self.find("Next", "button"))
            self.stage("tour-model", tour_model, "AI Agent Apps")
            self.key("Escape")
        self.stage("notice", self.copied_path_notice, "Path copied")

    def run_cold(self):
        self.capture("first-launch", "Start Tour", focus=False)

        def connect_ai():
            activate(self.find("Skip", "button"))
            wait("the welcome tour to close", lambda: not get(self.rows(), "Start Tour", "button"))
            self.enter_info()
            self.click("Set Up AI.*", "button")
            self.find("Claude Code.*", seconds=25)

        self.stage("connect-ai", connect_ai, "Connect Your AI")
