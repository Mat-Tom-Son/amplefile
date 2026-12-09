#!/usr/bin/python3
"""Relay a client and inject two Wayland lifecycle failures."""

from array import array
import os
from pathlib import Path
import select
import socket
import struct
import sys
from threading import Thread


class Faults:
    def __init__(self, evidence):
        self.evidence = evidence
        self.registries = set()
        self.shells = set()
        self.shell_surfaces = set()
        self.data_managers = set()
        self.source = None
        self.rejected = None

    def request(self, obj, opcode, message):
        new_id, = struct.unpack_from("=I", message, len(message) - 4)
        if obj == 1 and opcode == 1:  # wl_display.get_registry
            self.registries.add(new_id)
        elif obj in self.registries and opcode == 0:  # wl_registry.bind
            if message[16:].startswith(b"xdg_wm_base\0"):
                self.shells.add(new_id)
            elif message[16:].startswith(b"wl_data_device_manager\0"):
                self.data_managers.add(new_id)
        elif obj in self.shells and opcode == 2:  # xdg_wm_base.get_xdg_surface
            shell, = struct.unpack_from("=I", message, 8)
            self.shell_surfaces.add(shell)
        elif (obj in self.shell_surfaces and opcode == 2 and len(message) == 20
              and self.rejected is None):
            if (self.evidence / "reject-popup").exists():
                popup, = struct.unpack_from("=I", message, 8)
                self.rejected = (obj, popup)
        elif obj in self.data_managers and opcode == 0 and self.source is None:
            # Keep the first drag locally active even after the compositor
            # ends the gesture. Later drag sources receive their callbacks.
            if (self.evidence / "lose-drag-completion").exists():
                self.source = new_id
        return message

    def event(self, obj, opcode, message):
        if obj == 1 and opcode == 1:  # wl_display.delete_id
            deleted, = struct.unpack_from("=I", message, 8)
            for discovered in (self.registries, self.shells, self.shell_surfaces, self.data_managers):
                discovered.discard(deleted)
        if self.rejected is not None:
            shell, popup = self.rejected
            if obj == popup and opcode == 0:  # xdg_popup.configure
                return b""
            if obj == shell and opcode == 0:  # xdg_surface.configure
                (self.evidence / "popup-rejected").touch()
                self.rejected = (0, 0)
                return struct.pack("=II", popup, (8 << 16) | 1)  # xdg_popup.popup_done
        if obj == self.source and opcode in (2, 4):  # wl_data_source.cancelled/dnd_finished
            (self.evidence / "drag-completion-withheld").touch()
            self.source = 0
            return b""
        return message


class Relay:
    def __init__(self, source, destination, inspect):
        self.source = source
        self.destination = destination
        self.inspect = inspect
        self.buffer = bytearray()
        self.fds = array("i")

    def forward(self):
        data, ancillary, flags, _ = self.source.recvmsg(65536, socket.CMSG_SPACE(256 * 4))
        for level, kind, desc in ancillary:
            if (level, kind) == (socket.SOL_SOCKET, socket.SCM_RIGHTS):
                self.fds.frombytes(desc[:len(desc) - len(desc) % self.fds.itemsize])
        assert not flags & socket.MSG_CTRUNC, "truncated Wayland file descriptors"
        if not data:
            return False
        self.buffer.extend(data)
        outbound = bytearray()
        while len(self.buffer) >= 8:
            obj, header = struct.unpack_from("=II", self.buffer)
            length, opcode = header >> 16, header & 0xffff
            assert length >= 8
            if length > len(self.buffer):
                break
            outbound.extend(self.inspect(obj, opcode, self.buffer[:length]))
            del self.buffer[:length]
        if outbound:
            ancillary = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, self.fds)] if self.fds else []
            sent = self.destination.sendmsg([outbound], ancillary)
            self.close()
            self.destination.sendall(outbound[sent:])
        return True

    def close(self):
        for fd in self.fds:
            os.close(fd)
        del self.fds[:]


def relay_connection(client, compositor_path, evidence):
    with client, socket.socket(socket.AF_UNIX) as compositor:
        compositor.connect(str(compositor_path))
        faults = Faults(evidence)
        relays = {client: Relay(client, compositor, faults.request),
                  compositor: Relay(compositor, client, faults.event)}
        try:
            while True:
                readable, _, _ = select.select(relays, [], [])
                if not all(relays[sock].forward() for sock in readable):
                    break
        finally:
            for relay in relays.values():
                relay.close()


def main():
    runtime = Path(os.environ["XDG_RUNTIME_DIR"])
    compositor_path = runtime / os.environ["WAYLAND_DISPLAY"]
    evidence = Path(sys.argv[1])
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(str(runtime / "faults"))
        listener.listen()
        print("ready", flush=True)
        while True:
            client, _ = listener.accept()
            Thread(target=relay_connection, args=(client, compositor_path, evidence), daemon=True).start()


if __name__ == "__main__":
    main()
