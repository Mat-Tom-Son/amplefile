#!/usr/bin/env python3
"""Regression checks for the native reader's build inputs."""

import hashlib
import io
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
FETCHER = runpy.run_path(ROOT / "scripts/fetch-reader-models.py")


class ReaderModelInputs(unittest.TestCase):
    def test_model_digest_reads_the_entire_file_on_python_39(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "weights"
            for contents in (b"", bytes(range(256)) * 4096 + b"end"):
                path.write_bytes(contents)
                with patch.object(hashlib, "file_digest", None, create=True):
                    self.assertEqual(FETCHER["digest"](path), hashlib.sha256(contents).hexdigest())

    def test_cache_defaults_and_override(self):
        with tempfile.TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            env = {"HOME": str(scratch / "home"), "XDG_CACHE_HOME": str(scratch / "cache")}
            with patch.dict(os.environ, env, clear=True):
                self.assertEqual(
                    FETCHER["model_cache"](), scratch / "cache/amplefile-build/reader-models"
                )
                os.environ["XDG_CACHE_HOME"] = "relative-path"
                self.assertEqual(
                    FETCHER["model_cache"](), scratch / "home/.cache/amplefile-build/reader-models"
                )
                os.environ["AMPLEFILE_READER_MODEL_CACHE"] = str(scratch / "weights")
                self.assertEqual(FETCHER["model_cache"](), scratch / "weights")

    def test_model_download_is_bounded_without_content_length(self):
        url = "https://example.invalid/model"
        contents = b"model"
        digest = hashlib.sha256(contents).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            destination = Path(tmp) / "download"
            for payload in (contents, contents + b"extra"):
                response = io.BytesIO(payload)
                response.headers = {}
                with patch("urllib.request.urlopen", return_value=response):
                    if payload == contents:
                        FETCHER["fetch"](url, destination, digest, len(contents))
                        self.assertEqual(destination.read_bytes(), contents)
                    else:
                        with self.assertRaisesRegex(ValueError, "exceeds the pinned size"):
                            FETCHER["fetch"](url, destination, digest, len(contents))
                        self.assertLessEqual(destination.stat().st_size, len(contents))

    def test_optimized_python_rejects_an_unpinned_vendor_archive(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "rav1d.crate"
            with tarfile.open(archive, "w"):
                pass
            result = subprocess.run(
                [sys.executable, "-O", ROOT / "vendor/rav1d/check.py", archive],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("SHA-256", result.stderr)


if __name__ == "__main__":
    unittest.main()
