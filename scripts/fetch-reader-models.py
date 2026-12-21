#!/usr/bin/env python3
"""Populate the native reader model cache from its pinned upstream sources."""

import hashlib
import json
import os
from pathlib import Path
import sys
import tarfile
import tempfile
import urllib.request


ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "resources/reader-models/manifest.json"


def digest(path):
    # The Python provided by Apple's command line tools can predate 3.11.
    checksum = hashlib.sha256()
    with path.open("rb") as file:
        while chunk := file.read(1024 * 1024):
            checksum.update(chunk)
    return checksum.hexdigest()


def model_cache():
    override = os.environ.get("AMPLEFILE_READER_MODEL_CACHE")
    if override:
        return ROOT / override
    xdg = Path(os.environ.get("XDG_CACHE_HOME", ""))
    if xdg.is_absolute():
        base = xdg
    elif home := os.environ.get("HOME"):
        base = Path(home) / ".cache"
    else:
        raise ValueError("Set AMPLEFILE_READER_MODEL_CACHE when a home directory is unavailable")
    return base / "amplefile-build/reader-models"


def matches(path, expected, size):
    return path.is_file() and path.stat().st_size == size and digest(path) == expected


def copy_exact(source, output, size, name):
    remaining = size
    while chunk := source.read(min(64 * 1024, remaining + 1)):
        if len(chunk) > remaining:
            raise ValueError(f"{name} exceeds the pinned size of {size} bytes")
        output.write(chunk)
        remaining -= len(chunk)
    if remaining:
        raise ValueError(f"{name} is shorter than the pinned size of {size} bytes")


def fetch(url, path, expected, size):
    print(f"Fetching {url}", flush=True)
    with urllib.request.urlopen(url, timeout=60) as response, path.open("wb") as file:
        advertised = response.headers.get("Content-Length")
        if advertised is not None and int(advertised) != size:
            raise ValueError(f"{url} advertises {advertised} bytes, expected {size}")
        copy_exact(response, file, size, url)
    if not matches(path, expected, size):
        raise ValueError(f"SHA-256 mismatch for {url}")


def main():
    cache = model_cache()
    models = json.loads(MANIFEST.read_text())["models"]
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as temporary:
        work = Path(temporary)
        for model in models:
            dest = cache / model["name"]
            if matches(dest, model["sha256"], model["bytes"]):
                continue
            candidate = work / model["name"]
            if "member" in model:
                archive = work / model["archive_sha256"]
                if not archive.exists():
                    fetch(model["url"], archive, model["archive_sha256"], model["archive_bytes"])
                with tarfile.open(archive, "r:gz") as package:
                    member = package.getmember(model["member"])
                    if not member.isfile() or member.size != model["bytes"]:
                        raise ValueError(f"Unexpected type or size for {model['member']}")
                    with package.extractfile(member) as source, candidate.open("wb") as output:
                        copy_exact(source, output, model["bytes"], model["member"])
                if not matches(candidate, model["sha256"], model["bytes"]):
                    raise ValueError(f"SHA-256 mismatch for {model['member']} in {model['url']}")
            else:
                fetch(model["url"], candidate, model["sha256"], model["bytes"])
            candidate.replace(dest)
    print(f"Verified {len(models)} reader models in {cache.resolve()}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, tarfile.TarError) as error:
        sys.exit(f"Reader model fetch failed: {error}")
