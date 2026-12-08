#!/usr/bin/env python3
"""Run matched first-index fixtures, alternating which build runs first."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile

METRICS = ("first_ms", "incremental_ms", "search_ms")


def fixture(binary, folder, scratch, mode, tracer=None):
    with tempfile.TemporaryDirectory(dir=scratch, prefix="index-") as run:
        directory = Path(run)
        profile = directory / "profile"
        env = dict(
            os.environ,
            HOME=run,
            XDG_CONFIG_HOME=str(directory / "config"),
            XDG_DATA_HOME=str(directory / "data"),
            XDG_CACHE_HOME=str(directory / "cache"),
            AMPLEFILE_INDEX_WORKER=str(directory / "absent-worker"),
            AMPLEFILE_INDEX_MODEL=str(directory / "absent-model"),
        )
        subprocess.run([binary, folder, "configure", profile], env=env, check=True)
        command = [binary, folder, mode, profile]
        if tracer:
            command = [*tracer, *command]
        output = subprocess.check_output(command, env=env, text=True).strip()
        if mode == "measure":
            original = (folder / "seed.txt").read_bytes()
            for group in folder.glob("group-*"):
                (group / "replacement.txt").unlink()
                (group / "notes-000.txt").write_bytes(original)
        return output



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--scratch", type=Path, default=Path("target"))
    parser.add_argument("--pairs", type=int, default=5)
    parser.add_argument("--strace", action="store_true", help="trace two additional first passes")
    parser.add_argument("--trace-with", type=Path, help="run a local syscall counter instead of strace")
    args = parser.parse_args()
    args.scratch = args.scratch.resolve()
    if args.strace and args.trace_with:
        parser.error("choose one tracing tool")
    if args.strace and not shutil.which("strace"):
        parser.error("strace is not on PATH")
    if args.trace_with and not os.access(args.trace_with, os.X_OK):
        parser.error("--trace-with must name an executable")
    if args.pairs < 5:
        parser.error("run at least five pairs")

    builds = {"base": args.base.resolve(), "candidate": args.candidate.resolve()}
    with tempfile.TemporaryDirectory(dir=args.scratch, prefix="first-index-") as run:
        folder = Path(run).resolve() / "folder"
        subprocess.run([builds["base"], folder, "prepare"], check=True)
        compare(builds, folder, args)


def compare(builds, folder, args):
    samples = {name: [] for name in builds}
    for pair in range(args.pairs):
        order = list(builds)
        if pair % 2:
            order.reverse()
        for name in order:
            values = list(map(float, fixture(builds[name], folder, args.scratch, "measure").split()))
            samples[name].append(dict(zip(METRICS, values, strict=True)))
            print(json.dumps({"pair": pair + 1, "build": name, **samples[name][-1]}), flush=True)

    for name, runs in samples.items():
        summary = {}
        for metric in METRICS:
            values = [run[metric] for run in runs]
            summary[metric] = {
                "median": statistics.median(values),
                "min": min(values),
                "max": max(values),
                "sample_variance_ms2": statistics.variance(values),
            }
        print(json.dumps({"build": name, "summary": summary}), flush=True)

    tracer = None
    if args.strace:
        tracer = ["strace", "-c", "-e", "trace=fsync,fdatasync,openat,unlink,unlinkat"]
    elif args.trace_with:
        tracer = [args.trace_with.resolve()]
    if tracer:
        for name, binary in builds.items():
            print(f"{name} syscall counts for 10,001 files", flush=True)
            print(fixture(binary, folder, args.scratch, "first", tracer), flush=True)


if __name__ == "__main__":
    main()
