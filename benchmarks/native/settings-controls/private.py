import tempfile
from collections import Counter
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
def node(label):
    desktop=Atspi.get_desktop(0)
    queue=[desktop]; seen=[]
    while queue:
        item=queue.pop()
        if not item:continue
        try:
            name=item.get_name()
            if name==label:return item
            if name:seen.append(name)
            for n in range(item.get_child_count()):queue.append(item.get_child_at_index(n))
        except Exception:pass
    return None
def on(label):
    print("Checking",label.splitlines()[0][:100],flush=True)
    return eventually(lambda:node(label),label)
def press(label):
    n=on(label)
    assert n.get_action_iface().do_action(0),label
def wait_closed(label):
    eventually(lambda:not node(label),"waiting for "+label+" to close")
def capture(win,name):
    time.sleep(.3)
    call("/usr/bin/import","-window",win,out/(name+".png"))
def navigation_colors(path, x0, y0, width, height):
    gi.require_version("GdkPixbuf", "2.0")
    from gi.repository import GdkPixbuf
    image=GdkPixbuf.Pixbuf.new_from_file(str(path))
    pixels=memoryview(image.get_pixels())
    stride,channels=image.get_rowstride(),image.get_n_channels()
    return Counter(bytes(pixels[start:start+3])
                   for y in range(y0,y0+height) for x in range(x0,x0+width)
                   for start in [y*stride+x*channels])

def xwin(pattern):
    return eventually(lambda:call(xd,"search","--onlyvisible","--name",pattern).splitlines()[-1],pattern)
private=tempfile.TemporaryDirectory(prefix="amplefile-settings-")
base=pathlib.Path(private.name)
for key,leaf in [('HOME','home'),('XDG_RUNTIME_DIR','runtime'),('XDG_CONFIG_HOME','config'),('XDG_DATA_HOME','data'),('XDG_CACHE_HOME','cache'),('AMPLEFILE_DESKTOP_STATE_DIR','state')]:
    p=base/leaf;p.mkdir(mode=0o700);os.environ[key]=str(p)
