"""Reap all processes launched for one Linux journey, including a detached Engine."""
import ctypes
import os
from pathlib import Path
import signal
import subprocess
import sys
import time


def stop(signum, _frame):
    raise SystemExit(128 + signum)


def reap_children():
    # Orphaned descendants are reparented here instead of to PID 1. Their
    # children in turn come here when they exit. Only signal our own children.
    children = Path(f"/proc/self/task/{os.getpid()}/children")
    deadline = time.monotonic() + 3
    while True:
        try:
            while os.waitpid(-1, os.WNOHANG)[0]:
                pass
        except ChildProcessError:
            return
        sig = signal.SIGTERM if time.monotonic() < deadline else signal.SIGKILL
        for child in children.read_text().split():
            try:
                os.kill(int(child), sig)
            except ProcessLookupError:
                pass
        time.sleep(0.05)


def main():
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(36, 1, 0, 0, 0) != 0:  # PR_SET_CHILD_SUBREAPER
        raise OSError(ctypes.get_errno(), "Could not supervise the journey processes")
    signal.signal(signal.SIGINT, stop)
    signal.signal(signal.SIGTERM, stop)
    timeout = int(os.environ.get("AMPLEFILE_JOURNEY_TIMEOUT_SECONDS", "900"))
    try:
        result = subprocess.call(sys.argv[1:], start_new_session=True, timeout=timeout)
        return result if result >= 0 else 128 - result
    except subprocess.TimeoutExpired:
        duration = "15 minutes" if timeout == 900 else f"{timeout} seconds"
        print(f"Journey exceeded {duration}.", file=sys.stderr)
        return 124
    finally:
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        reap_children()


if __name__ == "__main__":
    sys.exit(main())
