"""Compare the decoder's vendored Rust sources with the patched crate."""
import hashlib
from pathlib import Path
import sys
import tarfile

archive_path = Path(sys.argv[1])
digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
assert digest == "1932f060d5e7bd49dc9f8b272c1dc5e9ce0ffe141c28be900265d3989b36c9ed"
root = Path(__file__).resolve().parent
top_level = {"Cargo.toml", "lib.rs", "build.rs", "COPYING", "README.md"}
retained = set()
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
            assert expected.count(original) == 1
            expected = expected.replace(original, patched)
        assert (root / name).read_bytes() == expected, name
assert retained == {
    path.relative_to(root) for path in root.rglob("*")
    if path.is_file() and path.name not in {"PATCHES.md", "check.py"}
}
print(f"Verified {len(retained)} Rav1d files against the pinned archive and backport.")
