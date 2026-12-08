# Folder background menu

The Xvfb scenario starts in the fixture’s Documents Standard Folder and opens the menu with an empty clipboard. It opens Get Info from a file row, copies the file, and opens an ordinary folder. The empty-state button creates a folder there. The background menu pastes the copied file and copies another file returned by a private D-Bus picker. Connecting the ordinary folder updates the menu. The screenshots capture the menu before copying, with files to paste, and after connecting.

Build the desktop and `window-smoke` as in [Open With](../open-with/README.md). Pass `--background-menu-display "$scratch"` to the example under the same Xvfb and private profile setup.
