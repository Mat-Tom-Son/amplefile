"""Compare the decoder's vendored Rust sources with the patched crate."""
import hashlib
from pathlib import Path
import sys
import tarfile

archive_path = Path(sys.argv[1])
digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
if digest != "1932f060d5e7bd49dc9f8b272c1dc5e9ce0ffe141c28be900265d3989b36c9ed":
    sys.exit("The rav1d archive SHA-256 does not match the pinned release.")
root = Path(__file__).resolve().parent
top_level = {"Cargo.toml", "lib.rs", "build.rs", "COPYING", "README.md"}
adapter = root / "single_frame.rs"
if hashlib.sha256(adapter.read_bytes()).hexdigest() != "176cee5ada3d324f873114d43e6a0ddfebe8c36312017d889d8bc0d3baf65a15":
    sys.exit("The AmpleFile single-frame adapter differs from the recorded version.")
retained = {adapter.relative_to(root)}
with tarfile.open(archive_path) as archive:
    for member in archive:
        if not member.isfile():
            continue
        name = Path(member.name).relative_to("rav1d-1.1.0")
        if name.as_posix() not in top_level and not (
            name.parts[0] in {"src", "include"} and name.suffix == ".rs"
        ):
            continue
        retained.add(name)
        expected = archive.extractfile(member).read()
        if name.as_posix() == "src/decode.rs":
            original = b"if f.frame_hdr.as_ref().unwrap().refresh_context != 0 {"
            patched = b"if f.frame_hdr.as_ref().is_some_and(|h| h.refresh_context != 0) {"
            if expected.count(original) != 1:
                sys.exit("The upstream frame cleanup patch context changed.")
            expected = expected.replace(original, patched)
        if name.as_posix() == "lib.rs":
            expected += b"\npub mod single_frame;\n"
        if (root / name).read_bytes() != expected:
            sys.exit(f"Vendored rav1d file differs: {name}")
actual = {
    path.relative_to(root) for path in root.rglob("*")
    if path.is_file() and path.name not in {"PATCHES.md", "check.py"}
}
if retained != actual:
    sys.exit(f"Unexpected rav1d file set: {sorted(str(path) for path in retained ^ actual)}")
print(f"Verified {len(retained)} Rav1d files against the pinned archive and recorded changes.")
