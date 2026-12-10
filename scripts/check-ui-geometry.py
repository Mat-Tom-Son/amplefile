#!/usr/bin/env python3
"""Ratchet legacy geometry calls in the AmpleFile desktop source."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "crates/amplefile-desktop/src"
ALLOWLIST = Path("scripts/ui-geometry-allowlist.json")

# Preserve newlines and offsets so reports point to the call, not its arguments.
# Comment depth needs a separate scan because Rust nests block comments.
NON_CODE = re.compile(r'//[^\n]*|/\*|(?:b|c)?r(?P<hashes>\#*)"[^\0]*?"(?P=hashes)|'
                      r'(?:b|c)?"(?:\\.|[^"\\])*"|b?\'(?:\\.|[^\'\\\n])\'', re.DOTALL)
BLOCK = re.compile(r'/\*|\*/')
CALL = re.compile(
    r'(?<![\w.])px\s*\('
    r'|\.\s*(?:rounded|h|w|text_size)\s*\(\s*(?:-?\s*\d|(?:gpui\s*::\s*)?(?:px|rems)\s*\(\s*-?\s*\d)'
    r'|\.\s*text_(?:xs|sm|base|lg|xl|\dxl)\s*\('
)


def code_only(source):
    position = 0
    parts = []
    while token := NON_CODE.search(source, position):
        start, end = token.span()
        if token[0] == "/*":
            depth = 1
            for marker in BLOCK.finditer(source, end):
                depth += 1 if marker[0] == "/*" else -1
                end = marker.end()
                if not depth:
                    break
        parts.append(source[position:start])
        parts.append(re.sub(r"[^\n]", " ", source[start:end]))
        position = end
    parts.append(source[position:])
    return "".join(parts)


def scan():
    return {
        path.relative_to(SOURCE).as_posix(): lines
        for path in sorted(SOURCE.rglob("*.rs"))
        if path.relative_to(SOURCE).parts[0] != "ui"
        and (lines := [
            code.count("\n", 0, match.start()) + 1
            for code in [code_only(path.read_text())]
            for match in CALL.finditer(code)
        ])
    }


def recorded_allowlists(against):
    if against:
        revisions = [against]
    else:
        # Follow the commits that changed this file so a later commit cannot
        # hide an increase. An initial allowlist establishes the starting count.
        history = subprocess.run(
            ["git", "log", "--first-parent", "--format=%h", "--", ALLOWLIST.as_posix()],
            cwd=ROOT, capture_output=True, text=True, check=True,
        ).stdout.split()
        revisions = history or ["HEAD"]
    for revision in revisions:
        snapshot = subprocess.run(
            ["git", "show", f"{revision}:{ALLOWLIST.as_posix()}"],
            cwd=ROOT, capture_output=True, text=True, check=False,
        )
        if snapshot.returncode == 0:
            yield revision, json.loads(snapshot.stdout)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--against", help="Git revision to check for allowlist increases")
    args = parser.parse_args()
    current = scan()
    permitted = json.loads((ROOT / ALLOWLIST).read_text())
    errors = []
    for revision, previous in recorded_allowlists(args.against):
        for path, count in permitted.items():
            if count > previous.get(path, 0):
                errors.append(f"{path}: allowlist increased from {previous.get(path, 0)} to {count} against {revision}")
    for path in sorted(current.keys() | permitted.keys()):
        lines = current.get(path, [])
        limit = permitted.get(path, 0)
        if len(lines) > limit:
            errors.append(f"{path}: {len(lines)} geometry calls, allowed {limit} (lines {', '.join(map(str, lines))})")
        elif len(lines) < limit:
            errors.append(f"{path}: reduce the allowlist from {limit} to {len(lines)} (remove the entry at zero)")
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print(f"UI geometry check passed ({sum(permitted.values())} legacy calls across {len(permitted)} files).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
