#!/usr/bin/env python3
"""Run the installed Rust Worker against one disposable window and a local model.
Use an unlocked Mac. The test uses the real mouse and keyboard. Do not interact
until it ends. It never grants access, reads another window or uses a paid model.
"""

import argparse
import base64
import json
import os
import plistlib
import re
import shutil
import struct
import subprocess
import tempfile
import threading
import time
import uuid
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

APP = Path.home() / "Applications/AmpleFile Rust Development.app"
BIN = APP / "Contents/MacOS"
SOURCE = (
    Path(__file__).resolve().parents[3]
    / "benchmarks/native/computer-control/mac-window.swift"
)
TEXT = "Café 🦊 7531"


def require(ok, why):
    if not ok:
        raise RuntimeError(why)


def stop(child):
    if child.poll() is None:
        child.terminate()
        child.wait(timeout=12)


def pointer_burst(step, point, ready, events):
    if step == 0:
        return [{"action": "focus"}]
    if step == 1:
        require(events[-1]["counts"].get("focused"), "Missing focus")
        moves = [
            {"action": "moveMouse", "durationMs": 0, **point(target)}
            for _ in range(12)
            for target in ("drag", "drop")
        ]
        drops = [
            {"action": "drag", "durationMs": ms, "path": [point("drag"), point("drop")]}
            for ms in (0, 90, 170, 250, 0)
        ]
        return [*moves, *drops, {"action": "scroll", "scrollY": 90, **point("scroll")}]
    counts = events[-1]["counts"]
    print("Fixture events", counts)
    require(
        counts.get("mouseDown") == counts.get("mouseUp") == counts.get("drop") == 5,
        "Expected five matched drops",
    )
    require(
        counts.get("scroll") == 1 and "miss" not in counts,
        "Missing final scroll or unintended side effect",
    )
    for e in events:
        if e["event"] not in ("mouseUp", "mouseDown"):
            continue
        target = ready["targets"]["drag" if e["event"] == "mouseDown" else "drop"]
        require(
            all(abs(e["point"][k] - target[k]) <= 1 for k in ("x", "y")),
            "Missed target",
        )
    return None


