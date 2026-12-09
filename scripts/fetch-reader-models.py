#!/usr/bin/env python3
"""Populate the native reader model cache from its pinned upstream sources."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tarfile
import tempfile
import urllib.request


ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "resources/reader-models/manifest.json"


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def matches(path, expected):
    return path.is_file() and digest(path) == expected


def fetch(url, path, expected):
    print(f"Fetching {url}", flush=True)
    with urllib.request.urlopen(url, timeout=60) as response, path.open("wb") as file:
        shutil.copyfileobj(response, file)
    if not matches(path, expected):
        raise ValueError(f"SHA-256 mismatch for {url}")


def main():
    cache = ROOT / (os.environ.get("AMPLEFILE_READER_MODEL_CACHE") or "target/reader-models")
    models = json.loads(MANIFEST.read_text())["models"]
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as temporary:
        work = Path(temporary)
        for model in models:
            dest = cache / model["name"]
            if matches(dest, model["sha256"]):
                continue
            candidate = work / model["name"]
            if "member" in model:
                archive = work / model["archive_sha256"]
                if not archive.exists():
                    fetch(model["url"], archive, model["archive_sha256"])
                with tarfile.open(archive, "r:gz") as package:
                    member = package.getmember(model["member"])
                    if not member.isfile():
                        raise ValueError(f"Expected a regular file for {model['member']}")
                    with package.extractfile(member) as source, candidate.open("wb") as output:
                        shutil.copyfileobj(source, output)
                if not matches(candidate, model["sha256"]):
                    raise ValueError(f"SHA-256 mismatch for {model['member']} in {model['url']}")
            else:
                fetch(model["url"], candidate, model["sha256"])
            candidate.replace(dest)
    print(f"Verified {len(models)} reader models in {cache.resolve()}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, tarfile.TarError) as error:
        sys.exit(f"Reader model fetch failed: {error}")
