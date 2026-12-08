"""Merge the slice registers into register.json and register.md.

Usage: python3 -I merge_register.py <parity-register dir> [--dupes]
"""
import collections, difflib, json, pathlib, re, sys

root = pathlib.Path(sys.argv[1])
SLICES = ["FE-WIN", "FE-PANEL", "FE-SET", "BE-ENG", "BE-DOM", "BE-PLAT"]
SEV = ["P0", "P1", "P2", "P3"]
KINDS = {"missing", "partial", "different", "rust-only", "doc", "scope-cut"}
CONF = {"verified", "likely", "unverified"}

slices, findings, problems = [], [], []
for s in SLICES:
    p = root / f"{s}.json"
    if not p.exists():
        problems.append(f"{s}: file missing")
        continue
    d = json.loads(p.read_text())
    slices.append(d)
    seen = set()
    for f in d["findings"]:
        f.setdefault("slice", s)
        for key in ("id", "title", "area", "severity", "kind", "reference", "rust", "closeWhen", "confidence"):
            if key not in f:
                problems.append(f"{f.get('id', s)}: no {key}")
        if f.get("id") in seen:
            problems.append(f"{f['id']}: duplicate id")
        seen.add(f.get("id"))
        if f.get("severity") not in SEV:
            problems.append(f"{f.get('id')}: severity {f.get('severity')}")
        if f.get("kind") not in KINDS:
            problems.append(f"{f.get('id')}: kind {f.get('kind')}")
        if f.get("confidence") not in CONF:
            problems.append(f"{f.get('id')}: confidence {f.get('confidence')}")
        f.setdefault("status", "open")
        findings.append(f)

ids = {f["id"] for f in findings}
for f in findings:
    keep, areas = [], []
    for r in f.get("related", []) or []:
        if r in ids:
            keep.append(r)
        elif re.fullmatch(r"[A-Z]{2}-[A-Z]+-\d{3}", r):
            problems.append(f"{f['id']}: related {r} not found")
        else:
            areas.append(r)  # a slice or area name rather than a finding id
    f["related"] = keep
    if areas:
        f["relatedSlices"] = sorted(set(areas))
    if not f["related"]:
        del f["related"]


def norm(t):
    return re.sub(r"[^a-z0-9 ]", "", t.lower())


def files(f):
    out = set()
    for side in ("reference", "rust"):
        for e in (f.get(side) or {}).get("evidence", []) or []:
            out.add(re.sub(r":\d+(-\d+)?$", "", e))
    return out


# Candidate duplicates across slices: similar titles, or similar titles plus shared evidence files.
dupes = []
for i, a in enumerate(findings):
    for b in findings[i + 1:]:
        if a["slice"] == b["slice"]:
            continue
        r = difflib.SequenceMatcher(None, norm(a["title"]), norm(b["title"])).ratio()
        shared = files(a) & files(b)
        if r > 0.72 or (r > 0.5 and shared):
            dupes.append((round(r, 2), a["id"], b["id"], a["title"], b["title"]))
dupes.sort(reverse=True)

if "--dupes" in sys.argv:
    for d in dupes:
        print(f"{d[0]}  {d[1]} | {d[2]}\n      {d[3]}\n      {d[4]}")
    print(len(dupes), "candidate pairs")
    sys.exit(0)

# Apply a duplicates file if present: {"ID": "canonical ID", ...}
dfile = root / "duplicates.json"
merged_into = json.loads(dfile.read_text()) if dfile.exists() else {}
for f in findings:
    if f["id"] in merged_into:
        f["status"] = "duplicate"
        f["duplicateOf"] = merged_into[f["id"]]

deffile = root / "deferred.json"
deferred = json.loads(deffile.read_text()) if deffile.exists() else {}
decision = deferred.pop("_decision", "")
for f in findings:
    if f["id"] in deferred and f["status"] == "open":
        f["status"] = "deferred"
        f["deferredBecause"] = deferred[f["id"]]

cfile = root / "closed.json"
closed = json.loads(cfile.read_text()) if cfile.exists() else {}
for f in findings:
    # A lane may have closed a finding in its slice file; record it like closed.json does.
    if f["status"] in ("closed", "blocked", "invalid") and not isinstance(f.get("resolution"), dict):
        f["resolution"] = {"merge": "", "note": str(f.get("resolution", ""))}
for f in findings:
    c = closed.get(f["id"])
    if c and f["status"] == "open":
        f["status"] = c.get("status", "closed")
        f["resolution"] = c

ofile = root / "severity-overrides.json"
overrides = json.loads(ofile.read_text()) if ofile.exists() else {}
for f in findings:
    new = overrides.get(f["id"])
    if new and new != f["severity"]:
        f["originalSeverity"] = f["severity"]
        f["severity"] = new

order = {s: i for i, s in enumerate(SEV)}
findings.sort(key=lambda f: (order.get(f["severity"], 9), SLICES.index(f["slice"]), f["id"]))
open_ = [f for f in findings if f["status"] == "open"]

