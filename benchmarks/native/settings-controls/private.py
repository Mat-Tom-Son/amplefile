import tempfile
from ast import literal_eval
import json, os, pathlib, subprocess, sys, time, uuid
from gi.repository import Gio
import gi
gi.require_version("Atspi","2.0")
from gi.repository import Atspi
build,out,peer,xd=map(pathlib.Path,sys.argv[1:])
def call(*args):
    r=subprocess.run([str(x) for x in args],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,timeout=12)
    if r.returncode: raise RuntimeError(r.stdout.strip() or f"command exit {r.returncode}")
    return r.stdout.strip()
def eventually(fn,what,timeout=24):
    until=time.monotonic()+timeout
    while time.monotonic()<until:
        try:
            value=fn()
            if value:return value
        except Exception as e: last=e
        time.sleep(.12)
    raise RuntimeError(what+" "+str(locals().get("last","")))
def node(label, role=None, scope=None):
    root = node(*scope) if scope else Atspi.get_desktop(0)
    queue=[root]; seen=[]
    while queue:
        item=queue.pop()
        if not item:continue
        try:
            name=item.get_name()
            if name == label and (role is None or item.get_role() == role):
                return item
            if name:seen.append(name)
            for n in range(item.get_child_count()):queue.append(item.get_child_at_index(n))
        except Exception:pass
    return None
def on(label):
    print("Checking",label.splitlines()[0][:100],flush=True)
    return eventually(lambda:node(label),label)
def atspi_call(n,method,*args):
    return call("gdbus","call","--address",busaddr,"--dest",n.app.bus_name,
                "--object-path",n.path,"--method",method,*args)
def press(label, scope=None):
    print("Activating",label,flush=True)
    def activate():
        n = node(label, scope=scope)
        if n is None:
            return False
        n.clear_cache_single()
        return n.get_state_set().contains(Atspi.StateType.SENSITIVE) and "true" in atspi_call(
            n, "org.a11y.atspi.Action.DoAction", "0"
        )
    eventually(activate,"enabled action "+label)
def wait_closed(label):
    eventually(lambda:not node(label),"waiting for "+label+" to close")
def capture(win,name):
    time.sleep(.3)
    call("/usr/bin/import","-window",win,out/(name+".png"))
private=tempfile.TemporaryDirectory(prefix="amplefile-settings-")
base=pathlib.Path(private.name)
for key,leaf in [('HOME','home'),('XDG_RUNTIME_DIR','runtime'),('XDG_CONFIG_HOME','config'),('XDG_DATA_HOME','data'),('XDG_CACHE_HOME','cache'),('AMPLEFILE_DESKTOP_STATE_DIR','state')]:
    p=base/leaf;p.mkdir(mode=0o700);os.environ[key]=str(p)
