"""One set of synthetic folder and profile records for both desktop builds."""
from datetime import datetime
import json
from pathlib import Path
import subprocess
from urllib.parse import quote
from zipfile import ZipFile

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
STANDARD = Path("home/Documents/Project Notes")
PARENT = Path("home/Research Atlas")
LONG_NAME = "Summary of observations from the northern field expedition and planning workshop.txt"


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def spreadsheet(path):
    with ZipFile(path, "w") as workbook:
        contents = {
            "[Content_Types].xml": """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>""",
            "_rels/.rels": """<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>""",
            "xl/workbook.xml": """<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Plots" sheetId="1" r:id="rId1"/></sheets></workbook>""",
            "xl/_rels/workbook.xml.rels": """<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>""",
            "xl/worksheets/sheet1.xml": """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>North Plot</t></is></c><c r="B1"><v>12</v></c></row></sheetData>
</worksheet>""",
        }
        for name, content in contents.items():
            workbook.writestr(name, content)


def seed_file_manager(profile):
    """Give both installed identities the same ordinary folder handler."""
    applications = profile / "data/applications"
    applications.mkdir(exist_ok=True)
    (applications / "amplefile.desktop").write_text(
        "[Desktop Entry]\nType=Application\nName=AmpleFile\nExec=/usr/bin/true\n"
        "MimeType=inode/directory;\n"
    )
    (profile / "config/mimeapps.list").write_text(
        "[Default Applications]\ninode/directory=org.gnome.Nautilus.desktop;\n"
    )


def prepare(profile, theme, seeded, text_size="standard", ranked_search=False):
    for directory in ("home", "config", "data", "cache", "state", "runtime", "bin"):
        (profile / directory).mkdir(parents=True, exist_ok=True, mode=0o700)
    fonts = profile / "config/fontconfig"
    fonts.mkdir()
    font = HERE.parents[2] / "crates/amplefile-desktop/assets/InterVariable.ttf"
    font_dir = profile / "data/fonts"
    font_dir.mkdir()
    (font_dir / font.name).symlink_to(font)
    (fonts / "fonts.conf").write_text("""<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <alias binding="strong"><family>system-ui</family><prefer><family>Inter</family></prefer></alias>
  <alias binding="strong"><family>sans-serif</family><prefer><family>Inter</family></prefer></alias>
</fontconfig>
""")
    for name in ("Desktop", "Downloads", "Documents", "Pictures"):
        (profile / "home" / name).mkdir(exist_ok=True)
    standard = profile / STANDARD
    for name in ("Drafts", "Resources"):
        (standard / name).mkdir(parents=True, exist_ok=True)
    (standard / LONG_NAME).write_text("North and south plot observations.\n")
    (standard / "Meeting Notes.txt").write_text("Bring the budget and the field notes.\n")
    (standard / "Drafts/Meeting Notes.txt").write_text("A draft of the meeting notes.\n")
    art = Image.new("RGB", (256, 156), "#c0d8e7")
    draw = ImageDraw.Draw(art)
    draw.polygon([(0, 156), (52, 55), (120, 156)], fill="#68816f")
    draw.polygon([(57, 156), (134, 35), (256, 156)], fill="#405e59")
    art.save(standard / "Field Photo.png")
    page = Image.new("RGB", (300, 360), "white")
    ImageDraw.Draw(page).text((32, 35), "FIELD VISIT BRIEF\n\nNorth and south plot notes", fill="black")
    page.save(standard / "Field Brief.pdf")
    spreadsheet(standard / "Field Budget.xlsx")
    write_json(profile / "state/native-window/appearance.json", {
        "version": 2, "mode": theme, "motion": "reduce", "textSize": text_size,
        "palette": "original", "accent": "system", "font": "default",
        "readingFont": "app", "readingSize": 15, "codeFont": "system",
        "density": "standard", "measure": "standard", "spacing": "standard",
        "messages": "tinted", "contrast": "system", "transparency": "system",
        "chatSteps": "every",
    })
    if not seeded:
        return
    if ranked_search:
        write_json(profile / "state/smart-search.json", {
            "version": 2,
            "folders": {"space-1a71000000000001": {"mode": "on", "pictures": False}},
        })
    write_json(profile / "state/native-window/sidebar-folders.json", [str(standard)])
    write_json(profile / "state/native-window/sidebar-expanded.json", ["space-1a71000000000001"])

    parent = profile / PARENT
    (parent / "Field Studies").mkdir(parents=True)
    (parent / "Archives").mkdir()
    (parent / "Archives/Old map.txt").write_text("Archived field map.\n")
    (parent / "Field notes.txt").write_text("The north plot has twelve samples. The south plot has nine.\n")
    (parent / "Field Studies/Sampling Plan.txt").write_text("Review both plots on the next visit.\n")
    # XDG Trash records are consumed by the normal desktop Trash readers.
    trash = profile / "data/Trash"
    (trash / "files").mkdir(parents=True)
    (trash / "info").mkdir()
    (trash / "files/Old Sketch.txt").write_text("Retired sample sketch.\n")
    (trash / "info/Old Sketch.txt.trashinfo").write_text(
        f"[Trash Info]\nPath={quote(str(standard / 'Old Sketch.txt'))}\n"
        f"DeletionDate={datetime.now():%Y-%m-%dT%H:%M:%S}\n"
    )
    # External npm-style installation for an offline advisory in Rust. The release
    # looks for Pi in the same PATH and uses its own Engine advisory machinery.
    npm = profile / "bin/npm"
    npm.write_text("""#!/bin/sh
case "$1" in
    outdated) printf '%s\\n' '{"@earendil-works/pi-coding-agent":{"current":"1.8.0","latest":"1.9.0"}}'; exit 1 ;;
    view|show) printf '%s\\n' '"1.9.0"' ;;
    *) exit 1 ;;
esac
""")
    npm.chmod(0o700)
    package = profile / "lib/node_modules/@earendil-works/pi-coding-agent"
    package.mkdir(parents=True)
    write_json(package / "package.json", {"name": "@earendil-works/pi-coding-agent", "version": "1.8.0"})
    subprocess.run(["install", "-m", "0700", HERE / "peer.py", package / "pi"], check=True)
    (profile / "bin/pi").symlink_to(package / "pi")


def seed_release(profile, source, node, env, only):
    flags = ["--recently-deleted"] if not only or "recently-deleted-confirmation" in only else []
    subprocess.run([node, "--experimental-transform-types", HERE / "seed.mjs", source, profile, *flags],
                   env=env, check=True, timeout=25)