def pointer_step(step, point, ready, events):
    """Exercise serial gestures and verify the receiving view, in points."""
    start, end, pad = point("drag"), point("drop"), point("scroll")
    bend = {"x": (start["x"] + end["x"]) // 2, "y": start["y"] * 4 // 5}
    batches = [
        [{"action": "focus"}],
        [
            {"action": "moveMouse", **start},
            {"action": "moveMouse", **pad},
            {"action": "click", **pad, "clickCount": 2, "modifiers": ["shift"]},
        ],
        [
            {"action": "click", **pad, "button": "right"},
            {"action": "click", **pad, "button": "middle"},
        ],
        [
            {"action": "drag", "path": [start, bend, end], "durationMs": 540},
            {"action": "scroll", **pad, "scrollX": 80, "scrollY": -120},
            {"action": "moveMouse", **end},
        ],
        [{"action": "drag", "path": [start, end], "durationMs": 0}],
    ]

    def samples(name):
        return [e for e in events if e["event"] == name]

    def near(event, target):
        return all(abs(event["point"][k] - target[k]) <= 1 for k in ("x", "y"))

    if step:
        require(samples("focused"), "Missing focus")
    down, up = samples("mouseDown"), samples("mouseUp")
    if step >= 2:
        buttons = [0, 0]  # Shift-double-click
        if step >= 3:
            buttons.extend([1, 2])  # Right and middle clicks
        if step >= 4:
            buttons.extend([0] * (step - 3))  # One left press for each drag
        for received in (down, up):
            require(
                [e["button"] for e in received] == buttons,
                f"Wrong press/release order at step {step}",
            )
        require(
            [e["clickCount"] for e in down[:2]] == [1, 2], "Expected a double click"
        )
        require(all(e["modifiers"] & (1 << 17) for e in down[:2]), "Missing Shift")
        require(
            all(near(e, ready["targets"]["scroll"]) for e in down[:4]),
            "Click missed pad",
        )
        require(
            all(not e["modifiers"] & (1 << 17) for e in down[2:]),
            "Modifier leaked to a later press",
        )
    if step >= 4:
        targets = ready["targets"]
        require(
            all(near(e, targets["drag"]) for e in down[4:]), "Drag started off target"
        )
        require(all(near(e, targets["drop"]) for e in up[4:]), "Release missed target")
        require(
            len(samples("drop")) == step - 3 and not samples("miss"),
            "Drop was not delivered exactly once",
        )
        mid = {
            "x": (targets["drag"]["x"] + targets["drop"]["x"]) / 2,
            "y": targets["drag"]["y"] * 0.8,
        }
        require(
            any(near(e, mid) for e in samples("mouseDragged")), "Missed drag waypoint"
        )
        wheels = samples("scrollWheel")
        require(
            len(wheels) == 1 and wheels[0]["dx"] < 0 < wheels[0]["dy"],
            "Unexpected wheel axes",
        )
    if step == len(batches):
        print("Fixture events", json.dumps(events[-1]["counts"], sort_keys=True))
        return None
    return batches[step]


class Fixture:
    def __init__(self, directory, stack, args):
        self.picker = args.picker
        self.pointer = args.pointer
        self.burst = args.burst
        self.interrupt = args.interrupt
        self.stop = args.stop
        self.image_only = args.image_only
        self.background = args.background
        self.keyboard = args.keyboard
        self.stack = stack
        self.directory = directory
        self.exe = directory / "AmpleFileFixture"
        self.log = directory / "events"
        self.child = None
        self.error = None
        self.done = False
        source = SOURCE
        if self.picker:
            # A proper app bundle gives NSOpenPanel its own AppKit identity.
            source = SOURCE.with_name("mac-picker.swift")
            app = directory / "AmpleFile Picker Fixture.app"
            self.exe = app / "Contents/MacOS" / self.exe.name
            self.exe.parent.mkdir(parents=True)
            (app / "Contents/Info.plist").write_bytes(
                plistlib.dumps(
                    {
                        "CFBundleIdentifier": "com.amplefile.picker-local-fixture",
                        "CFBundleName": app.stem,
                        "CFBundleExecutable": self.exe.name,
                        "CFBundlePackageType": "APPL",
                        "CFBundleShortVersionString": "1",
                    }
                )
            )
            target = directory / "Sample Picker/Nested"
            target.mkdir(parents=True)
            if self.picker in ("custom", "canvas"):
                for n in (12, 23, 32):
                    (target / f"Field Guide {n}.txt").touch()
                self.expected = target / "Field Guide 23.txt"
            else:
                self.expected = target / "Field Guide 🦊.txt"
                if not self.picker.startswith("save-"):
                    self.expected.write_text("Disposable test file")
                self.expected.with_name("Field Guide.txt").write_text("Keep this file")
        subprocess.run(
            ["swiftc", "-swift-version", "6", str(source), "-o", str(self.exe)],
            check=True,
        )
        if self.picker:
            subprocess.run(["codesign", "-s", "-", app], check=True)

    def events(self):
        rows = self.log.read_bytes().split(b"\n")
        return [json.loads(row) for row in rows[:-1] if row]

    def start(self):
        # Start only after the Worker's first tool call. No shell tool needed.
        cmd = [self.exe]
        if self.picker:
            cmd.extend([self.expected, self.picker])
        elif self.interrupt:
            cmd.append("--interrupt")
        self.child = subprocess.Popen(
            cmd,
            stdout=self.stack.enter_context(self.log.open("wb")),
        )
        self.stack.callback(stop, self.child)
        for _ in range(100):
            if any(e["event"] == "ready" for e in self.events()):
                return
            time.sleep(0.05)
        raise RuntimeError("Fixture did not start")

    def wait_for_drag(self):
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            if self.error:
                raise self.error
            if self.log.exists():
                names = [e["event"] for e in self.events()]
                if names.count("mouseDragged") >= 3:
                    require("mouseUp" not in names, "The drag ended before Stop")
                    return
            time.sleep(0.01)
        raise RuntimeError("Timed out waiting for the Worker to start dragging")

    def verify_release(self):
        # The CLI and the test view dispatch on different event loops.
        deadline = time.monotonic() + 3
        while True:
            events = self.events()
            names = [e["event"] for e in events]
            if "miss" in names or "drop" in names or time.monotonic() >= deadline:
                break
            time.sleep(0.02)
        require(
            names.count("mouseDown") == names.count("mouseUp") == 1,
            "Interrupted drag did not release its mouse button exactly once",
        )
        require(
            names.count("mouseDragged") >= 3
            and names.index("mouseDown")
            < names.index("mouseDragged")
            < names.index("mouseUp"),
            "Expected a drag to start before the release",
        )
        if self.interrupt:
            require(
                "targetMoved" in names
                and names.index("mouseDragged")
                < names.index("targetMoved")
                < names.index("mouseUp"),
                "Window did not move during the drag",
            )
        require(
            "miss" in names and "drop" not in names and "scrollWheel" not in names,
            "A cancelled gesture completed or its successor ran",
        )
        last = next(e for e in reversed(events) if e["event"] == "mouseDragged")
        released = events[names.index("mouseUp")]
        require(
            all(
                abs(last["screen"][k] - released["screen"][k]) <= 1 for k in ("x", "y")
            ),
            "Button released away from the last drag location",
        )
        print(
            "Release matched last drag point",
            json.dumps(events[-1]["counts"], sort_keys=True),
        )

    def picker_call(self, rows):
        """Use the offered sheet refs when attached and rediscover by PID when standalone."""
        pid = self.child.pid
        message = rows[-1]
        names = [e["event"] for e in self.events()]
        require(
            "mismatch" not in names and "cancelled" not in names,
            "Wrong file or cancelled",
        )
        saving = self.picker.startswith("save-")
        canvas = self.picker == "canvas"
        direct = self.picker.endswith("attached")
        destination = self.expected.parent if saving else self.expected
        phases = ["initial"]
        if self.picker == "custom" or canvas:
            if canvas:
                phases += ["focus", "focused"]
            phases += ["select", "selected", "choose"]
        else:
            phases += ["shortcut", "to_path"]
            if not direct:
                phases.append("find_path")
            phases += ["enter", "read", "return", "to_panel"]
            if not direct:
                phases.append("find_panel")
            phases += (
                ["name", "verify_name", "verify_folder", "save"] if saving else ["open"]
            )
        phases += ["confirm", "title"]
        phase = phases[len(rows) - 1]
        # A remote panel can disappear after accepting the choice but before it
        # replies to AXPress. Never press again. Check both the callback and
        # what the Worker can observe in the receiving application.
        if "stopped at action" in message or "Input stopped" in message:
            require(
                phase == "confirm" and "did not acknowledge the action" in message,
                f"Picker input stopped before {phase}. {message[:400]}",
            )
            print(
                "Panel acknowledgement missing. Checking the result without retrying."
            )
        if phase in ("initial", "find_path", "find_panel"):
            role = "window" if canvas else "dialog"
            root = re.search(
                rf"^- (@r\d+) {role} .* pid {pid} — (.*)$", message, re.MULTILINE
            )
            require(root and "focused" in root[2], "Focused file dialog missing")
            require(
                ("Go to Folder" in root[2]) == (phase == "find_path"), "Wrong sheet"
            )
            self.picker_root = root[1]
            return "observe_ui", {
                "root": root[1],
                "mode": "visualText" if canvas else "fused",
            }
        if phase in ("to_path", "to_panel"):
            if direct:
                root = re.search(r'observe_ui\(\{ "root": "(@r\d+)" \}\)', message)
                require(root, f"Missing dialog ref on {phase}")
                return "observe_ui", {"root": root[1], "mode": "fused"}
            time.sleep(0.45)
            return "find_roots", {"pid": pid}
        if phase == "return":
            require(
                message.strip() == str(destination),
                "Path field did not match the requested destination",
            )
            return "act_ui", {
                "stateId": self.path_state,
                "actions": [
                    {"action": "keypress", "keys": ["return"], "ref": self.path_field}
                ],
            }
        if phase == "verify_folder":
            require(message.strip() == self.expected.name, "Incorrect Save As filename")
            return "read_text", {"stateId": self.name_state, "ref": self.folder_popup}
        if phase == "save":
            require(message.strip() == self.expected.parent.name, "Save folder changed")
            return "act_ui", {
                "stateId": self.name_state,
                "actions": [{"action": "press", "label": "Save"}],
            }
        if phase in ("focused", "selected"):
            return "observe_ui", {
                "root": self.picker_root,
                "mode": "visualText" if canvas else "fused",
            }
        if phase == "confirm":
            deadline = time.monotonic() + 3
            while "accepted" not in names and time.monotonic() < deadline:
                time.sleep(0.05)
                names = [e["event"] for e in self.events()]
            require(
                names.count("accepted") == 1 and "match" in names,
                "Expected exactly one accepted file",
            )
            return "find_roots", {"pid": pid}
        if phase == "title":
            verb = "Saved" if saving else "Accepted"
            title = re.escape(f"{verb} {self.expected.name}")
            require(
                re.search(
                    rf"^- @r\d+ window .* pid {pid} — {title} \(", message, re.MULTILINE
                ),
                "The Worker could not confirm the accepted filename in the receiving window",
            )
            require(names.count("accepted") == 1, "Repeated acceptance")
            if saving:
                require(
                    self.expected.read_bytes() == b"AmpleFile save fixture\n",
                    "Incorrect saved bytes",
                )
                require(
                    self.expected.with_name("Field Guide.txt").read_text()
                    == "Keep this file",
                    "Changed the decoy",
                )
            self.done = True
            return None
        state = re.search(r"state-[a-z0-9]+", message)
        require(state, f"No current picker observation at {phase}")
        if phase == "focus":
            actions = [{"action": "focus"}]
        elif phase in ("select", "choose"):
            if phase == "choose":
                require(
                    f"Selected {self.expected.name}" in message, "Selection missing"
                )
            elif not canvas:
                require(
                    'Button "Choose" [disabled]' in message,
                    "Choose should start disabled",
                )
            label = self.expected.name if phase == "select" else "Choose"
            if canvas:
                hits = re.findall(
                    rf'(@e\d+) RecognizedText "{re.escape(label)}"', message
                )
                require(len(hits) == 1, "Missing or ambiguous recognized label")
                actions = [{"action": "click", "ref": hits[0]}]
            else:
                actions = [{"action": "press", "label": label}]
        elif phase == "shortcut":
            if saving:
                require(
                    "Mac Save panel" in message and '"Untitled.txt"' in message,
                    "Missing Save context",
                )
                require(
                    'PopUpButton "Where:" = "Sample Picker"' in message,
                    "Wrong initial folder",
                )
            else:
                require(
                    'Button "Open" [disabled]' in message, "Open should start disabled"
                )
            actions = [{"action": "keypress", "keys": ["cmd", "shift", "g"]}]
        elif phase == "enter":
            field = re.search(r'(@e\d+) TextField "Go to Folder".*\[focused\]', message)
            require(field, "Path field missing")
            self.path_field = field[1]
            actions = [
                {"action": "keypress", "ref": field[1], "keys": ["cmd", "a"]},
                {"action": "typeText", "ref": field[1], "text": str(destination)},
            ]
        elif phase == "read":
            self.path_state = state[0]
            time.sleep(0.45)
            return "read_text", {"stateId": self.path_state, "ref": self.path_field}
        elif phase == "name":
            popup = re.search(
                r'(@e\d+) PopUpButton "Where:" = "Nested" .*readText', message
            )
            require(popup, "Wrong destination")
            self.folder_popup = popup[1]
            require('Button "Save" {press}' in message, "Save unavailable")
            field = re.search(
                r'(@e\d+) TextField "Save As:?" = "Untitled.txt" .*setValue', message
            )
            require(field, "Save As missing")
            self.name_field = field[1]
            actions = [
                {"action": "setText", "ref": field[1], "text": self.expected.name}
            ]
        elif phase == "verify_name":
            self.name_state = state[0]
            return "read_text", {"stateId": self.name_state, "ref": self.name_field}
        elif phase == "open":
            require(
                any(
                    str(self.expected) in line and "[selected]" in line
                    for line in message.splitlines()
                ),
                "Wrong selection",
            )
            require('Button "Open" {press}' in message, "Open unavailable")
            actions = [{"action": "press", "label": "Open"}]
        else:
            raise RuntimeError("Unexpected picker step")
        return "act_ui", {"stateId": state[0], "actions": actions}

    def next_call(self, history):
        output = [m["content"] for m in history if m["role"] == "tool"]
        results = [
            r
            if isinstance(r, str)
            else "\n".join(x["text"] for x in r if x["type"] == "text")
            for r in output
        ]
        if not results:
            return "find_roots", {"pid": 2147483647}
        if "Accessibility" in results[0]:
            raise RuntimeError(results[0])
        require("No roots" in results[0], "Expected an empty process lookup")
        if self.child is None:
            self.start()
        require(self.child.poll() is None, "Fixture closed early")
        pid = self.child.pid
        rows = [r for r in results[1:] if "No roots" not in r]
        if not rows:
            require(len(results) < 8, "Fixture missing from find_roots")
            time.sleep(0.25)
            return "find_roots", {"pid": pid}
        if self.picker:
            require(
                "No roots" not in results[-1], "Picker window could not be rediscovered"
            )
            return self.picker_call(rows)
        win = re.search(
            rf"^- (@r\d+) window .* pid {pid} — AmpleFile Computer Control Fixture",
            rows[0],
            re.MULTILINE,
        )
        require(win, "Wrong window or process")
        if len(rows) == 1:
            return "observe_ui", {
                "root": win[1],
                "mode": "fused" if (self.background or self.keyboard) else "visualText",
            }

        message = rows[-1]
        if self.interrupt and len(rows) == 4:
            require(
                "Outcome: uncertain" in message and "window moved" in message,
                f"Expected an interrupted gesture, got {message[:210]}",
            )
            self.verify_release()
            # A partial result is not permission to retry the drag. Get new
            # coordinates and check recovery with a separate hover only.
            return "observe_ui", {"root": win[1], "mode": "visualText"}
        if self.stop and len(rows) >= 4:
            raise RuntimeError("Worker returned to the provider after Stop")
        # A dispatched event can be unverified until the app reports its
        # effect. Check those events below. Never continue an interrupted batch.
        if re.search(r"Outcome: (did not work|uncertain \(stopped)", message):
            raise RuntimeError(message[:420])
        if self.keyboard:
            state = re.search(r"state-[a-z0-9]+", message)
            require(state, "No current state for keyboard input")
            batches = [
                ("focused", [{"action": "focus"}]),
                (
                    "edit",
                    [
                        {"action": "keypress", "keys": ["cmd", "a"]},
                        {"action": "typeText", "text": TEXT},
                    ],
                ),
                (
                    "shortcut",
                    [
                        {"action": "keypress", "keys": ["cmd", "k"]},
                        {"action": "press", "label": "Save"},
                    ],
                ),
            ]
            step = len(rows) - 2
            events = self.events()
            if step:
                expected = batches[step - 1][0]
                require(
                    any(e["event"] == expected for e in events),
                    f"Missing {expected} in fixture",
                )
            if step == len(batches):
                require(
                    [e["text"] for e in events if e["event"] == "save"] == [TEXT],
                    "Wrong saved text",
                )
                self.done = True
                return None
            return "act_ui", {"stateId": state[0], "actions": batches[step][1]}
        if self.background:
            if len(rows) == 2:
                state = re.search(r"state-[a-z0-9]+", message)
                field = re.search(
                    r'(@e\d+) TextField "Test Text" [^\n]*setValue', message
                )
                require(field and state, "Missing editable test field in the outline")
                return "act_ui", {
                    "stateId": state[0],
                    "actions": [
                        {"action": "setText", "ref": field[1], "text": TEXT},
                        {"action": "press", "label": "Save"},
                    ],
                }
            events = self.events()
            require(
                [e["text"] for e in events if e["event"] == "save"] == [TEXT],
                "Wrong saved text",
            )
            require(
                not any(e["event"] in ("keyDown", "mouseDown") for e in events),
                "Unexpected physical input",
            )
            self.done = True
            return None
        if "Screen Recording" in message and "Window image" not in message:
            raise RuntimeError(message[:280])
        observed = re.search(
            r"Window image (\d+) × (\d+) pixels, stateId (state-[a-z0-9]+)", message
        )
        require(
            observed, f"Missing current image state. Worker returned {message[:300]}"
        )
        width, height = map(int, observed.groups()[:2])
        images = [
            c["image_url"]["url"]
            for m in history
            if isinstance(m.get("content"), list)
            for c in m["content"]
            if c.get("type") == "image_url"
        ]
        expected_images = sum("Window image " in r for r in rows[1:])
        require(
            len(images) >= expected_images and images, "Missing successor screenshot"
        )
        png = base64.b64decode(images[-1].split(",")[1])
        require(
            png[:8] == b"\x89PNG\r\n\x1a\n"
            and struct.unpack(">II", png[16:24]) == (width, height),
            "The PNG must have the advertised dimensions",
        )
        print(f"Image {len(images)} at {width} × {height}", flush=True)
        require(
            "RecognizedText" in message or "RecognizedText" in rows[1], "Missing OCR"
        )
        if self.image_only:
            print(
                "Initial capture received. Let the user handle any macOS prompt.",
                flush=True,
            )
            time.sleep(self.image_only)
            self.done = True
            return None
        ready = next(e for e in self.events() if e["event"] == "ready")
        require(ready["pid"] == pid, "Incorrect process")
        require(
            abs(width / ready["frame"]["width"] - height / ready["frame"]["height"])
            < 0.02,
            "Aspect ratio changed",
        )

        def point(target):
            p = ready["targets"][target]
            return {
                "x": round(p["x"] * width / ready["frame"]["width"]),
                "y": round(p["y"] * height / ready["frame"]["height"]),
            }

        if self.interrupt and len(rows) >= 5:
            if len(rows) == 5:
                return "act_ui", {
                    "stateId": observed[3],
                    "actions": [{"action": "moveMouse", **point("field")}],
                }
            events = self.events()
            release = next(i for i, e in enumerate(events) if e["event"] == "mouseUp")
            after = events[release + 1 :]
            require(
                not any(
                    e["event"]
                    in {"scrollWheel", "mouseDown", "mouseUp", "mouseDragged", "drop"}
                    for e in after
                ),
                "Unexpected effect after interruption",
            )
            moves = [e for e in after if e["event"] == "mouseMoved"]
            require(
                moves
                and all(
                    abs(moves[-1]["point"][k] - ready["targets"]["field"][k]) <= 1
                    for k in ("x", "y")
                ),
                "The next movement did not reach the new field location",
            )
            self.done = True
            return None
        if self.interrupt or self.stop:
            actions = (
                [{"action": "focus"}]
                if len(rows) == 2
                else [
                    {
                        "action": "drag",
                        "path": [point("drag"), point("drop")],
                        "durationMs": 3000 if self.stop else 750,
                    },
                    {"action": "scroll", "scrollY": 90, **point("scroll")},
                ]
            )
            return "act_ui", {"stateId": observed[3], "actions": actions}
        if self.pointer or self.burst:
            check_step = pointer_burst if self.burst else pointer_step
            actions = check_step(len(rows) - 2, point, ready, self.events())
            if actions is None:
                self.done = True
                return None
            return "act_ui", {"stateId": observed[3], "actions": actions}

        batches = [
            [{"action": "focus"}],
            [
                dict(action="moveMouse", **point("field")),
                dict(action="click", **point("field")),
            ],
            [
                {"action": "keypress", "keys": ["cmd", "a"]},
                {"action": "typeText", "text": TEXT},
            ],
            [
                {"action": "keypress", "keys": ["cmd", "k"]},
                {"action": "press", "label": "Save"},
            ],
            [
                {
                    "action": "drag",
                    "path": [point("drag"), point("drop")],
                    "durationMs": 380,
                }
            ],
            [dict(action="scroll", scrollY=180, **point("scroll"))],
        ]
        step = len(rows) - 2
        if step:
            expected = ["focused", "mouseDown", "edit", "shortcut", "drop", "scroll"][
                step - 1
            ]
            require(
                any(e["event"] == expected for e in self.events()),
                f"Missing {expected} in fixture",
            )
        if step == len(batches):
            events = self.events()
            require(
                [e["text"] for e in events if e["event"] == "save"] == [TEXT],
                "Wrong saved text",
            )
            counts = events[-1]["counts"]
            require(
                counts.get("mouseMoved", 0) and counts.get("mouseDragged", 0),
                "No pointer motion",
            )
            require(
                counts.get("mouseUp") == counts.get("mouseDown") == 2,
                "Unpaired or extra clicks",
            )
            require(
                counts.get("drop") == counts.get("shortcut") == counts.get("save") == 1,
                "Unexpected repeated action",
            )
            print("Fixture events", json.dumps(counts, sort_keys=True))
            self.done = True
            return None
        return "act_ui", {"stateId": observed[3], "actions": batches[step]}


class LocalProvider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        history = body["messages"]
        fixture = self.server.fixture
        step = sum(m["role"] == "tool" for m in history)
        guide = re.search(
            r'Start amplefileCall at "([^"]+)"',
            "\n".join(
                str(m["content"])
                for m in history
                if m["role"] in ("system", "user", "developer")
            ),
        )
        delta = {"role": "assistant", "content": "Fixture check finished."}
        finish = "stop"
        if guide and body.get("tools") and not (fixture.done or fixture.error):
            try:
                call = fixture.next_call(history)
                if call:
                    name, args = call
                    print(
                        name,
                        ", ".join(a["action"] for a in args.get("actions", [])),
                        flush=True,
                    )
                    # Exercise the UUID sequence a live Worker chose on call ten.
                    suffix = format(step + 1, "06x" if fixture.picker else "06d")
                    args["amplefileCall"] = guide[1][:-6] + suffix
                    delta = {
                        "role": "assistant",
                        "tool_calls": [
                            {
                                "index": 0,
                                "id": f"fixture_{step}",
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": json.dumps(args),
                                },
                            }
                        ],
                    }
                    finish = "tool_calls"
            except Exception as exc:  # noqa: BLE001 - send a final response before surfacing test errors
                fixture.error = exc
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for data, reason in [(delta, None), ({}, finish)]:
            packet = {
                "id": "fixture",
                "object": "chat.completion.chunk",
                "created": 1,
                "model": "local",
                "choices": [{"index": 0, "delta": data, "finish_reason": reason}],
            }
            self.wfile.write(f"data: {json.dumps(packet)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


def run():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--keyboard",
        action="store_true",
        help="Test physical keyboard input without capturing images.",
    )
    mode.add_argument(
        "--background",
        action="store_true",
        help="Use only named controls and editable refs. No screen recording or physical input.",
    )
    mode.add_argument(
        "--image-only",
        type=int,
        choices=range(1, 76),
        metavar="SECONDS",
        help="Check image delivery alone. Keep the session open for 1–75 seconds for macOS notices.",
    )
    mode.add_argument(
        "--pointer",
        action="store_true",
        help="Exercise batched movement, modified clicks, multiple buttons, drags and both scroll axes.",
    )
    mode.add_argument(
        "--interrupt",
        action="store_true",
        help="Move the test window during a drag to verify that the Worker releases and stops.",
    )
    mode.add_argument(
        "--stop",
        action="store_true",
        help="Stop the disposable Worker Chat mid-drag and verify the mouse is released.",
    )
    mode.add_argument(
        "--burst",
        action="store_true",
        help="Send 24 immediate moves, five drags and a scroll in one batch.",
    )
    mode.add_argument(
        "--picker",
        choices=[
            "attached",
            "standalone",
            "save-attached",
            "save-standalone",
            "custom",
            "canvas",
        ],
        help="Use the system Open or Save panel, an accessible custom sheet or a drawn picker.",
    )
    args = parser.parse_args()
    os.umask(0o077)
    pi = shutil.which("pi")
    require(pi and APP.is_dir(), "Install Pi and the Rust development app first")
    subprocess.run(
        [
            "codesign",
            "--verify",
            "--deep",
            "--strict",
            '-R=identifier "com.amplefile.desktop.rust-development"',
            APP,
        ],
        check=True,
    )
    with ExitStack() as stack:
        directory = Path(
            stack.enter_context(tempfile.TemporaryDirectory(dir="/private/tmp"))
        )
        fixture = Fixture(directory, stack, args)
        manifest = APP / "Contents/Resources/computer-helper/manifest.json"
        digest = json.loads(manifest.read_text())["binarySha256"]
        helper = (
            Path.home()
            / "Library/Application Support/AmpleFile Rust Development/native-helpers"
            / "computer"
            / digest
            / "AmpleFile Rust Development Computer.app"
        )
        require(
            helper.is_dir(), "Use Check Permissions in the installed preview first."
        )
        server = stack.enter_context(HTTPServer(("127.0.0.1", 0), LocalProvider))
        server.fixture = fixture
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        home = directory / "home"
        state = directory / "state"
        folder = directory / "Orders"
        for d in [state, folder, home / ".local/bin", directory / "pi"]:
            d.mkdir(parents=True)
        (home / ".local/bin/pi").symlink_to(pi)
        model = {
            "id": "local",
            "name": "Local fixture",
            "reasoning": False,
            "input": ["text", "image"],
            "contextWindow": 1048576,
            "maxTokens": 1024,
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
        }
        provider = {
            "api": "openai-completions",
            "apiKey": "fixture",
            "baseUrl": f"http://127.0.0.1:{server.server_port}/v1",
            "models": [model],
        }
        (directory / "pi/models.json").write_text(
            json.dumps({"providers": {"amplefile-local": provider}})
        )
        (directory / "pi/settings.json").write_text('{"retry":{"enabled":false}}')
        env = {
            "AMPLEFILE_MAC_COMPUTER_HELPER": str(helper),
            "TMPDIR": str(directory) + "/",
            "HOME": home,
            "CFFIXED_USER_HOME": home,
            "PI_CODING_AGENT_DIR": directory / "pi",
            "PATH": f"{home}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
            "XDG_CONFIG_HOME": directory / "config",
            "XDG_DATA_HOME": directory / "data",
            "XDG_CACHE_HOME": directory / "cache",
            "AMPLEFILE_DESKTOP_STATE_DIR": state,
            "AMPLEFILE_CLI_STATE_DIR": state,
            "AMPLEFILE_STATE_DIR": state,
            "AMPLEFILE_DISABLE_LOGIN_SHELL_ENV": "1",
        }
        engine = subprocess.Popen(
            [BIN / "amplefile-engine", "--state-root", state], cwd=folder, env=env
        )

        def quit_engine():
            # Let the test Engine settle its Pi and title processes before
            # TemporaryDirectory removes their private working files.
            if engine.poll() is not None:
                return
            try:
                subprocess.run(
                    [BIN / "amplefile-desktop", "--quit"],
                    cwd=folder,
                    env=env,
                    check=True,
                    timeout=12,
                )
                engine.wait(timeout=12)
            finally:
                stop(engine)

        stack.callback(quit_engine)

        def cli(*args):
            cmd = [BIN / "amplefile", *args, "--json"]
            result = subprocess.run(
                cmd,
                cwd=folder,
                env=env,
                capture_output=True,
                text=True,
                timeout=110,
                check=False,
            )
            require(not result.returncode, result.stderr[:250] or result.stdout[:250])
            return json.loads(result.stdout)["data"]

        for _ in range(80):
            try:
                cli("requests", "list")
                break
            except RuntimeError:
                require(engine.poll() is None, "Test engine exited")
                time.sleep(0.1)
        cid = cli("connected-folders", "register", "--path", folder)["connectedFolder"][
            "id"
        ]
        cli(
            "connected-folders",
            "worker",
            "model",
            "--connected-folder",
            cid,
            "--provider",
            "pi",
            "--model",
            "amplefile-local/local",
        )
        sent = cli(
            "chat",
            "send",
            "--connected-folder",
            cid,
            "--new",
            "--message",
            "Test the disposable AmpleFile Computer Control Fixture only, using the local test script.",
            "--request-id",
            str(uuid.uuid4()),
        )
        if args.stop:
            fixture.wait_for_drag()
            stopped = cli(
                "chat",
                "abort",
                "--connected-folder",
                cid,
                "--conversation",
                sent["conversationId"],
                "--request-id",
                str(uuid.uuid4()),
            )
            require(stopped.get("aborted") is True, "Stop was not accepted")
            # chat wait asks for a result. A stopped turn has no result.
            deadline = time.monotonic() + 10
            while True:
                status = cli(
                    "chat",
                    "status",
                    "--connected-folder",
                    cid,
                    "--task",
                    sent["taskId"],
                )
                if (
                    status["task"]["state"] == "aborted"
                    and status["waitState"] == "settled"
                ):
                    break
                require(time.monotonic() < deadline, "Aborted Worker did not settle")
                time.sleep(0.05)
            fixture.verify_release()
            fixture.done = True
        else:
            cli(
                "chat",
                "wait",
                "--connected-folder",
                cid,
                "--task",
                sent["taskId"],
                "--timeout",
                "95",
            )
        if fixture.error:
            raise fixture.error
        require(fixture.done, "No completed Computer Control run")
        if args.picker:
            print(
                f"PASS {args.picker} picker, exact file accepted once and receiving title verified"
            )
        elif args.stop:
            print("PASS Stop during active drag, released once, no drop or scroll")
        elif args.interrupt:
            print(
                "PASS drag stopped on window movement, released once, skipped queued scroll and recovered with a new observation"
            )
        elif args.burst:
            print("PASS 24 immediate moves, five drags and a scroll in one batch")
        elif args.pointer:
            print(
                "PASS Worker pointer batches, modified double click, right and middle buttons, waypoint and immediate drops, two-axis scroll"
            )
        elif args.image_only:
            print("PASS Worker received a screenshot and OCR without posting input")
        elif args.keyboard:
            print(
                f"PASS Worker focused the new window, typed {TEXT!r}, sent the shortcut and saved exactly once"
            )
        elif args.background:
            print(
                f"PASS Worker found the new window, edited text and saved {TEXT!r} once without physical input"
            )
        else:
            print(
                "PASS Worker, image transport, activation, input, Save, drag and scroll"
            )


if __name__ == "__main__":
    try:
        run()
    except RuntimeError as error:
        raise SystemExit(str(error))
