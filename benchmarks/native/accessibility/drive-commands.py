#!/usr/bin/python3
"""Private mount-namespace stand-ins for the three drive utilities."""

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
    print(json.dumps({"blockdevices": [{
        "name": device, "type": "disk", "rm": True, "fstype": "ext4",
        "label": "AT-SPI Drive", "uuid": "test", "maj:min": "99:1",
        "mountpoints": [mount_point if state.exists() else None],
    }]}))
elif utility == "udisksctl":
    assert args == ["mount", "--no-user-interaction", "--block-device", device]
    state.touch(exist_ok=False)
elif utility == "gio":
    assert args == ["mount", "-e", mount_point]
    state.unlink()
else:
    raise AssertionError(utility)