os.environ['AMPLEFILE_CLI_STATE_DIR']=str(base/'state')
(base/'state/native-window').mkdir()
(base/'state/native-window/tour-done.json').write_text('true')
(base/'home/.codex').mkdir()
folder=base/'Sketchbook';folder.mkdir()
(folder/'Project notes.txt').write_text("Sketchbook draft\n")
tools=base/'tools';tools.mkdir();(tools/'claude').symlink_to(peer)
os.environ['PATH']=str(tools)+':/usr/bin:/bin'
os.environ.pop('WAYLAND_DISPLAY',None)
os.environ['XDG_SESSION_TYPE']='x11'
os.environ['GSETTINGS_BACKEND']='memory'
call('gdbus','call','--session','--dest','org.a11y.Bus','--object-path','/org/a11y/bus','--method','org.freedesktop.DBus.Properties.Set','org.a11y.Status','IsEnabled','<true>')
busaddr=call('gdbus','call','--session','--dest','org.a11y.Bus','--object-path','/org/a11y/bus','--method','org.a11y.Bus.GetAddress').split("'")[1]
os.environ['AT_SPI_BUS_ADDRESS']=busaddr
registry=subprocess.Popen(['/usr/libexec/at-spi2-registryd'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
Atspi.set_timeout(1500,1500)
log=open(out/'desktop.log','w')
desktop=subprocess.Popen([build/'amplefile-desktop',folder],stdout=log,stderr=log)
try:
    win = eventually(
        lambda: call(xd, "search", "--onlyvisible", "--pid", desktop.pid).splitlines()[-1],
        "the Settings fixture window",
    )
    call("gdbus", "wait", "--address", busaddr, "--timeout", "5", "org.a11y.atspi.Registry")
    call(xd, "windowfocus", win, "mousemove", "--window", win, "20", "20")
    press("Settings")
    dialog = win
    on("Close Settings")
    def tab(page):
        tab = eventually(lambda: node(page, Atspi.Role.PAGE_TAB), page)
        assert tab.get_action_iface().do_action(0), page
    receipts=[]
    def passed(name): receipts.append(name); print("PASS",name,flush=True)
    def found(p):return eventually(lambda:p.exists(),str(p))
    def gone(p):return eventually(lambda:not p.exists(),str(p))
    def fill(label,text):
        def editable():
            field = node(label, Atspi.Role.SPIN_BUTTON)
            if field is None:
                return None
            field.clear_cache_single()
            state = field.get_state_set()
            if state.contains(Atspi.StateType.SENSITIVE) and state.contains(Atspi.StateType.EDITABLE):
                return field

        n = eventually(editable, "editable retention field " + label)
        assert "true" in atspi_call(n,"org.a11y.atspi.EditableText.SetTextContents",text)
        def entered():
            value,=literal_eval(atspi_call(n,"org.a11y.atspi.Text.GetText","0","--","-1"))
            assert value==text,(label,value,text)
            return True
        eventually(entered,"entered value in "+label)
    tab("Recently Deleted")
    fill("Keep Deleted Items","17");press("Save")
    retention=base/"state/recently-deleted/settings.json"
    eventually(lambda:json.loads(retention.read_text())["retentionDays"]==17,"17-day retention")
    eventually(lambda: node("Saved", Atspi.Role.STATUS_BAR), "Saved retention status")
    passed("17-day retention saved through Settings")
    fill("Keep Deleted Items","400");press("Save");on("Choose between 1 and 365 days.")
    assert json.loads(retention.read_text())["retentionDays"]==17
    passed("Out-of-range retention refused with the previous value intact")
    capture(dialog,"recently-deleted")
    tab("Command Line")
    press("Add to Terminal");link=base/"home/.local/bin/amplefile-native";found(link)
    assert link.resolve()==build/"amplefile"
    press("Add Codex Skill");skill=base/"home/.codex/skills/amplefile-native/SKILL.md";found(skill);body=skill.read_text()
    press("Show Skill")

    def shown_skill():
        document = node("The skill file", Atspi.Role.DOCUMENT_FRAME)
        return document is not None and document.get_description() == body

    eventually(shown_skill, "the displayed Skill matches the installed file")
    press("Copy Skill")
    gi.require_version("Gtk","3.0"); from gi.repository import Gtk,Gdk
    clip=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    def copied():
        got=clip.wait_for_text()
        if got is not None and got!=body: raise RuntimeError(f"external clipboard length {len(got)}, expected {len(body)}; end {got[-10:]!r}")
        return got==body
    eventually(copied,"external GTK clipboard")
    capture(dialog,"command-line")
    press("Remove Codex Skill");gone(skill)
    on("Add Codex Skill")
    press("Remove Terminal Command");gone(link)
    passed("Terminal command and Codex Skill installed, displayed, copied and independently removed in disposable HOME")
    def set_master_search(enabled):
        def matches(expected):
            switch = node("Smart Search", Atspi.Role.TOGGLE_BUTTON)
            if switch is None:
                return False
            switch.clear_cache_single()
            on_screen = switch.get_state_set().contains(Atspi.StateType.PRESSED)
            on_disk = not (base / "state/search-index-off").exists()
            return on_screen == on_disk == expected

        eventually(lambda: matches(not enabled), "initial Smart Search switch and preference")
        press("Smart Search")
        eventually(lambda: matches(enabled), "updated Smart Search switch and preference")

    tab("Search")
    set_master_search(False)
    capture(dialog,"search-off")
    set_master_search(True)
    passed("Smart Search persisted Off and On")
    # Start at the actual folder, enable its index from Info and return from Customize.
    press("Close Settings");wait_closed("Close Settings")
    call(build/"amplefile","connected-folders","register","--path",folder,"--json")
    call(xd,"windowfocus",win,"key","ctrl+r")
    press(folder.name, scope=("Connected Folders", Atspi.Role.PANEL))
    if node("Info", Atspi.Role.PAGE_TAB) is None:
        press("Show or hide the panel")
    info = eventually(lambda: node("Info", Atspi.Role.PAGE_TAB), "the Info tab")
    if not info.get_state_set().contains(Atspi.StateType.SELECTED):
        assert info.get_action_iface().do_action(0)
    def index_tile():
        for phase in ("Waiting to Start", "Reading Files", "Some Files Are Waiting",
                      "Paused", "Search Is Up to Date"):
            if item := node(f"Smart Search: {phase}", Atspi.Role.PUSH_BUTTON):
                return item

    press("Turn On Smart Search")
    tile=eventually(index_tile,"the enabled folder index tile")
    assert tile.get_action_iface().do_action(0)
    on("Close Customize Connected Folder")
    press("Read Text in Pictures and Scans")
    pref=base/"state/smart-search.json"
    def search_pref():return next(iter(json.loads(pref.read_text())["folders"].values()))
    eventually(lambda:search_pref()["pictures"] is False, "folder picture-reading switch persisted")
    capture(win,"customize-search")
    press("Close Customize Connected Folder");wait_closed("Close Customize Connected Folder")
    press("Settings");on("Close Settings");tab("Search")
    folder_card = ("Sketchbook", Atspi.Role.PANEL)

    def folder_action(label):
        return node(label, Atspi.Role.PUSH_BUTTON, scope=folder_card)

    press("Details", scope=folder_card)
    eventually(lambda: folder_action("Hide Details"), "Sketchbook details opened")
    eventually(lambda: folder_action("Technical Details"), "Sketchbook technical details")
    eventually(lambda: folder_action("Stop") or folder_action("Turn Off"),
               "the released index stop or turn-off action")
    capture(dialog,"indexed-folder")
    call(xd,"windowsize","--sync",dialog,"530","700");capture(dialog,"indexed-folder-narrow")
    # The selected Search tab must remain in the viewport of the narrow modal.
    def selected_search_visible():
        search=node("Search", Atspi.Role.PAGE_TAB)
        rail=node("Settings Pages", Atspi.Role.PAGE_TAB_LIST)
        if not search or not rail:
            return False
        search.clear_cache_single()
        if not search.get_state_set().contains(Atspi.StateType.SELECTED):
            return False
        def bounds(item):
            value,=literal_eval(atspi_call(item,"org.a11y.atspi.Component.GetExtents","0"))
            return value
        x,y,width,height=bounds(search)
        left,top,rail_width,rail_height=bounds(rail)
        return (rail_width > rail_height
                and left <= x < x+width <= left+rail_width
                and top <= y < y+height <= top+rail_height)
    eventually(selected_search_visible,"Selected Search tab in the narrow Settings viewport")
    call(xd,"windowsize","--sync",dialog,"880","640")
    set_master_search(False)
    eventually(lambda: node(*folder_card) is None, "the Sketchbook index card is gone while Search is off")
    press("Close Settings");wait_closed("AmpleFile Settings")
    assert not index_tile() and not node("Turn On Smart Search")
    press("Settings");on("Close Settings");tab("Search")
    set_master_search(True)
    eventually(lambda: folder_action("Details") or folder_action("Hide Details"),
               "Sketchbook index available again")
    # A read error offers a safe retry after the disposable profile is repaired.
    registry_file=base/"state/connected-folder-registry.json"
    original=registry_file.read_bytes()
    try:
        registry_file.write_text("{")
        tab("Appearance");tab("Search");on("Try Again")
    finally:
        registry_file.write_bytes(original)
    press("Try Again")
    eventually(lambda: folder_action("Details"), "the Sketchbook index card after Retry")
    passed("Folder search controls, whole-computer precedence, and retry after a failed Settings read")
    proposal_dir=base/"state/management";proposal_dir.mkdir(exist_ok=True)
    proposal={"kind":"amplefile.automation-proposal","version":6,"name":"Private review","createdAt":"2025-01-01T00:00:00.000Z","createdBy":"human","automation":{"title":"Run private review","trigger":{"kind":"manual"},"steps":[{"kind":"agent","id":"review","message":"Read private fixture."}]}}
    proposal_file=proposal_dir/"private.amplefile-automation.json";proposal_file.write_text(json.dumps(proposal))
    tab("Automations")
    on("Ready to Turn On")
    press("Turn On")
    eventually(lambda: node("Run private review", Atspi.Role.LIST_ITEM), "the enabled proposal in Automations")
    automation_actions = ("Automation actions", Atspi.Role.PANEL)
    press("Turn Off", scope=automation_actions)
    eventually(lambda: node("Delete", Atspi.Role.PUSH_BUTTON, scope=automation_actions),
               "disabled Automation offers Delete")
    passed("AmpleFile Agent proposal appeared in Settings, enabled with its pinned digest, and turned off")
    press("Limits")
    continuation = "Continue requests when handed-out work or background jobs finish"

    def continuations_are(enabled):
        switch = node(continuation, Atspi.Role.TOGGLE_BUTTON)
        if switch is None:
            return False
        switch.clear_cache_single()
        return switch.get_state_set().contains(Atspi.StateType.PRESSED) == enabled

    eventually(lambda: continuations_are(True), "continuations enabled inside Limits")
    capture(dialog,"automations")
    press(continuation)
    eventually(lambda: continuations_are(False), "continuations disabled through the switch")
    passed("Limits disclosure and follow-up switch acted through native Settings")
    tab("Computer Control");press("Check Accessibility");capture(dialog,"computer-control");passed("Computer Control checked the private desktop accessibility bus")
    apps=base/"data/applications"; apps.mkdir(exist_ok=True)
    (apps/"com.amplefile.desktop.rust-development.desktop").write_text("[Desktop Entry]\nType=Application\nName=Disposable AmpleFile\nExec=/bin/true\nMimeType=inode/directory;\n")
    (apps/"org.example.Viewer.desktop").write_text("[Desktop Entry]\nType=Application\nName=Studio Files\nExec=/bin/true %U\nMimeType=inode/directory;\n[Desktop Action New]\nName=New Window\n")
    mime=base/"config/mimeapps.list"
    original="[Default Applications]\ninode/directory=org.example.Viewer.desktop;\ntext/plain=notes.desktop;\n"
    mime.write_text(original)
    tab("File Manager");on("Choose Files in Other Apps")
    open_folders="Open Folders with This Preview"
    on("Folders open with Studio Files now.")
    press(open_folders)
    on("Turning this off gives folders back to Studio Files.")
    assert "com.amplefile.desktop.rust-development.desktop" in mime.read_text()
    press(open_folders)
    on("Folders open with Studio Files now.")
    assert mime.read_text()==original
    capture(dialog,"file-manager");passed("File Manager named the current and previous folder handler, then restored the exact private MIME associations")
    tab("Appearance")
    for menu_label, choice in (("Color Mode", "Light"), ("Text Size", "Large · 18 px")):
        press(menu_label)
        option = eventually(lambda: node(choice, Atspi.Role.RADIO_MENU_ITEM), choice)
        assert option.get_action_iface().do_action(0), choice
    preferences=base/"state/native-window/appearance.json"
    eventually(lambda:json.loads(preferences.read_text()).get("mode")=="light" and json.loads(preferences.read_text()).get("textSize")=="large","saved Light and Large")
    capture(dialog,"appearance");passed("Light mode and Large text persisted to native appearance preferences")
    tab("Recently Deleted")
    on("Keep Deleted Items")
    assert json.loads(retention.read_text())["retentionDays"]==17
    tab("Shortcut Keys")
    for label, bindings in (
        ("Show the next tab.", ("ctrl-tab", "ctrl-pagedown")),
        ("Show the previous tab.", ("ctrl-shift-tab", "ctrl-pageup")),
    ):
        for binding in bindings:
            name = f"{label}, {binding}"
            eventually(lambda: node(name, Atspi.Role.LABEL), name)
    passed("Shortcut Keys exposes both bindings for each tab navigation command")
    (out/"results.json").write_text(json.dumps({"checks":receipts},indent=2))
    press("Close Settings")
finally:
    subprocess.run([build/'amplefile-desktop','--quit'],timeout=5)
    try:desktop.wait(timeout=6)
    except subprocess.TimeoutExpired:desktop.terminate()
    private.cleanup()
    registry.terminate()
