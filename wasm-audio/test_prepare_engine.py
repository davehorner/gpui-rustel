"""Preparation must be idempotent across Git line-ending and diff settings."""
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import prepare_engine as engine

class PrepareEngineTests(unittest.TestCase):
    def test_fresh_apply_repeat_line_endings_and_unexpected_edits(self):
        with tempfile.TemporaryDirectory(prefix="rustel-engine-prepare-") as directory:
            root=Path(directory)
            checkout=root/"engine"
            checkout.mkdir()
            def git(*args):
                return subprocess.check_output(["git","-C",str(checkout),*args],stderr=subprocess.PIPE)
            git("init")
            git("config","user.name","Preparation test")
            git("config","user.email","test@example.invalid")
            git("config","core.autocrlf","false")
            source=checkout/"crates/lib.rs"
            source.parent.mkdir()
            baseline=b"// engine\npub fn value()->u32 { 1 }\n"
            expected=baseline.replace(b"{ 1 }",b"{ 2 }")
            source.write_bytes(baseline)
            git("add","crates")
            git("commit","-m","Pinned fixture")
            revision=git("rev-parse","HEAD").decode().strip()
            source.write_bytes(expected)
            patches=root/"patches"
            patches.mkdir()
            (patches/"browser-portability.patch").write_bytes(engine.engine_diff(checkout))
            source.write_bytes(baseline)
            with patch.object(engine,"CHECKOUT",checkout),patch.object(engine,"REVISION",revision),patch.object(engine,"HERE",root):
                engine.prepare() # Fresh clone: applies the patch.
                self.assertEqual(source.read_bytes().replace(b"\r\n",b"\n"),expected)
                for autocrlf in ("true","false"):
                    git("config","core.autocrlf",autocrlf)
                    git("config","core.abbrev","12")
                    git("config","diff.algorithm","histogram")
                    git("config","diff.context","8")
                    git("config","diff.noprefix","true")
                    for newline in (b"\r\n",b"\n"):
                        source.write_bytes(expected.replace(b"\n",newline))
                        engine.prepare() # Subsequent CI/build preparation.
                        engine.prepare()
                changed=expected.replace(b"{ 2 }",b"{ 3 }")
                source.write_bytes(changed)
                with self.assertRaisesRegex(SystemExit,"Unrecognized local edits"):
                    engine.prepare()
                self.assertEqual(source.read_bytes(),changed,"refused edits must remain intact")

if __name__=="__main__":unittest.main()
