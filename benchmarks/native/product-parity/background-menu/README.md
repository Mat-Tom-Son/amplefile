# Folder background menu

The Xvfb scenario starts in the fixture’s Documents Standard Folder and opens the menu with an empty clipboard. The menu begins with Open in New Tab and Open in New Window. An empty-clipboard paste in an ordinary folder shows an error alongside the folder’s empty state. The scenario opens Get Info from a file row, copies the file, and opens the ordinary folder again. The empty-state button creates a folder there. The background menu pastes the copied file and checks that Add Files Here is absent. Connecting the ordinary folder updates the menu, and opening its child still offers Connect This Folder for a nested registration. The screenshots capture the menu before copying, with files to paste, and after connecting.

Build the desktop and `window-smoke` as in [Open With](../open-with/README.md). Pass `--background-menu-display "$scratch"` to the example under the same Xvfb and private profile setup.

The 1280×800 release capture uses a separate profile and Xvfb display. It records the empty-clipboard menu order and the absence of Add Files Here.