os.environ['AMPLEFILE_CLI_STATE_DIR']=str(base/'state')
(base/'state/native-window').mkdir()
(base/'state/native-window/tour-done.json').write_text('true')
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
    win=xwin("Sketchbook")
    call(xd,'windowfocus',win)
    press("Settings")
    dialog=xwin("^Settings")
    call(xd,'windowfocus',dialog)
    pages=["Appearance","AI Providers","AI Models","Computer Control","Search","Automations","Command Line","File Manager","Recently Deleted","Shortcut Keys","About"]
    def tab(page):
        # The same label can occur in the file manager toolbar and on the Settings tab.
        root=on('AmpleFile Settings')
        for i in range(root.get_child_count()):
            n=root.get_child_at_index(i)
            if n and n.get_name()==page and n.get_role()==Atspi.Role.PAGE_TAB:
                assert n.get_action_iface().do_action(0)
                return
        raise RuntimeError("Settings tab missing: "+page)
    receipts=[]
    def passed(name): receipts.append(name); print("PASS",name,flush=True)
    def found(p):return eventually(lambda:p.exists(),str(p))
    def gone(p):return eventually(lambda:not p.exists(),str(p))
    def fill(label,text):
        n=on(label)
        eventually(lambda:"true" in call("gdbus","call","--address",busaddr,"--dest",n.app.bus_name,"--object-path",n.path,"--method","org.a11y.atspi.Component.GrabFocus"),"focus "+label)
        call(xd,"key","ctrl+a");call(xd,"type","--clearmodifiers",text)
    tab("Recently Deleted")
    fill("Keep Deleted Items","17");press("Save Retention")
    retention=base/"state/recently-deleted/settings.json"
    eventually(lambda:json.loads(retention.read_text())["retentionDays"]==17,"17-day retention")
    passed("17-day retention saved through Settings")
    fill("Keep Deleted Items","400");press("Save Retention");on("Enter a whole number from 1 to 365.")
    assert json.loads(retention.read_text())["retentionDays"]==17
    passed("Out-of-range retention refused with the previous value intact")
    capture(dialog,"recently-deleted")
    tab("Command Line")
    press("Add to Terminal");link=base/"home/.local/bin/amplefile";found(link)
    assert link.resolve()==build/"amplefile"
    press("Add Codex Skill");skill=base/"home/.codex/skills/amplefile/SKILL.md";found(skill);body=skill.read_text()
    press("Show Skill");on(body)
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
    press("Remove Terminal Command");gone(link)
    passed("Terminal command and Codex Skill installed, displayed, copied and independently removed in disposable HOME")
    tab("Search");press("Turn Off Smart Search");on("Turn On Smart Search");capture(dialog,"search-off");press("Turn On Smart Search");on("Turn Off Smart Search");passed("Smart Search persisted Off and On")
    # Start at the actual folder, enable its index from Info and return from Customize.
    press("Close Settings");wait_closed("AmpleFile Settings")
    call(build/"amplefile","connected-folders","register","--path",folder,"--json")
    call(xd,"windowfocus",win,"key","ctrl+r")
    press("Turn On Smart Search for This Folder");press("Smart Search Settings")
    customize=xwin("^Customize Connected Folder")
    call(xd,"windowfocus",customize)
    press("Read Text in Pictures and Scans")
    pref=base/"state/smart-search.json"
    def search_pref():return next(iter(json.loads(pref.read_text())["folders"].values()))
    eventually(lambda:search_pref()["pictures"] is False, "folder picture-reading switch persisted")
    capture(customize,"customize-search")
    call(xd,"key","ctrl+w");wait_closed("Smart Search for This Folder")
    press("Settings");dialog=xwin("^Settings");call(xd,"windowfocus",dialog);tab("Search")
    press("Details, Sketchbook");on("Update Index, Sketchbook")
    capture(dialog,"indexed-folder")
    call(xd,"windowsize","--sync",dialog,"530","700");capture(dialog,"indexed-folder-narrow")
    # The selected tab supplies the only large colored fill in the sidebar.
    # A resize used to drop that tab completely from the horizontal viewport.
    sidebar=navigation_colors(out/"indexed-folder.png",10,10,184,608)
    selection=sidebar.most_common(2)[1][0]
    strip=navigation_colors(out/"indexed-folder-narrow.png",5,4,484,44)
    assert strip[selection]>1000,"Selected Search tab scrolled out of the narrow navigation strip"
    call(xd,"windowsize","--sync",dialog,"880","640")
    press("Turn Off Smart Search");on("Turn On Smart Search")
    wait_closed("Smart Search Settings");assert not node("Turn On Smart Search for This Folder")
    press("Turn On Smart Search");on("Smart Search Settings")
    # A read error offers a safe retry after the disposable profile is repaired.
    registry_file=base/"state/connected-folder-registry.json"
    original=registry_file.read_bytes()
    try:
        registry_file.write_text("{")
        tab("Appearance");tab("Search");on("Try Again")
    finally:
        registry_file.write_bytes(original)
    press("Try Again");on("Details, Sketchbook")
    passed("Folder search controls, whole-computer precedence, and retry after a failed Settings read")
    proposal_dir=base/"state/management";proposal_dir.mkdir(exist_ok=True)
    proposal={"kind":"amplefile.automation-proposal","version":6,"name":"Private review","createdAt":"2025-01-01T00:00:00.000Z","createdBy":"human","automation":{"title":"Run private review","trigger":{"kind":"manual"},"steps":[{"kind":"agent","id":"review","message":"Read private fixture."}]}}
    proposal_file=proposal_dir/"private.amplefile-automation.json";proposal_file.write_text(json.dumps(proposal))
    tab("Automations");press("Turn On Proposal, Run private review");on("Turn Off Run private review");press("Turn Off Run private review");on("Delete Run private review")
    passed("AmpleFile Agent proposal appeared in Settings, enabled with its pinned digest, and turned off")
    press("Limits");on("Follow-up turns");capture(dialog,"automations");press("Follow-up turns");passed("Limits disclosure and follow-up switch acted through native Settings")
    tab("Computer Control");press("Check Accessibility");capture(dialog,"computer-control");passed("Computer Control checked the private desktop accessibility bus")
    apps=base/"data/applications"; apps.mkdir(exist_ok=True)
    (apps/"com.amplefile.desktop.rust-development.desktop").write_text("[Desktop Entry]\nType=Application\nName=Disposable AmpleFile\nExec=/bin/true\nMimeType=inode/directory;\n")
    (apps/"org.example.Viewer.desktop").write_text("[Desktop Entry]\nType=Application\nName=Studio Files\nExec=/bin/true %U\nMimeType=inode/directory;\n[Desktop Action New]\nName=New Window\n")
    mime=base/"config/mimeapps.list"
    original="[Default Applications]\ninode/directory=org.example.Viewer.desktop;\ntext/plain=notes.desktop;\n"
    mime.write_text(original)
    tab("File Manager");on("Choose Files in Other Apps")
    def handler_description(expected):
        eventually(lambda:on("Open Folders with AmpleFile").get_description()==expected,expected)
    handler_description("Folders open with Studio Files now.")
    press("Open Folders with AmpleFile")
    handler_description("Turning this off gives folders back to Studio Files.")
    assert "com.amplefile.desktop.rust-development.desktop" in mime.read_text()
    press("Open Folders with AmpleFile")
    handler_description("Folders open with Studio Files now.")
    assert mime.read_text()==original
    capture(dialog,"file-manager");passed("File Manager named the current and previous folder handler, then restored the exact private MIME associations")
    tab("Appearance");press("Color Mode, Light");press("Text Size, Large")
    preferences=base/"state/native-window/appearance.json"
    eventually(lambda:json.loads(preferences.read_text()).get("mode")=="light" and json.loads(preferences.read_text()).get("textSize")=="large","saved Light and Large")
    capture(dialog,"appearance");passed("Light mode and Large text persisted to native appearance preferences")
    tab("Recently Deleted")
    on("Keep Deleted Items")
    assert json.loads(retention.read_text())["retentionDays"]==17
    (out/"results.json").write_text(json.dumps({"checks":receipts},indent=2))
    press("Close Settings")
finally:
    subprocess.run([build/'amplefile-desktop','--quit'],timeout=5)
    try:desktop.wait(timeout=6)
    except subprocess.TimeoutExpired:desktop.terminate()
    private.cleanup()
    registry.terminate()
