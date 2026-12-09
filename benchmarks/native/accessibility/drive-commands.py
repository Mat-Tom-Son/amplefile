#!/usr/bin/python3
"""Private mount-namespace stand-ins for drive discovery, actions and probes."""

import json
import os
import sys
from pathlib import Path

state = Path(os.environ["AMPLEFILE_TEST_DRIVE"])
device = "/dev/amplefile-atspi"
mount_point = "/mnt/AT-SPI Drive"
utility = Path(sys.argv[0]).name
args = sys.argv[1:]

if utility == "lsblk":
    assert args == [
        "--json", "--paths", "--output",
        "NAME,TYPE,RM,HOTPLUG,TRAN,FSTYPE,LABEL,UUID,MAJ:MIN,MOUNTPOINTS",
    ]
    present = os.environ.get("AMPLEFILE_TEST_DRIVE_PRESENT")
    if present and not Path(present).is_file():
        print('{"blockdevices":[]}')
        sys.exit(0)
    rows = [{
        "name": device, "type": "disk", "rm": True, "fstype": "ext4",
        "label": "AT-SPI Drive", "uuid": "test", "maj:min": "99:1",
        "mountpoints": [mount_point if state.exists() else None],
    }]
    if state.with_suffix(".second").exists():
        rows.append({
            "name": "/dev/amplefile-atspi-second", "type": "disk", "rm": True,
            "fstype": "ext4", "label": "AT-SPI Second Drive", "uuid": "test-second",
            "maj:min": "99:2", "mountpoints": ["/mnt/AT-SPI Second Drive"],
        })
    print(json.dumps({"blockdevices": rows}))
elif utility == "udisksctl":
    assert args == ["mount", "--no-user-interaction", "--block-device", device]
    state.touch(exist_ok=False)
elif utility == "gio":
    assert args == ["mount", "-e", mount_point]
    state.unlink()
elif utility == "stat":
    if args[-1] == mount_point and state.with_suffix(".slow").exists():
        state.with_suffix(".probing").touch()
        os.execv("/usr/bin/sleep", ["sleep", "15"])
    os.execv("/usr/bin/stat", ["stat", *args])
elif utility == "findmnt":
    assert args == ["--poll", "--raw", "--noheadings", "--output", "ACTION"]
    while True:
        with state.with_suffix(".mount-events").open("rb") as stream:
            message = stream.read()
        sys.stdout.buffer.write(message)
        sys.stdout.buffer.flush()
else:
    raise AssertionError(utility)
