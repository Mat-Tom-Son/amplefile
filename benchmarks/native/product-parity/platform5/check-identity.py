"""Exercise Core's compiled identity generator with disposable product identities."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def check(generator):
    preview = json.loads(Path("packaging/native/product-identity.json").read_bytes())
    release = json.loads(Path("src/shared/product-identity.json").read_bytes())
    with tempfile.TemporaryDirectory(prefix="preview-identity-") as directory:
        root = Path(directory)
        manifest = root / "crates/amplefile-core"
        output = root / "output"
        preview_file = root / "packaging/native/product-identity.json"
        release_file = root / "src/shared/product-identity.json"
        for folder in (manifest, output, preview_file.parent, release_file.parent):
            folder.mkdir(parents=True)

        def run(overrides, released):
            preview_file.write_text(json.dumps(preview | overrides))
            release_file.write_text(json.dumps(released))
            return subprocess.run(
                [generator],
                env=os.environ | {"CARGO_MANIFEST_DIR": str(manifest), "OUT_DIR": str(output)},
                capture_output=True,
                text=True,
            )

        smoke = release["macSmokeAppId"]
        for overrides, released in (
            ({"appId": smoke}, release),
            ({"appId": "com.amplefile.desktop.other-smoke"},
             release | {"localSmokeAppId": "com.amplefile.desktop.other-smoke"}),
            ({"internalProtocol": release["internalProtocol"].upper()}, release),
        ):
            result = run(overrides, released)
            assert result.returncode and "use separate registrations" in result.stderr, result
        run({}, release).check_returncode()
        generated = (output / "product_identity.rs").read_text()
        assert f'pub const APP_ID: &str = "{preview["appId"]}";' in generated
        assert f'pub const CLI_COMMAND: &str = "{preview["cliCommand"]}";' in generated
        print("PASS Core rejected both smoke app IDs and the case-folded release scheme.")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve())
