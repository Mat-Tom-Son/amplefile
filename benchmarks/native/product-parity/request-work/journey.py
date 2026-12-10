#!/usr/bin/env python3
"""Drive a delegated request through its real X11 window and Engine."""
import argparse
from contextlib import contextmanager
import ctypes
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import subprocess
import sys
import time
import uuid

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "worker-chat"))
from run import until
from x11 import Display


class PaintedText:
    """Read painted controls from the window, including ones without AT-SPI nodes."""

    def __init__(self):
        lib = ctypes.CDLL("libtesseract.so.5.5")

        def bind(name, result, *arguments):
            fn = getattr(lib, "Tess" + name)
            fn.restype = result
            fn.argtypes = arguments
            return fn

        ptr = ctypes.c_void_p
        number = ctypes.c_int
        string = ctypes.c_char_p
        self.api = bind("BaseAPICreate", ptr)()
        assert bind("BaseAPIInit3", number, ptr, string, string)(self.api, None, b"eng") == 0
        self.page_mode = bind("BaseAPISetPageSegMode", None, ptr, number)
        self.set_image = bind("BaseAPISetImage", None, ptr, string, number, number, number, number)
        self.delete = bind("BaseAPIDelete", None, ptr)
        self.recognize = bind("BaseAPIRecognize", number, ptr, ptr)
        self.iterator = bind("BaseAPIGetIterator", ptr, ptr)
        self.delete_iter = bind("ResultIteratorDelete", None, ptr)
        self.page = bind("ResultIteratorGetPageIterator", ptr, ptr)
        self.next = bind("ResultIteratorNext", number, ptr, number)
        self.text = bind("ResultIteratorGetUTF8Text", ptr, ptr, number)
        self.delete_text = bind("DeleteText", None, ptr)
        self.first = bind("PageIteratorIsAtBeginningOf", number, ptr, number)
        self.bounds = bind("PageIteratorBoundingBox", number, ptr, number,
                           *[ctypes.POINTER(number)] * 4)

    def lines(self, image, left, top, width, height, *, high_contrast=False):
        crop = image.crop((left, top, left + width, top + height)).convert("L")
        if high_contrast:
            threshold = 90 if height < 40 else 126
            crop = crop.point(lambda value: 0 if value > threshold else 255)
        crop = crop.resize((width * 2, height * 2))
        data = crop.tobytes()
        self.page_mode(self.api, 7 if height < 40 else 11)
        self.set_image(self.api, data, crop.width, crop.height, 1, crop.width)
        assert self.recognize(self.api, None) == 0
        iterator = self.iterator(self.api)
        if not iterator:
            return []
        page = self.page(iterator)
        lines = [[]]
        word, line = 3, 2
        try:
            while True:
                if self.first(page, line) and lines[-1]:
                    lines.append([])
                text = self.text(iterator, word)
                if text:
                    try:
                        box = [ctypes.c_int() for _ in range(4)]
                        if self.bounds(page, word, *(ctypes.byref(edge) for edge in box)):
                            x, y, right, bottom = [edge.value for edge in box]
                            lines[-1].append((ctypes.string_at(text).decode(),
                                              left + (x + right) // 4, top + (y + bottom) // 4))
                    finally:
                        self.delete_text(text)
                if not self.next(iterator, word):
                    break
        finally:
            self.delete_iter(iterator)
        return [(" ".join(word for word, _, _ in words), words) for words in lines]


@contextmanager
def request_work_engine(binary, state, env, output):
    log_path = output / "engine.log"
    with log_path.open("w") as log:
        engine = subprocess.Popen([binary, "--state-root", state], env=env,
                                  stdout=log, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 45
            while not (state / "native-host/cli-session").is_file():
                if (code := engine.poll()) is not None:
                    raise RuntimeError(f"The request fixture Engine exited with {code}. See {log_path}")
                if time.monotonic() >= deadline:
                    raise RuntimeError(f"The request fixture Engine did not publish its session. See {log_path}")
                time.sleep(.05)
            yield
        finally:
            if engine.poll() is None:
                engine.terminate()
                try:
                    engine.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    engine.kill()
                    engine.wait()


def main(activate_work_control=None, select_work_chat=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--build", type=Path, default=Path("target/debug"))
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--no-ai", action="store_true", help="check a refused send and its draft")
    modes.add_argument("--chat-notice", action="store_true", help="dismiss a Chat error and retry a failed transcript read")
    modes.add_argument("--opening-send", action="store_true", help="press Return while the running Chat is still loading")
    modes.add_argument("--question-card", action="store_true", help="check a native structured question")
    modes.add_argument("--single-choice", action="store_true", help="submit a native question by clicking a choice")
    modes.add_argument("--panel-history", action="store_true", help="remember History across folder changes and relaunch")
    modes.add_argument("--folder-size", action="store_true", help="check automatic, partial, cached and failed folder sizes")
    modes.add_argument("--tour", action="store_true", help="walk through the returning tour with no Chats")
    modes.add_argument("--tour-suggestions", action="store_true", help="check the tour uses existing folder suggestions")
    modes.add_argument("--first-tour", action="store_true", help="use the real file controls in the first tour")
    modes.add_argument("--customize-model", action="store_true", help="save a Worker model in Customize")
    modes.add_argument("--transcript-navigation", action="store_true", help="navigate a long Chat with the wheel and keyboard")
    modes.add_argument("--steps", action="store_true", help="check the saved reply's work steps")
    modes.add_argument("--acp-peer", type=Path, help="check Context with the harness_protocols fixture")
    modes.add_argument("--native-child-peer", type=Path, help="open nested Child Chat steps from the harness_protocols fixture")
    modes.add_argument("--interrupted-reply", action="store_true", help="continue an interrupted reply")
    modes.add_argument("--landing", action="store_true", help="check a saved Turn Summary and suggested follow-up")
    options = parser.parse_args()
    output, build = options.output.resolve(), options.build.resolve()
    assert os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "Use dbus-run-session"
    display_name = os.environ["DISPLAY"].split(".")[0].encode()
    for process in Path("/proc").glob("[0-9]*"):
        try:
            if ((process / "comm").read_text().strip() == "Xvfb"
                    and display_name in (process / "cmdline").read_bytes().split(b"\0")):
                break
        except OSError:
            continue
    else:
        raise RuntimeError("Use a private Xvfb display")
    output.mkdir()
    home, state, bin_dir = (output / name for name in ("home", "state", "bin"))
    parent, child = output / "Workshop", output / "Research"
    for folder in (home, state, bin_dir, parent, child, output / "runtime"):
        folder.mkdir(mode=0o700)
    choices = state / "requests"
    choices.mkdir()
    (choices / "settings.json").write_text('{"version":1,"continuationsEnabled":false}\n')
    (state / "native-window").mkdir()
    if not options.first_tour:
        (state / "native-window/tour-done.json").write_text("true\n")
    fixture = Path(__file__).resolve().parents[1] / "worker-chat/pi-fixture.py"
    if options.acp_peer:
        (bin_dir / "copilot").symlink_to(options.acp_peer.resolve())
    elif options.native_child_peer:
        codex = bin_dir / "codex"
        peer = shlex.quote(str(options.native_child_peer.resolve()))
        codex.write_text(f'#!/bin/sh\nif [ "$1" = --version ]; then echo codex-cli 0.141.0; exit; fi\nexec {peer} "$@"\n')
        codex.chmod(0o700)
    elif options.question_card or options.single_choice:
        shutil.copy(Path(__file__).with_name("claude-fixture.py"), bin_dir / "claude")
        (bin_dir / "claude").chmod(0o700)
    elif not options.no_ai:
        shutil.copy(fixture, bin_dir / "pi")
        (bin_dir / "pi").chmod(0o700)
    if options.steps:
        opener = bin_dir / "xdg-open"
        opener.write_text('#!/bin/sh\nprintf "%s\\n" "$1" > "$HOME/fixture-opened"\n')
        opener.chmod(0o700)
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(output / "config"),
               XDG_DATA_HOME=str(output / "data"), XDG_CACHE_HOME=str(output / "cache"),
               XDG_RUNTIME_DIR=str(output / "runtime"), AMPLEFILE_DESKTOP_STATE_DIR=str(state),
               AMPLEFILE_STATE_DIR=str(state), AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
               XDG_SESSION_TYPE="x11", PATH=f"{bin_dir}:/usr/bin:/bin")
    if options.first_tour:
        (home / "Documents").mkdir()
        (home / "Downloads").mkdir()
        (output / "config").mkdir()
        (output / "config/user-dirs.dirs").write_text(
            'XDG_DOCUMENTS_DIR="$HOME/Documents"\nXDG_DOWNLOAD_DIR="$HOME/Downloads"\n')
    if not (options.steps or options.interrupted_reply or options.chat_notice or options.opening_send):
        env["AMPLEFILE_WORK_JOURNEY"] = "1"
    env.pop("WAYLAND_DISPLAY", None)
    if options.single_choice:
        env["AMPLEFILE_SINGLE_CHOICE"] = "1"
    if options.customize_model:
        env["AMPLEFILE_CUSTOMIZE_JOURNEY"] = "1"
    if options.tour_suggestions:
        env["AMPLEFILE_TOUR_SUGGESTIONS"] = "1"
    if options.no_ai:
        env["PATH"] = str(bin_dir)
    capture = shutil.which("import")
    display = Display()
    ocr = PaintedText()
    desktop = build / "amplefile-desktop"
    cli = build / "amplefile"
    observed = {}
    detailed_ocr = any((options.question_card, options.single_choice, options.interrupted_reply,
                       options.steps, options.landing, options.acp_peer, options.panel_history,
                       options.folder_size, options.tour, options.first_tour, options.customize_model,
                       options.native_child_peer, options.tour_suggestions))

    def act(*args):
        result = subprocess.run([cli, *args, "--request-id", str(uuid.uuid4()), "--json"],
                                env=env, capture_output=True, text=True, timeout=20)
        assert result.returncode == 0, (args, result.stdout, result.stderr)
        return json.loads(result.stdout)["data"]

    def screenshot():
        frame = subprocess.check_output([capture, "-window", "root", "png:-"], env=env)
        image = Image.open(io.BytesIO(frame))
        assert image.size == (1280, 800), image.size
        return frame, image

    def visible(name, labels, rectangle=(946, 72, 334, 665), on_miss=None):
        def painted():
            frame, image = screenshot()
            lines = ocr.lines(image, *rectangle)
            if detailed_ocr or "Continue with Saved Results" in labels or rectangle[3] < 40:
                lines.extend(ocr.lines(image, *rectangle, high_contrast=True))
            positions = {}
            for label in labels:
                # Tesseract can read the capital I in Inter as a vertical bar.
                literal = re.escape(label).replace(r"\ I\ ", r"\ [I|]\ ")
                pattern = re.compile(r"\b" + literal.replace(r"\.", r"\.\s*").replace("'", "['’]") + r"\b", re.IGNORECASE)
                for content, words in sorted(lines, key=lambda row: len(row[0])):
                    match = pattern.search(content)
                    if match:
                        offset = 0
                        for word, x, y in words:
                            offset += len(word) + 1
                            if offset > match.start():
                                positions[label] = (x, y)
                                break
                        break
            if len(positions) == len(labels):
                if name:
                    (output / f"{name}.png").write_bytes(frame)
                    observed[name] = {"visible": list(labels), "sha256": hashlib.sha256(frame).hexdigest()}
                return positions
            (output / "latest.png").write_bytes(frame)
            (output / "latest.txt").write_text(str([line for line, _ in lines]))
            if on_miss:
                on_miss()
        return until(painted, ", ".join(labels))

    def click(label, rectangle=(946, 72, 334, 665)):
        position = visible(None, [label], rectangle)[label]
        if activate_work_control is None or not activate_work_control(label):
            display.click(*position)
        return position

    def absent(label, rectangle=(946, 72, 334, 665)):
        _, frame = screenshot()
        lines = ocr.lines(frame, *rectangle) + ocr.lines(frame, *rectangle, high_contrast=True)
        assert not any(label.casefold() in text.casefold() for text, _ in lines), lines

    def scope(folder):
        return ("--connected-folder", folder.name)

    def select_folder_chat(folder, title):
        if select_work_chat is not None:
            select_work_chat(folder.name, title)
            return
        click(folder.name, (0, 65, 215, 410))
        click(title, (0, 200, 215, 545))

    def work_record(chat):
        with (choices / "requests.jsonl").open() as records:
            # The Engine can append while a window journey polls the journal.
            matches = [row for line in records
                       if line.endswith("\n") and (row := json.loads(line))["owner"]["conversationId"] == chat]
        return matches[-1]

    def gate(folder, phase):
        return home / "peer" / f"{folder.name}-{phase}"

    with request_work_engine(build / "amplefile-engine", state, env, output), \
            (output / "desktop.log").open("w") as log:
        launch_folder = parent
        if options.folder_size:
            launch_folder = output / "Plain"
            launch_folder.mkdir()
            (launch_folder / "sample.txt").write_bytes(b"x" * 16384)
        app = subprocess.Popen([desktop, launch_folder], env=env, stdout=log, stderr=log,
                               start_new_session=True)
        try:
            first_window = until(lambda: display.client("AmpleFile"), "1280×800 window before folder registration")
            display.focus(first_window)
            if options.first_tour:
                center = (250, 140, 770, 570)
                visible("first-tour-opening", ["AmpleFile is a file manager"], center)
                display.key("Return")
                visible(None, ["Connect Any Folder"], center)
                display.key("Return")
                make_card = (235, 49, 330, 410)
                visible(None, ["Try a Folder"], make_card)
                fixture = home / "Documents/AmpleFile"
                fixture.write_text("An existing file")
                display.key("Return")
                visible("create-refused", ["AmpleFile couldn't make the folder"], make_card)
                assert fixture.read_text() == "An existing file"
                click("Choose Another Folder", make_card)
                visible("standard-folders", ["Documents", "Downloads", "Choose a Folder", "New Folder"], make_card)
                fixture.unlink()
                display.click(319, 189)
                visible("wait-for-open", ["Double-click AmpleFile to open it"], (220, 60, 1000, 560))
                fixture.rmdir()
                visible("created-folder-missing", ["AmpleFile couldn't find the folder"], (220, 60, 1000, 560))
                fixture.mkdir()
                visible(None, ["AmpleFile"], (263, 119, 116, 30))
                display.click(304, 134)
                display.click(304, 134)
                visible("wait-for-connect", ["Click Connect This Folder in Info"], (220, 60, 1060, 560))
                obstacle = fixture / ".amplefile"
                obstacle.write_text("This file prevents creating folder metadata.")
                click("Connect This Folder", (978, 90, 295, 650))
                visible("connect-refused", ["AmpleFile couldn't connect this folder"], (220, 60, 1060, 560))
                obstacle.unlink()
                click("Connect This Folder", (978, 90, 295, 650))
                until((fixture / ".amplefile/connected-folder.json").exists, "connected through Info")
                connected_card = (235, 205, 320, 235)
                visible(None, ["Connected Folder", "Skip"], connected_card)
                click("Skip", connected_card)
                offer = visible("setup-offer", ["Set Up This Folder", "Set Up for Me", "No Thanks"],
                                (946, 72, 334, 700))
                frame = Image.open(output / "setup-offer.png").convert("RGB")
                primary = frame.getpixel((offer["Set Up for Me"][0], offer["Set Up for Me"][1] - 9))
                secondary = frame.getpixel((offer["No Thanks"][0], offer["No Thanks"][1] - 9))
                assert max(primary) - min(primary) > max(secondary) - min(secondary) + 32
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-129", "FE-PANEL-134", "FE-PANEL-135", "FE-PANEL-136"],
                    "states": observed,
                }, indent=2) + "\n")
                return
            act("connected-folders", "register", "--path", str(parent))
            root_chat = "brief-review"
            transcript = parent / ".amplefile/conversations" / f"{root_chat}.jsonl"
            transcript.parent.mkdir(exist_ok=True)
            transcript.write_text('{"id":"title","kind":"conversation_title","role":"system",'
                                  '"content":"Brief Review","createdAt":"2026-01-01T12:00:00Z"}\n')
            if options.opening_send:
                act("connected-folders", "worker", "model", *scope(parent),
                    "--provider", "pi", "--model", "fixture/chat-fixture")
                act("chat", "send", *scope(parent), "--conversation", root_chat,
                    "--message", "fixture waiting")
                calls = home / "peer/calls.jsonl"
                until(lambda: calls.exists() and "fixture waiting" in calls.read_text(),
                      "running Pi turn")
                display.key("Control_L+r", "Control_L+r")
                click("Workshop", (0, 65, 215, 410))
                position = visible(None, ["Brief Review"], (0, 200, 215, 545))["Brief Review"]
                engine_command = [os.fsencode(build / "amplefile-engine"),
                                  b"--desktop-state-root", os.fsencode(state)]
                matches = []
                for entry in Path("/proc").glob("[0-9]*/cmdline"):
                    try:
                        if entry.read_bytes().split(b"\0")[:-1] == engine_command:
                            matches.append(int(entry.parent.name))
                    except OSError:
                        continue
                [pid] = matches
                engine = os.pidfd_open(pid)
                try:
                    signal.pidfd_send_signal(engine, signal.SIGSTOP)
                    try:
                        display.click(*position)
                        visible("opening", ["Loading Chat"], (978, 309, 285, 220))
                        display.type("use the latest figures")
                        display.key("Return")
                        visible("draft-during-read", ["use the latest figures"], (991, 719, 218, 36))
                    finally:
                        signal.pidfd_send_signal(engine, signal.SIGCONT)
                finally:
                    os.close(engine)
                visible("steered-reply", ["The steered reply is finished"])
                steers = [json.loads(line) for line in calls.read_text().splitlines()]
                assert [row["message"] for row in steers if row["type"] == "steer"] == ["use the latest figures"]
                (output / "receipt.json").write_text(json.dumps({
                    "finding": "FE-PANEL-085", "states": observed, "steers": 1,
                }, indent=2) + "\n")
                return
            if options.chat_notice:
                with transcript.open("a") as saved:
                    saved.write('{"id":"earlier","role":"user","content":"Read the introduction",'
                                '"createdAt":"2026-01-01T12:01:00Z"}\n')
                act("connected-folders", "worker", "model", *scope(parent),
                    "--provider", "pi", "--model", "fixture/chat-fixture")
                display.key("Control_L+r", "Control_L+r")
                click("Workshop", (0, 65, 215, 410))
                click("Brief Review", (0, 200, 215, 545))
                visible(None, ["Read the introduction"])
                models = state / "engine/harness-choices.json"
                valid = models.read_bytes()
                models.write_text("corrupt disposable model settings")
                display.type("Review the draft")
                display.key("Return")
                visible("notice", ["Check or restore", "Dismiss", "Try Again"])
                click("Dismiss")
                visible("draft-retained", ["Review the draft"], (991, 719, 218, 36))
                absent("Try Again")
                display.click(1040, 738)
                display.key("Return")
                visible(None, ["Try Again"])
                models.write_bytes(valid)
                click("Try Again")
                visible("sent-after-retry", ["A reply from the fixture"])
                messages = [json.loads(line) for line in transcript.read_text().splitlines()]
                assert sum(m["content"].casefold() == "review the draft" for m in messages) == 1

                subprocess.run([desktop, "--quit"], env=env, timeout=8, check=True)
                app.wait(timeout=8)
                saved = transcript.with_suffix(".held")
                transcript.rename(saved)
                app = subprocess.Popen([desktop], env=env, stdout=log, stderr=log,
                                       start_new_session=True)
                restored_window = until(lambda: display.client(parent.name), "reopened file window")
                display.focus(restored_window)
                visible("unavailable-chat", ["This Chat is unavailable", "Try Again"])
                saved.rename(transcript)
                click("Try Again")
                visible("recovered-chat", ["A reply from the fixture"])
                subprocess.run([desktop, "--quit"], env=env, timeout=8, check=True)
                app.wait(timeout=8)
                tabs_path = state / "native-window/tabs.json"
                tabs = json.loads(tabs_path.read_text())
                tabs["tabs"][tabs["active"]]["view"]["chat"][1] = "empty-chat"
                tabs_path.write_text(json.dumps(tabs))
                (transcript.parent / "empty-chat.jsonl").write_text(
                    '{"id":"title","kind":"conversation_title","role":"system",'
                    '"content":"Empty Chat","createdAt":"2026-01-01T12:00:00Z"}\n'
                )
                app = subprocess.Popen([desktop], env=env, stdout=log, stderr=log,
                                       start_new_session=True)
                restored_window = until(lambda: display.client(parent.name), "reopened file window")
                display.focus(restored_window)
                visible("empty-chat-folder", ["Workshop"], (989, 310, 273, 230))
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-070", "FE-PANEL-072"], "states": observed,
                    "admittedMessages": 1,
                }, indent=2) + "\n")
                return
            if options.native_child_peer:
                act("chat", "send", *scope(parent), "--conversation", root_chat,
                    "--harness", "codex", "--model", "fast", "--message", "inspect child protocol")
                display.key("Control_L+r", "Control_L+r")
                select_folder_chat(parent, "Brief Review")
                content = (965, 94, 309, 590)
                trail = visible("parent-turn", ["inspect child protocol", "reader", "Working"], content)
                assert trail["inspect child protocol"][1] < trail["reader"][1], trail
                click("reader", content)
                click("reviewer", content)
                visible("native-child", ["Check tax", "Ran printf", "Edited a file", "Which format"], content)
                click("Ran printf", content)
                visible("child-command", ["Recorded Command", "Check the figures"], (974, 219, 294, 56))
                click("Edited a file", content)
                visible("child-edit", ["Captured when this edit completed", "verified figures"], content)
                click("Text", content)
                visible("child-reply", ["Child-only result"], content)
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-080", "FE-PANEL-081"], "states": observed,
                }, indent=2) + "\n")
                return
            if options.landing:
                with transcript.open("a") as log:
                    for index, title in enumerate(("Old brief summary", "Checked the workshop brief")):
                        log.write(json.dumps({
                            "id": f"landing-{index}", "role": "assistant",
                            "content": "The brief is ready.", "createdAt": "2026-01-01T12:01:00Z",
                            "landing": {"summary": title, "nextActions": ["Check the outline"],
                                        "followUpPrompt": "Expand the outline"},
                        }) + "\n")
                before = transcript.read_bytes()
                display.key("Control_L+r", "Control_L+r")
                select_folder_chat(parent, "Brief Review")
                visible("latest-landing", ["Turn Summary", "Checked the workshop brief"])
                click("Expand the outline", (950, 620, 330, 130))
                visible("draft-filled", ["Expand the outline"], (991, 710, 200, 53))
                assert transcript.read_bytes() == before
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-066", "FE-PANEL-067"], "states": observed,
                    "transcriptUnchanged": True,
                }, indent=2) + "\n")
                return
            if options.no_ai:
                with transcript.open("a") as log:
                    log.write('{"id":"earlier","role":"user","content":"Read the introduction",'
                              '"createdAt":"2026-01-01T12:01:00Z"}\n')
                before = transcript.read_bytes()
                display.key("Control_L+r", "Control_L+r")
                select_folder_chat(parent, "Brief Review")
                display.click(1045, 737)
                display.type("Review the draft")
                display.key("Return")
                visible("setup", ["Connect Your AI"], (300, 55, 700, 680))
                display.key("Escape")
                visible("draft-retained", ["Review the draft"], (1005, 728, 115, 20))
                assert transcript.read_bytes() == before
                (output / "receipt.json").write_text(json.dumps({
                    "finding": "FE-PANEL-040", "window": [1280, 800], "states": observed,
                    "transcriptUnchanged": True,
                }, indent=2) + "\n")
                return
            if options.question_card or options.single_choice:
                act("chat", "send", *scope(parent), "--conversation", root_chat,
                    "--harness", "claude", "--model", "smoke-model", "--message", "Prepare a brief")
                display.key("Control_L+r", "Control_L+r")
                select_folder_chat(parent, "Brief Review")
                labels = ["Workshop asks", "Source material", "Which sources should I use",
                          "Annual report", "Audited numbers", "annual.pdf", "Workshop notes",
                          "Planning notes", "notes.txt"]
                if not options.single_choice:
                    labels.append("Choose at least 2")
                visible("question-card", labels)
                click("Annual report")
                answer_file = parent / "answer.json"
                if options.single_choice:
                    expected = "Annual report"
                else:
                    display.click(1120, 534)
                    assert not answer_file.exists(), "A single choice satisfied the two-choice minimum"
                    click("Workshop notes")
                    click("Send Answer")
                    expected = "Annual report, Workshop notes"
                until(answer_file.exists, "answer delivered to the native peer")
                answer = json.loads(answer_file.read_text())
                assert answer == {"Which sources should I use?": expected}, answer
                visible("question-answered", ["I will use both sources"])
                (output / "receipt.json").write_text(json.dumps({
                    "finding": "FE-PANEL-076" if options.single_choice else "FE-PANEL-074", "window": [1280, 800], "states": observed,
                    "answer": answer,
                }, indent=2) + "\n")
                return
            if options.customize_model:
                act("connected-folders", "worker", "model", *scope(parent),
                    "--provider", "pi", "--model", "fixture/chat-fixture")
                display.key("Control_L+r", "Control_L+r")
                click("Workshop", (0, 170, 220, 200))
                click("Customize")
                visible("customize-dialog", ["Customize Connected Folder"], (350, 48, 580, 730))
                assert display.client("Customize Connected Folder", (500, 600)) is None
                contents = (360, 84, 560, 620)
                scroll = lambda: display.click(700, 600, button=5)
                fields = visible("customize-worker-model", ["Fixture Model", "Instructions"],
                                 contents, on_miss=scroll)
                display.click(*fields["Fixture Model"])
                model = visible("customize-model-options", ["Second Fixture Model"],
                                contents, on_miss=scroll)["Second Fixture Model"]
                display.click(*model)
                expected = {"provider": "pi", "id": "fixture/chat-secondary"}
                until(lambda: act("connected-folders", "worker", "show", *scope(parent))["model"] == expected,
                      "saved folder model")
                display.key("Escape")
                (output / "receipt.json").write_text(json.dumps({
                    "finding": "FE-PANEL-119", "window": [1280, 800], "states": observed,
                    "savedModel": expected,
                }, indent=2) + "\n")
                return
            if options.transcript_navigation:
                with transcript.open("a") as log:
                    for number in range(1, 2001):
                        log.write(json.dumps({
                            "id": f"entry-{number}", "role": "assistant",
                            "content": ("First saved reply" if number == 1 else
                                        "Last saved reply" if number == 2000 else f"Reply number {number}"),
                            "createdAt": "2026-01-01T12:01:00Z",
                        }) + "\n")
                display.key("Control_L+r", "Control_L+r")
                select_folder_chat(parent, "Brief Review")
                visible("navigation-open", ["Last saved reply"])
                for _ in range(4):
                    display.click(1110, 480, button=4)
                visible("away-from-latest", ["Latest"])
                click("Latest")
                visible("follow-latest", ["Last saved reply"])
                display.click(1030, 655)
                display.key("Home")
                visible("first-reply", ["First saved reply"])
                display.key("End")
                visible("keyboard-latest", ["Last saved reply"])
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-068", "FE-PANEL-083"], "window": [1280, 800],
                    "states": observed, "savedMessages": 2000,
                }, indent=2) + "\n")
                return
            if options.tour or options.tour_suggestions:
                display.key("Control_L+r", "Control_L+r")
                click("Workshop", (0, 170, 220, 200))
                marker = state / "native-window/tour-done.json"
                marker.unlink()
                entire_window = (12, 45, 1256, 720)
                if options.tour_suggestions:
                    visible("default-suggestions", ["Organize this folder"])
                    act("connected-folders", "worker", "model", *scope(parent),
                        "--provider", "pi", "--model", "fixture/chat-fixture")
                    click("home", (0, 112, 220, 90))
                    click("Workshop", (0, 170, 220, 200))
                    visible("written-suggestion", ["Outline the cedar delivery"])
                    calls = home / "peer/calls.jsonl"
                    before = calls.read_bytes()
                display.key("Control_L+comma")
                click("About", entire_window)
                click("Take the Tour", entire_window)
                visible(None, ["AmpleFile is a file manager"], entire_window)
                for label in ("Connect Any Folder", "These are the folders", "Workers run on these apps",
                              "Type a request for this folder"):
                    display.key("Return")
                    visible(None, [label], entire_window)
                if options.tour_suggestions:
                    visible("tour-suggestion", ["Outline the cedar delivery"], entire_window)
                    assert calls.read_bytes() == before
                    display.key("Escape")
                    until(marker.exists, "completed tour")
                    (output / "receipt.json").write_text(json.dumps({
                        "finding": ["FE-PANEL-138", "FE-PANEL-139", "FE-PANEL-140"],
                        "states": observed, "additionalSuggestionPrompts": 0,
                    }, indent=2) + "\n")
                    return
                display.key("Return")
                visible("empty-chats", ["Your Chats will appear here"], entire_window)
                display.key("Return")
                visible(None, ["Open History to see what changed"], entire_window)
                display.key("Return")
                visible("settings", ["change the Worker Model"], entire_window)
                _, image = screenshot()
                text = [line for line, _ in ocr.lines(image, *entire_window)]
                assert all("open settings…" not in line.lower() and line.lower() != "open settings"
                           for line in text), text
                # Done and Skip are the two controls at this step. The first
                # Tab reaches Skip and Return closes the tour.
                display.key("Tab", "Return")
                until(marker.exists, "completed tour")
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-133", "FE-PANEL-137"], "window": [1280, 800],
                    "states": observed, "settingsShortcutAbsent": True,
                }, indent=2) + "\n")
                return
            if options.folder_size:
                sample, other, partial, blocked = (
                    parent / name for name in ("Sample", "Another", "Partial", "Unavailable"))
                for folder in (sample, other, partial, blocked):
                    folder.mkdir()
                (sample / "sample.txt").write_bytes(b"x" * 2048)
                (other / "other.txt").write_bytes(b"x" * 8192)
                (partial / "visible.txt").write_bytes(b"x" * 4096)
                hidden_contents = partial / "No permission"
                hidden_contents.mkdir()
                hidden_contents.chmod(0)
                blocked.chmod(0)
                try:
                    display.key("Control_L+i")
                    visible("unmeasured-current-folder", ["Calculate Size"])
                    click("Calculate Size")
                    visible("measured-current-folder", ["16 KB"])
                    display.key("Control_L+r", "Control_L+r")
                    click("Workshop", (0, 170, 220, 200))
                    files_rect = (250, 120, 450, 530)
                    click("Sample", files_rect)
                    visible("automatic-size", ["Size", "2.0 KB", "Contains", "1 item"])
                    click("Another", files_rect)
                    visible("other-size", ["Size", "8.0 KB"])
                    (sample / "sample.txt").write_bytes(b"x" * 5120)
                    click("Sample", files_rect)
                    visible("cached-size", ["Size", "2.0 KB"])
                    click("Partial", files_rect)
                    positions = visible("partial-size", ["At least 4.0 KB", "More than 2 items"])
                    display.move(*positions["At least 4.0 KB"])
                    visible("partial-size-detail", ["Some items couldn't be read"], (810, 80, 470, 610))
                    click("Unavailable", files_rect)
                    visible("failed-size", ["Couldn't measure", "Try Again"])
                    blocked.chmod(0o700)
                    click("Try Again")
                    visible("retried-size", ["Size", "Contains", "0 items"])
                    display.key("Control_L+f")
                    display.type("sample")
                    click("sample.txt", (240, 90, 685, 560))
                    visible("search-result-info", ["sample.txt", "5.0 KB"])
                    click("History", (950, 40, 320, 90))
                    visible("search-result-history", ["Versions"])
                finally:
                    hidden_contents.chmod(0o700)
                    blocked.chmod(0o700)
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-099", "FE-PANEL-100", "FE-PANEL-101", "FE-PANEL-102", "FE-PANEL-104"],
                    "window": [1280, 800], "states": observed,
                }, indent=2) + "\n")
                return
            if options.panel_history:
                act("connected-folders", "register", "--path", str(child))
                display.key("Control_L+r", "Control_L+r")
                click("Workshop", (0, 170, 220, 200))
                click("History", (950, 40, 320, 90))
                visible("first-folder-history", ["No changes yet"])
                click("Research", (0, 170, 220, 200))
                until(lambda: display.client("Research"), "switched folder")
                visible("second-folder-history", ["No changes yet"])
                subprocess.run([desktop, "--quit"], env=env, timeout=8, check=True)
                app.wait(timeout=7)
                app = subprocess.Popen([desktop], env=env, stdout=log, stderr=log,
                                       start_new_session=True)
                display.focus(until(lambda: display.client("Research"), "restored folder"))
                visible("restored-history", ["No changes yet"])
                click("Info", (950, 40, 320, 90))
                visible("restored-info", ["Customize"])
                (output / "receipt.json").write_text(json.dumps({
                    "finding": "FE-PANEL-095", "window": [1280, 800], "states": observed,
                }, indent=2) + "\n")
                return
            if options.acp_peer:
                act("connected-folders", "worker", "model", *scope(parent),
                    "--provider", "copilot", "--model", "small")

                def send_and_wait(prompt, task_count):
                    act("chat", "send", *scope(parent), "--conversation", root_chat, "--message", prompt)
                    until(lambda: transcript.read_text().count('"content":"Hello"') >= task_count,
                          f"{prompt} settled")

                send_and_wait("Start a Copilot Chat", 1)
                unsupported = parent / "no-acp-compaction"
                unsupported.touch()
                send_and_wait("Check available commands", 2)
                display.key("Control_L+r", "Control_L+r")
                select_folder_chat(parent, "Brief Review")
                display.click(1220, 777)
                display.move(978, 660)
                context_rect = (930, 506, 350, 280)
                button = visible("compact-unavailable", ["Compact Chat"], (1060, 735, 160, 25))["Compact Chat"]
                display.move(*button)
                visible("compact-unavailable-reason", ["This harness does not offer compaction"],
                        (800, 505, 480, 292))
                display.click(*button)
                assert "context_compaction" not in transcript.read_text()
                display.click(930, 645)
                unsupported.unlink()
                send_and_wait("Refresh available commands", 3)
                display.click(1220, 777)
                display.move(978, 660)
                click("Compact Chat", context_rect)
                until(lambda: "context_compaction" in transcript.read_text(), "saved compaction note")
                visible("compacted", ["Earlier messages were summarized"])
                (output / "receipt.json").write_text(json.dumps({
                    "finding": ["FE-PANEL-053", "FE-PANEL-054"],
                    "window": [1280, 800], "states": observed,
                }, indent=2) + "\n")
                return
            if options.steps or options.interrupted_reply:
                act("connected-folders", "worker", "model", *scope(parent),
                    "--provider", "pi", "--model", "fixture/chat-fixture")
                if options.steps:
                    act("chat", "send", *scope(parent), "--conversation", root_chat,
                        "--message", "Review the saved activity")
                    until(lambda: "A reply from the fixture." in transcript.read_text(), "saved steps")
                    display.key("Control_L+r", "Control_L+r")
                    select_folder_chat(parent, "Brief Review")
                    visible("folded-steps", ["Read a file, ran a command"])
                    click("Read a file, ran a command")
                    detail = "Check the outline before revising"
                    preview = visible(None, [detail])[detail]
                    click("Thought Check")
                    # In the open block the detail starts to the left of the
                    # original preview, which followed the word “Thought”.
                    until(lambda: visible(None, [detail])[detail][0] < preview[0],
                          "Thought details to expand")
                    visible("recorded-reasoning", [detail])
                    read_step = visible("expanded-steps", ["Read ideas.md"])["Read ideas.md"]
                    click("ideas.md", (965, read_step[1] - 10, 315, 20))
                    opened = home / "fixture-opened"
                    until(opened.exists, "the Work-step link handed the file to the desktop")
                    assert opened.read_text().strip() == str(parent / "ideas.md")
                    click("Ran printf")
                    visible("recorded-command", ["Recorded Command", "Read the Workshop notes"])
                    click("Edited ideas.md")
                    visible("captured-edit", ["Captured when this edit completed", "Workshop draft"])
                    visible("reply-files", ["Files from this reply", "Edited ideas.md", "Saved notes.md"])
                    opened.unlink()
                    click("Saved notes.md")
                    until(opened.exists, "the reply file link handed the file to the desktop")
                    assert opened.read_text().strip() == str(parent / "notes.md")
                    click("Show All")
                    visible("all-reply-files", ["Saved extra-06.txt"])
                    display.move(1231, 777)
                    visible("context-tooltip", ["tokens processed in this Chat"], (650, 530, 630, 262))
                    display.click(1231, 777)
                    visible("context-meter", ["12.3K of 200K tokens", "tokens processed in this Chat"],
                            (920, 545, 360, 250))
                    finding = ["FE-PANEL-055", "FE-PANEL-062", "FE-PANEL-063", "FE-PANEL-064"]
                else:
                    with transcript.open("a") as log:
                        log.write(json.dumps({
                            "id": "interrupted", "role": "assistant", "content": "The first part is ready.",
                            "createdAt": "2026-01-01T12:01:00Z",
                            "interruption": {"reason": "app_interrupted", "partialResponse": True},
                        }) + "\n")
                    display.key("Control_L+r", "Control_L+r")
                    select_folder_chat(parent, "Brief Review")
                    visible("interrupted-reply", ["AmpleFile Closed During This Reply", "Continue"])
                    position = click("Continue")
                    display.click(*position)
                    until(lambda: "Continue where you left off." in transcript.read_text(),
                          "the new continuation message")
                    visible("resumed-reply", ["A reply from the fixture"])
                    messages = [json.loads(line) for line in transcript.read_text().splitlines()]
                    assert sum(message["content"] == "Continue where you left off." for message in messages) == 1
                    finding = "FE-PANEL-059"
                (output / "receipt.json").write_text(json.dumps({
                    "finding": finding, "window": [1280, 800], "states": observed,
                }, indent=2) + "\n")
                return
            act("connected-folders", "register", "--path", str(child))
            for folder in (parent, child):
                act("connected-folders", "worker", "model", *scope(folder),
                    "--provider", "pi", "--model", "fixture/chat-fixture")
            initial = act("chat", "send", *scope(parent), "--conversation", root_chat,
                          "--message", "Assemble the brief")
            root_task = initial["taskId"]
            act("requests", "checklist", *scope(parent), "--task", root_task, "--items", json.dumps([
                {"text": "Read the brief", "status": "done"},
                {"text": "Review the figures", "status": "doing"},
                {"text": "Assemble the report", "status": "todo"},
            ]))
            delegated = act("chat", "handoff", *scope(parent), "--task", root_task,
                            "--to-connected-folder", child.name, "--message", "Check the figures")
            child_task = delegated["taskId"]
            child_chat = delegated["conversationId"]
            display.key("Control_L+r", "Control_L+r")
            select_folder_chat(parent, "Brief Review")
            visible("checklist", ["Read the brief", "Review the figures", "Assemble the report"])
            click("Work Across Another Worker")
            display.move(935, 470)
            gate(parent, "release").touch()
            visible("collaborating", ["Working with Other Workers", "Research"])
            absent("Continue with Saved Results")

            def root_before_child(snapshot=None):
                labels = visible(snapshot, ["Brief Review", "New Chat"], (5, 365, 210, 180))
                return labels["Brief Review"][1] < labels["New Chat"][1]

            # Sidebar hover ordering is checked in the pointer journey.
            if activate_work_control is None:
                until(root_before_child, "newest Working Chat first")
                display.move(80, 403)
                assert root_before_child("attention-before")
            act("chat", "ask", *scope(child), "--task", child_task, "--asynchronous",
                "--question", "Which figures should I use?", "--option", "Use the latest figures")
            gate(child, "release").touch()
            visible("waiting", ["Waiting for a Worker", "Needs Your Answer", "Review the figures"])
            absent("Continue with Saved Results")
            if activate_work_control is None:
                visible(None, ["Question"], (5, 365, 210, 180))
                assert root_before_child("attention-held")
                display.move(935, 470)
                until(lambda: not root_before_child(), "Question first after the pointer leaves")
                assert not root_before_child("attention-reordered")
                child_row = visible(None, ["New Chat"], (5, 365, 210, 180))["New Chat"]
                display.move(*child_row)
                visible("question-row-tooltip", ["Asked You a Question"], (25, 365, 690, 210))
                display.click(196, child_row[1] + 8)
                visible("chat-actions", ["Rename", "Delete"], (5, 360, 510, 375))
                display.key("Escape")
                display.move(1050, 737)
                visible("draft-placeholder", ["Draft for Next Message"], (994, 723, 180, 26))
                display.click(1050, 737)
                display.type("Keep this for later")
                visible("draft-while-waiting", ["Send this draft after the current work finishes"],
                        (965, 675, 310, 106))
                display.key("Control_L+a", "BackSpace")
            select_folder_chat(child, "New Chat")
            visible("question", ["Needs Your Answer", "Which figures should I use"])
            click("Or write your own answer")
            display.type("Keep my draft")
            select_folder_chat(parent, "Brief Review")
            select_folder_chat(child, "New Chat")
            visible("question-draft-restored", ["Keep my draft"])
            click("Use the latest figures")
            until(lambda: gate(child, "answer-entered").exists(), "one admitted child answer")
            answer_task = work_record(child_chat)["turns"][-1]["taskId"]
            assert answer_task != child_task
            (child / "figures.txt").write_text("The latest figures.\n")
            act("chat", "report", *scope(child), "--task", answer_task,
                "--summary", "Research verified the figures.", "--file", "figures.txt")
            gate(child, "answer-release").touch()
            select_folder_chat(parent, "Brief Review")
            visible("ready", ["The delegated work is ready", "Continue with Saved Results",
                              "figures.txt", "Research", "Review the figures"])
            if activate_work_control is None:
                subprocess.run([desktop, "--new-window", parent], env=env, timeout=8, check=True)
                second = until(lambda: display.client("Workshop", exclude=first_window), "second file window")
                display.focus(second)
                select_folder_chat(parent, "Brief Review")
                second_position = visible("ready-in-second-window", ["Continue with Saved Results"])["Continue with Saved Results"]
                display.focus(first_window)
                position = click("Continue with Saved Results")
                display.click(*position)
                display.focus(second)
                display.click(*second_position)
                display.focus(first_window)
            else:
                position = click("Continue with Saved Results")
                display.click(*position)
            until(lambda: gate(parent, "continuation-entered").exists(), "admitted parent continuation")
            visible("continuing", ["Continuing with results or questions", "Review the figures"])
            gate(parent, "continuation-release").touch()
            until(lambda: work_record(root_chat)["state"] == "done", "finished parent")
            visible("finished", ["Finished", "figures.txt", "Work Across Another Worker"])
            record = work_record(root_chat)
            assert record["continuationCount"] == 1, record
            assert record["state"] == "done", record
            messages = [json.loads(line) for line in transcript.read_text().splitlines()]
            notes = [message for message in messages if message.get("kind") == "assistant_continuation"]
            assert len(notes) == 1 and notes[0]["role"] == "assistant"
            assert notes[0]["content"] == "Continuing with results or questions from delegated work."
            assert all("The following delegated tasks" not in message["content"] for message in messages)
            (output / "receipt.json").write_text(json.dumps({
                "finding": "FE-PANEL-073", "window": [1280, 800],
                "desktopSha256": hashlib.sha256(desktop.read_bytes()).hexdigest(),
                "states": observed, "parentContinuationCount": 1, "quietContinuationNote": True,
                **({"attention": {"heldWhileHovered": True, "questionFirstAfterPointerLeft": True}}
                   if activate_work_control is None else {}),
            }, indent=2) + "\n")
        finally:
            subprocess.run([desktop, "--quit"], env=env, capture_output=True, timeout=8, check=False)
            try:
                app.wait(timeout=7)
            except subprocess.TimeoutExpired:
                os.killpg(app.pid, signal.SIGKILL)
                app.wait()
            ocr.delete(ocr.api)


if __name__ == "__main__":
    main()
