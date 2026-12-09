#!/usr/bin/env python3
"""Write Linux release evidence for packages verified against one candidate."""

import argparse
from datetime import datetime, timezone
import gzip
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from importlib import import_module

# The verifier lives in this checkout. Importing it must leave Git pristine.
sys.dont_write_bytecode = True
verifier = import_module("verify-linux")
ROOT = Path(__file__).resolve().parents[2]


def git(*args):
    return subprocess.check_output(["git", "-C", ROOT, *args], text=True).strip()


def record(path):
    return {"name": path.name, "bytes": path.stat().st_size, "sha256": verifier.digest(path)}


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def assemble(bundle, artifacts, out):
    commit = git("rev-parse", "HEAD")
    if git("status", "--porcelain"):
        raise SystemExit("Build and record candidate packages from a clean source checkout.")
    manifest = json.loads((bundle / "manifest.json").read_bytes())
    if manifest.get("source") != {"commit": commit, "dirty": False}:
        raise SystemExit("The candidate was not assembled from this clean source commit.")
    version = manifest["productVersion"]
    out.mkdir()
    try:
        with tempfile.TemporaryDirectory(prefix=".release-", dir=out.parent) as work:
            work = Path(work)
            for artifact in artifacts:
                verifier.verify(artifact, bundle, work)
                shutil.copyfile(artifact, work / artifact.name)
                (work / artifact.name).chmod(artifact.stat().st_mode & 0o777)
            artifact_records = [record(work / path.name) for path in artifacts]
            build = work / "linux-build.json"
            write_json(build, {
                "distribution": "rust-linux",
                "version": version,
                "rpmRelease": manifest["rpmRelease"],
                "platform": "linux", "arch": "x64",
                "updates": {"rpm": "system-package-repository", "deb": "manual", "appimage": "manual"},
                "sourceCommit": commit, "sourceDirty": False,
                "createdAt": datetime.now(timezone.utc).isoformat(),
                "manifest": record(bundle / "manifest.json"),
                "artifacts": artifact_records,
            })
            archive = work / f"AmpleFile-{version}-linux-source.tar.gz"
            with subprocess.Popen(
                ["git", "-C", ROOT, "archive", f"--prefix=amplefile-{version}/", commit],
                stdout=subprocess.PIPE,
            ) as source, archive.open("wb") as output:
                with gzip.GzipFile(filename="", fileobj=output, mode="wb", mtime=0) as compressed:
                    shutil.copyfileobj(source.stdout, compressed)
                if source.wait():
                    raise SystemExit("Could not archive preview source.")
            release = work / "release-source.json"
            write_json(release, {
                "schema": "amplefile.linux-preview-source.v1",
                "sourceCommit": commit,
                "archive": record(archive),
                "build": record(build),
            })
            files = sorted(work.iterdir())
            sums = work / "SHA256SUMS"
            sums.write_text("".join(f"{verifier.digest(file)}  {file.name}\n" for file in files))
            for file in [*files, sums]:
                file.rename(out / file.name)
    except BaseException:
        shutil.rmtree(out)
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("artifact", type=Path, nargs="+")
    args = parser.parse_args()
    artifacts = sorted(path.resolve(strict=True) for path in args.artifact)
    formats = {path.suffix.lower() for path in artifacts}
    if len(formats) != len(artifacts) or not formats <= {".rpm", ".deb", ".appimage"}:
        parser.error("Supply one verified candidate per package format.")
    assemble(args.bundle.resolve(strict=True), artifacts, args.out.resolve())


if __name__ == "__main__":
    main()
