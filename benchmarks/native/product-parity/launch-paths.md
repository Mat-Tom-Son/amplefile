# Launch paths and desktop lifetime

The [X11 launch driver](launch-paths.py) uses actual preview and release
windows. The preview fixture checks the selected file in the saved tab at
Quit, forwards an ignored switch, a missing path, a hidden data folder,
a file URI and a repeated directory to the original process, and checks
that only the expected windows were saved. It exercises an app-grid-style
environment by making a fixture harness available only from the configured
shell. A one-time Automation copies known bytes after the last window
closes and records its outcome. Quit then ends the retained Engine.

Build the desktop, Engine and CLI binaries together. For each app create an
empty test directory under `target/` with separate `home`, `config`, `data`,
`cache` and `runtime` subdirectories. Set the matching XDG variables and
`HOME`, and point `AMPLEFILE_DESKTOP_STATE_DIR` at a separate `state` folder
inside it. The driver requires ImageMagick's `import` and `identify`, Xlib and
XTest. Use lavapipe for the preview on a headless Xvfb display.

```sh
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' \
  python3 benchmarks/native/product-parity/launch-paths.py "$bundle/amplefile-desktop" "$fixture" native
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' \
  python3 benchmarks/native/product-parity/launch-paths.py /opt/AmpleFile/amplefile-desktop "$release_fixture" released
```

The captures are 1120×760 pixels. The release observation leaves onboarding
in place. The initial file's name in Info and the path bar confirm its
selection.

The native journey also reopens the retained session and checks the same
Engine token. It starts a held Worker, sends SIGTERM to the running file
window and verifies that the selected file survives, the turn is recorded
as stopped and the Engine removes its CLI session. Set
`AMPLEFILE_TEST_LOGIND_INHIBITOR=1` to verify the live Engine's sleep
inhibitor through `systemd-inhibit --list`. The Fedora run observed the
inhibitor during the held turn and its release on Quit.

Pass `--logout` after `native` to send the GNOME Session Manager sequence
through the private bus. The driver checks that a normal Quit explicitly
unregisters the preview with GNOME. It then starts a fresh window and a
held Worker, cancels the first logout query, and commits the next logout.
The final response follows retirement of the Engine's CLI session in this
responsive fixture and preserves the selected file and stopped turn. Cargo
separately checks the three-second Engine shutdown budget with an
unresponsive listener, and checks lease reattachment and idle retirement.

The terminal window driver uses the same private X11 and D-Bus setup, with a
fresh fixture directory. It opens **File → Open Terminal Here**, captures
the working directory and literal arguments sent to a fixture terminal,
then checks the released failure sentence with an executable that has no
available interpreter.

```sh
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' \
  python3 benchmarks/native/product-parity/terminal-window.py "$bundle/amplefile-desktop" "$fixture"
```

The grouping fixture opens two files in one folder, then four files across
two folders. Both runs map one window per folder. The preview uses launch
arguments and single-instance forwarding and checks the first selection in
each saved tab. The initial preview argument is the relative filename
`first: report.txt`. The forwarded-window captures show `-second report.txt`
selected in both apps. The release uses FileManager1 `ShowItems`, which exercises
the grouping used by its Finder-style open handler. The release Linux argv
handler sends the paths one at a time.