out = {
    "reference": "linux-0.4.1 (a11465b3)",
    "rebuild": sorted({d.get("rebuildHead", "?") for d in slices}),
    "auditedAt": sorted({d.get("auditedAt", "?")[:10] for d in slices}),
    "slices": [{k: d.get(k) for k in ("slice", "scope", "notCovered", "closedOnArrival", "auditedAt", "rebuildHead")} for d in slices],
    "findings": findings,
}
(root / "register.json").write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")

bySev = collections.Counter(f["severity"] for f in open_)
bySlice = collections.defaultdict(collections.Counter)
for f in open_:
    bySlice[f["slice"]][f["severity"]] += 1
byKind = collections.Counter(f["kind"] for f in open_)


def cell(t):
    return str(t).replace("|", "\\|").replace("\n", " ")


md = []
md.append("# Rust rebuild parity register\n")
md.append(
    "This register lists every known place where the Rust rebuild does not match the Linux prerelease **linux-0.4.1** (`a11465b3`). "
    "[BRIEF.md](BRIEF.md) defines the method, the severity levels and the slices. "
    "`register.json` is the machine-readable copy; the per-slice JSON files are the sources and are regenerated into both.\n"
)
md.append(f"Audited {', '.join(out['auditedAt'])} against rebuild {', '.join(out['rebuild'])}, by reading source only. Neither app was run.\n")
md.append("## Summary\n")
md.append("| Slice | P0 | P1 | P2 | P3 | Open |")
md.append("| --- | ---: | ---: | ---: | ---: | ---: |")
for s in SLICES:
    c = bySlice.get(s, collections.Counter())
    md.append(f"| {s} | {c['P0']} | {c['P1']} | {c['P2']} | {c['P3']} | {sum(c.values())} |")
md.append(f"| **All** | **{bySev['P0']}** | **{bySev['P1']}** | **{bySev['P2']}** | **{bySev['P3']}** | **{len(open_)}** |\n")
md.append("Kinds: " + ", ".join(f"{k} {v}" for k, v in byKind.most_common()) + ".\n")
if closed:
    nclosed = sum(1 for f in findings if f["status"] == "closed")
    nblocked = sum(1 for f in findings if f["status"] == "blocked")
    ninvalid = sum(1 for f in findings if f["status"] == "invalid")
    md.append(f"**Progress:** {nclosed} closed, {nblocked} blocked and {ninvalid} withdrawn as invalid; see [Closed and blocked](#closed-and-blocked).\n")
if deferred:
    md.append(f"{len(deferred)} findings are deferred by an owner decision; see [Deferred](#deferred).\n")
if merged_into:
    md.append(f"{len(merged_into)} cross-slice duplicates are folded into their canonical finding and kept in `register.json` with status `duplicate`.\n")
missing = [p for p in problems if p.endswith("file missing")]
if missing:
    md.append("**Not yet merged:** " + ", ".join(m.split(":")[0] for m in missing) + ".\n")

for sev, label in zip(SEV, ["P0: blocks replacing the prerelease", "P1: used in 0.4.1, missing or different", "P2: partial, secondary paths, edge cases", "P3: wording, layout, cosmetic"]):
    rows = [f for f in open_ if f["severity"] == sev]
    if not rows:
        continue
    md.append(f"## {label}\n")
    md.append("| ID | Area | Kind | Finding | 0.4.1 | Rebuild | Closed when |")
    md.append("| --- | --- | --- | --- | --- | --- | --- |")
    for f in rows:
        md.append(
            f"| {f['id']} | {cell(f['area'])} | {f['kind']} | {cell(f['title'])} | {cell(f['reference'].get('behavior', ''))} | {cell(f['rust'].get('state', ''))} | {cell(f['closeWhen'])} |"
        )
    md.append("")

done = [f for f in findings if f["status"] == "closed"]
stuck = [f for f in findings if f["status"] in ("blocked", "invalid")]
if done or stuck:
    md.append("## Closed and blocked\n")
    md.append("| ID | Severity | Finding | Status | Merged in | Note |")
    md.append("| --- | --- | --- | --- | --- | --- |")
    for f in done + stuck:
        r = f["resolution"]
        md.append(f"| {f['id']} | {f['severity']} | {cell(f['title'])} | {f['status']} | {r.get('merge', '')} | {cell(r.get('note', ''))} |")
    md.append("")

later = [f for f in findings if f["status"] == "deferred"]
if later:
    md.append("## Deferred\n")
    md.append(f"{decision}\n")
    md.append("| ID | Severity | Finding | Why deferred |")
    md.append("| --- | --- | --- | --- |")
    for f in later:
        md.append(f"| {f['id']} | {f['severity']} | {cell(f['title'])} | {cell(f['deferredBecause'])} |")
    md.append("")

md.append("## Slice notes\n")
for d in slices:
    md.append(f"### {d['slice']}\n")
    md.append(f"{d.get('scope', '')}\n")
    if d.get("notCovered"):
        md.append("Not covered:\n")
        md += [f"- {x}" for x in d["notCovered"]]
        md.append("")
    if d.get("closedOnArrival"):
        md.append("Already fixed when audited:\n")
        md += [f"- {x}" for x in d["closedOnArrival"]]
        md.append("")
(root / "register.md").write_text("\n".join(md) + "\n")

print("open", len(open_), dict(bySev), "total", len(findings))
print("problems:", len(problems))
for p in problems[:40]:
    print("  ", p)
