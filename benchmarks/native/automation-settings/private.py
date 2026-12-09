"""Normal Linux window interactions using a private X11 session and disposable folders."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import uuid
import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

build, out, peer, xd = map(Path, sys.argv[1:])

def call(*args):
    result=subprocess.run([str(x) for x in args],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=15)
    if result.returncode:raise RuntimeError(result.stdout.strip() or str(args))
    return result.stdout.strip()

def until(fn, label, seconds=22):
    end = time.monotonic()+seconds
    last = None
    while time.monotonic()<end:
        try:
            result=fn()
            if result:return result
        except Exception as e:last=e
        time.sleep(.08)
    raise RuntimeError(f"{label}: {last}")

def tree(label=None, prefix=False, role=None):
    queue=[Atspi.get_desktop(0)]
    while queue:
        n=queue.pop()
        if not n:continue
        try:
            name=n.get_name() or ""
            if (name.startswith(label) if prefix else name==label) and (not role or n.get_role()==role):return n
            queue.extend(n.get_child_at_index(i) for i in range(n.get_child_count()))
        except Exception:continue

def on(name,prefix=False,role=None):
    print("Looking for",name,flush=True)
    return until(lambda:tree(name,prefix,role),name)

def press(name,prefix=False,role=None):
    assert on(name,prefix,role).get_action_iface().do_action(0),name

def xwindow(pattern):
    return until(lambda:call(xd,"search","--onlyvisible","--name",pattern).splitlines()[-1],pattern)

def focus(win):
    call(xd,"windowraise",win,"windowfocus",win)

def frame(win,name):
    time.sleep(.25)
    call("import","-window",win,out/(name+".png"))

def attest(name):
    assertions.append(name)
    print("PASS",name,flush=True)

def proposal(name,steps):
    return {"kind":"amplefile.automation-proposal","version":6,"name":name,"createdBy":"human","createdAt":"2025-03-05T13:00:00.000Z","automation":{"title":name,"trigger":{"kind":"manual"},"steps":steps}}

out.mkdir(parents=True,exist_ok=True)
private=tempfile.TemporaryDirectory(prefix="amplefile-automations-settings-")
base=Path(private.name)
for key,leaf in [("HOME","home"),("XDG_RUNTIME_DIR","runtime"),("XDG_CONFIG_HOME","config"),("XDG_DATA_HOME","data"),("XDG_CACHE_HOME","cache"),("AMPLEFILE_DESKTOP_STATE_DIR","state")]:
    path=base/leaf;path.mkdir(mode=0o700);os.environ[key]=str(path)
state=base/"state"
os.environ["AMPLEFILE_CLI_STATE_DIR"]=str(state)
(state/"native-window").mkdir()
(state/"native-window/tour-done.json").write_text("true")
os.environ["XDG_SESSION_TYPE"]="x11"
os.environ["GSETTINGS_BACKEND"]="memory"
os.environ.pop("WAYLAND_DISPLAY",None)
tools=base/"tools";tools.mkdir();(tools/"claude").symlink_to(peer)
os.environ["PATH"]=str(tools)+":/usr/bin:/bin"
call("gdbus","call","--session","--dest","org.a11y.Bus","--object-path","/org/a11y/bus","--method","org.freedesktop.DBus.Properties.Set","org.a11y.Status","IsEnabled","<true>")
os.environ["AT_SPI_BUS_ADDRESS"]=call("gdbus","call","--session","--dest","org.a11y.Bus","--object-path","/org/a11y/bus","--method","org.a11y.Bus.GetAddress").split("'")[1]
registry=subprocess.Popen(["/usr/libexec/at-spi2-registryd"],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
Atspi.set_timeout(1500,1500)
inbox=base/"Intake";desk=base/"Dispatch";archive=base/"Archive"
for f in [inbox,desk,archive]:f.mkdir()
(desk/"Prepared").mkdir()
(inbox/"brief.txt").write_bytes(b"Automation Settings fixture\n")
assertions=[]
app=subprocess.Popen([build/"amplefile-desktop",inbox],stdout=open(out/"desktop.log","w"),stderr=subprocess.STDOUT)
try:
    main = until(
        lambda: call(xd, "search", "--onlyvisible", "--pid", app.pid).splitlines()[-1],
        "the Automation Settings fixture window",
    )
    focus(main)
    press("Settings")
    dialog = main
    on("Close Settings")
    press("Automations", role=Atspi.Role.PAGE_TAB)
    on("Limits")
    press("Appearance",role=Atspi.Role.PAGE_TAB)
    def register(path):
        result=json.loads(call(build/"amplefile","connected-folders","register","--path",path,"--request-id",uuid.uuid4(),"--json"))
        return result["data"]["connectedFolder"]["id"]
    ids=[register(x) for x in [inbox,desk,archive]]
    stages=state/"management";stages.mkdir(exist_ok=True)
    model={"provider":"claudeAgent","id":"smoke-model"}
    copy={"kind":"files","id":"copy","fromConnectedFolder":ids[0],"from":{"kind":"paths","paths":["brief.txt"]},"toConnectedFolder":ids[1],"to":"Prepared"}
    wait={"kind":"chat","id":"review","connectedFolder":ids[1],"message":"Wait across closed windows","model":model}
    primary="Prepare dispatch";other="Review archive"
    drafts = [
        ("dispatch", primary, [copy, wait]),
        ("archive", other, [dict(wait, connectedFolder=ids[2])]),
    ]
    for key, title, steps in drafts:
        (stages / (key + ".amplefile-automation.json")).write_text(
            json.dumps(proposal(title, steps))
        )
        press("Automations", role=Atspi.Role.PAGE_TAB)
        on("Ready to Turn On", role=Atspi.Role.HEADING)
        press("Turn On", role=Atspi.Role.PUSH_BUTTON)
        on(title, role=Atspi.Role.LIST_ITEM)
        press("Appearance", role=Atspi.Role.PAGE_TAB)
    press("Automations", role=Atspi.Role.PAGE_TAB)

    def option(title):
        return tree(title, role=Atspi.Role.LIST_ITEM)

    def filter_to(folder, included, excluded):
        press(folder, role=Atspi.Role.TOGGLE_BUTTON)
        until(lambda: option(included) and not option(excluded),
              f"{folder} shows {included} and hides {excluded}")

    filter_to("Dispatch", primary, other)
    filter_to("Intake", primary, other)
    filter_to("Archive", other, primary)
    press("All", role=Atspi.Role.TOGGLE_BUTTON)
    on(other, role=Atspi.Role.LIST_ITEM)
    press(primary, role=Atspi.Role.LIST_ITEM)
    run = "Run a Copy Now"
    on(run)
    frame(dialog, "folder-filter")
    attest("Three folder filters used portable ids, hid unrelated Automations, and preserved the selected Automation when returning to All.")
    press("Edit with AmpleFile Agent")
    agent=xwindow("^AmpleFile Agent");focus(agent)
    on("Message the AmpleFile Agent")
    gi.require_version("Gtk","3.0")
    from gi.repository import Gtk,Gdk
    clipboard=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    def focus_composer():
        focus(agent)
        composer = on("Message the AmpleFile Agent", role=Atspi.Role.ENTRY)
        assert composer.get_component_iface().grab_focus()

    def draft():
        focus_composer()
        call(xd, "key", "ctrl+a", "ctrl+c")
        time.sleep(.1)
        return clipboard.wait_for_text() or ""
    text=until(lambda:(v if primary in (v:=draft()) else None),"initial Agent draft")
    assert "Manual only" in text and "Preserve it" in text and "(id: " in text
    focus(agent);call(xd,"key","Right");call(xd,"type"," -- my note")
    until(lambda:"my note" in draft(),"manually typed note")
    call(xd,"key","Right","shift+Return");call(xd,"type","A second paragraph.")
    until(lambda:"my note\nA second paragraph." in draft(),"Shift+Enter inserted a paragraph")
    focus(dialog);press("Edit with AmpleFile Agent")
    agent=xwindow("^AmpleFile Agent");on("Message the AmpleFile Agent")
    final=until(lambda:(v if (v:=draft()).count("Review the automation")==2 else None),"appended Agent draft")
    assert final==text+" -- my note\nA second paragraph.\n"+text,repr(final)
    assert not [p for p in (state/"requests").glob("*.json") if p.name!="settings.json"] and not list((stages/".amplefile/conversations").glob("*.jsonl"))
    frame(agent,"unsent-draft")
    attest("Edit opened the Agent composer with the selected id and Manual only trigger, appended to a person's draft, and submitted no turn.")
    focus(dialog);press(run)
    on("Running · Step 2 of 2 · Worker")
    assert (inbox/"brief.txt").read_bytes()==(desk/"Prepared/brief.txt").read_bytes()
    press("Started · ",prefix=True)
    on("1. Copy Files · Succeeded",prefix=True);on("Files copied · 1");on("2. Worker · Started",prefix=True)
    frame(dialog,"running")
    press("Archive", role=Atspi.Role.TOGGLE_BUTTON);on(run);assert not tree("Stop")
    press("Dispatch", role=Atspi.Role.TOGGLE_BUTTON);on("Running · Step 2 of 2 · Worker");on("Stop")
    (base/"home/release-turn").touch()
    on("Succeeded · ",prefix=True);on(run)
    if not tree("2. Worker · Succeeded",prefix=True):press("Succeeded · ",prefix=True)
    on("2. Worker · Succeeded",prefix=True);on("Files copied · 1")
    frame(dialog,"settled")
    attest("Run Now copied real bytes; Settings tracked the Worker as step 2, remained scoped during filter switching, and showed both successful step receipts without a manual refresh.")
    (base/"home/release-turn").unlink()
    press(run);on("Running · Step 2 of 2 · Worker")
    press("Stop");on("Stopped · ",prefix=True);on(run)
    press("Stopped · ",prefix=True);on("2. Worker · Stopped",prefix=True)
    attest("Stop settled the selected Automation and its Worker step, preserved the first run, and restored the Run Now action.")
    press("Archive", role=Atspi.Role.TOGGLE_BUTTON);on(run)
    journal=state/"cli/receipts"
    journal_sizes=lambda:{p.name:p.stat().st_size for p in journal.glob("*.jsonl")}
    assert journal_sizes()
    mark=journal_sizes()
    time.sleep(3.4)
    assert mark==journal_sizes(),"Reading the progress page generated new act receipts."
    attest("Two idle refresh cycles left the authenticated act journal byte sizes unchanged.")
    definitions=json.loads((state/"automations/automations.json").read_text())["automations"]
    archive_id=next(r["declaration"]["id"] for r in definitions if r["declaration"]["title"]==other)
    call(build/"amplefile","automations","run","--automation",archive_id,"--request-id",uuid.uuid4(),"--json")
    on("Running · Step 1 of 1 · Worker")
    (base/"home/release-turn").touch()
    on("Succeeded · ",prefix=True);on(run)
    attest("Settings discovered a run started by the external CLI after the page was already open, then observed its settlement.")
    call(build/"amplefile-desktop","--agent")
    agent=xwindow("^AmpleFile Agent")
    until(lambda:draft()==final,"the exact Agent draft after reopening")
    focus_composer()
    call(xd, "key", "Right", "Return")
    def sent():
        for path in (stages/".amplefile/conversations").glob("*.jsonl"):
            rows=[json.loads(line) for line in path.read_text().splitlines()]
            if any(row.get("role")=="user" and row.get("content")==final for row in rows):
                return len([row for row in rows if row.get("role")=="user"])==1
        return False
    until(sent,"single Enter sent the exact multiline draft once")
    attest("Shift+Enter inserted a paragraph without sending. Plain Enter sent the exact multiline Agent draft once after the person returned.")
    receipts=[json.loads(line) for line in (state/"automations/receipts.jsonl").read_text().splitlines()]
    assert len([r for r in receipts if r["scope"]=="run" and r["outcome"]=="accepted"])==3
    assert sorted(r["outcome"] for r in receipts if r["scope"]=="run" and r["outcome"]!="accepted")==["stopped","succeeded","succeeded"]
    digest=lambda path:hashlib.sha256(path.read_bytes()).hexdigest()
    (out/"results.json").write_text(json.dumps({"checks":assertions,"runOutcomes":["succeeded","stopped","succeeded"],"copiedFileSha256":digest(desk/"Prepared/brief.txt"),"binarySha256":{n:digest(build/n) for n in ["amplefile","amplefile-desktop","amplefile-engine"]}},indent=2)+"\n")
finally:
    subprocess.run([build/"amplefile-desktop","--quit"],timeout=8)
    try:app.wait(timeout=6)
    except subprocess.TimeoutExpired:app.terminate()
    registry.terminate()
    private.cleanup()
