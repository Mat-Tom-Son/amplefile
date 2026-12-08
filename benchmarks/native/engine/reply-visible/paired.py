"""Run balanced private-display Worker keyboard trials from one disposable release seed."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import time

def digest(path):
    with Path(path).open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()

def stats(values):
    s=sorted(values)
    def quant(p):
        at=(len(s)-1)*p
        lo=int(at)
        return round(s[lo]+(s[min(lo+1,len(s)-1)]-s[lo])*(at-lo),2)
    return {"n":len(s),"min":round(s[0],2),"p25":quant(.25),"median":quant(.5),"p75":quant(.75),"p90":quant(.9),"max":round(s[-1],2)}

def write_summary(out, sessions):
    metrics=["returnToFirstVisibleMs","modelEmitToFirstVisibleMs","firstPiTextToFirstVisibleMs","paintSamplingBracketMs"]
    values={}
    def extract(row,m):
        return row["vendorWire"]["firstTextToVisibleMs"] if m=="firstPiTextToFirstVisibleMs" else row[m]
    for mode in ["first-after-launch","subsequent"]:
        values[mode]={}
        for variant in ["release","native"]:
            samples=[s for run in sessions if run["variant"]==variant for s in run["samples"] if s["condition"]==mode]
            if samples: values[mode][variant]={m:stats([extract(s,m) for s in samples]) for m in metrics}
    pairs=[]
    for pair in range(1,5):
        pair_runs={run["variant"]:run for run in sessions if run["pair"]==pair}
        if len(pair_runs)!=2:continue
        item={"pair":pair}
        for mode in ["first-after-launch","subsequent"]:
            q={v:statistics.median(s["returnToFirstVisibleMs"] for s in run["samples"] if s["condition"]==mode) for v,run in pair_runs.items()}
            item[mode]={"nativeMs":round(q["native"],2),"releaseMs":round(q["release"],2),"nativeMinusReleaseMs":round(q["native"]-q["release"],2),"nativeOverRelease":round(q["native"]/q["release"],4)}
        pairs.append(item)
    return {"sessionCount":len(sessions),"balancedPairedSessions":pairs,"metricsByCondition":values}

def run():
    ap=argparse.ArgumentParser()
    for name in ["runner","active","baseline","native_bin","output"]:ap.add_argument(name,type=Path)
    a=ap.parse_args()
    active=a.active.resolve();base=a.baseline.resolve();out=a.output.resolve();binary=a.native_bin.resolve();runner=a.runner.resolve()
    assert active!=base and not active.is_relative_to(base) and not base.is_relative_to(active)
    assert (base/"fixture.json").is_file() and json.loads((base/"fixture.json").read_text())["complete"]
    assert out.parent.exists() and not out.exists(),"Choose a new output directory"
    out.mkdir(mode=0o700);raw=out/"raw";raw.mkdir()
    os.environ.pop("WAYLAND_DISPLAY",None);os.environ.update({"AMPLEFILE_BENCH_TURNS":"4","AMPLEFILE_BENCH_PI_WIRE":"1","XDG_SESSION_TYPE":"x11","VK_DRIVER_FILES":"/usr/share/vulkan/icd.d/lvp_icd.x86_64.json"})
    products={"release":[Path("/opt/AmpleFile/amplefile-desktop"),Path("/opt/AmpleFile/bin/amplefile")],"native":[binary/"amplefile-desktop",binary/"amplefile"]}
    hashes={v:{p.name:digest(p) for p in paths} for v,paths in products.items()}
    plan=[(pair,variant) for pair,order in enumerate([["release","native"],["native","release"],["release","native"],["native","release"]],1) for variant in order]
    (out/"plan.json").write_text(json.dumps({"order":plan,"desktopAndCliSha256":hashes,"engineSha256":digest(binary/"amplefile-engine"),"runnerSha256":digest(runner),"releaseAsarSha256":digest("/opt/AmpleFile/resources/app.asar"),"seedMarkerSha256":digest(base/"fixture.json"),"modelConfigSha256":digest(base/"pi/models.json"),"sessionTrials":4,"pauseBetweenSessionsSeconds":2,"display":"private Xvfb 1440x900, fixed app window 1280x800, X11 software Vulkan","kernel":os.uname().release,"cpu":subprocess.check_output(["lscpu","-J"],text=True).strip()[:8000]},indent=2)+"\n")
    sessions=[]
    for ordinal,(pair,variant) in enumerate(plan,1):
        key=f"{ordinal:02d}-{variant}"
        if active.exists():
            assert json.loads((active/"fixture.json").read_text())["schema"]=="amplefile.linux-installed-fixture.v1"
            active.rename(active.with_name(f"{out.name}-before-{key}"))
        subprocess.run(["cp","-a","--reflink=auto",base,active],check=True)
        assert (active/"fixture.json").read_bytes()==(base/"fixture.json").read_bytes()
        desktop,cli=products[variant];receipt=raw/(key+".json")
        before=os.getloadavg()
        with (raw/(key+".log")).open("wb") as fp:
            subprocess.run(["xvfb-run","-a","-s","-noreset -screen 0 1440x900x24","dbus-run-session","--",runner,variant+"-visible",desktop,cli,active,receipt],stdout=fp,stderr=fp,check=True,timeout=210)
        data=json.loads(receipt.read_text())
        assert data["variant"]==variant and data["desktopSha256"]==hashes[variant][desktop.name]
        assert len(data["samples"])==4 and all(s["realToolRoundTrips"]==2 for s in data["samples"])
        data["pair"]=pair;data["ordinal"]=ordinal;data["loadAverageBefore"]=before;data["loadAverageAfter"]=os.getloadavg()
        sessions.append(data)
        print("Collected",key,flush=True)
        (out/"progress.json").write_text(json.dumps(write_summary(out,sessions),indent=2)+"\n")
        time.sleep(2)
    assert len({s["piExecutableSha256"] for s in sessions})==1 and len({s["model"] for s in sessions})==1
    (out/"raw.json").write_text(json.dumps(sessions,indent=2)+"\n")
    (out/"summary.json").write_text(json.dumps(write_summary(out,sessions),indent=2)+"\n")
if __name__=="__main__":run()
