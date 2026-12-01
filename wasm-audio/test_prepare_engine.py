"""Regression checks for recognizing generated engine changes without losing edits."""
import difflib
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import prepare_engine


class PrepareEngineTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="rustel-prepare-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.repo = self.root / ".build-sources/rustel-browser-engine"
        self.repo.mkdir(parents=True)
        self.git("init", "-q")
        self.git("config", "user.name", "Preparation test")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "core.autocrlf", "true")
        self.file = self.repo / "crates/example.rs"
        self.file.parent.mkdir()
        self.before = "pub const SLOTS: usize = 8192;\n"
        self.after = "pub const SLOTS: usize = 1024;\n"
        self.file.write_text(self.before, encoding="utf-8", newline="\n")
        self.git("add", "crates")
        self.git("commit", "-qm", "Baseline")
        self.file.write_bytes(self.before.replace("\n", "\r\n").encode("utf-8"))
        self.assertIn(b"\r\n", self.file.read_bytes())
        self.here = self.root / "wasm-audio"
        self.portability = self.here / "patches/browser-portability.patch"
        self.portability.parent.mkdir(parents=True)
        # Deliberately omit Git's index header, as the new UI patch sections do.
        self.portability.write_text(self.make_patch(self.before, self.after), encoding="utf-8")
        self.constants = patch.multiple(
            prepare_engine, ROOT=self.root, HERE=self.here, CHECKOUT=self.repo,
            REVISION=self.git("rev-parse", "HEAD").decode().strip(),
        )
        self.constants.start()
        self.addCleanup(self.constants.stop)

    def git(self, *arguments):
        return subprocess.check_output(["git", "-C", str(self.repo), *arguments], stderr=subprocess.PIPE)

    @staticmethod
    def make_patch(before, after):
        return "diff --git a/crates/example.rs b/crates/example.rs\n" + "".join(
            difflib.unified_diff(before.splitlines(True), after.splitlines(True),
                                 fromfile="a/crates/example.rs", tofile="b/crates/example.rs")
        )

    def test_repeated_preparation_accepts_equivalent_patch_formatting_and_crlf(self):
        prepare_engine.prepare()
        self.assertNotEqual(prepare_engine.engine_diff(self.repo), self.portability.read_bytes())
        # An unrelated staged file and the real index must remain untouched.
        (self.repo / "notes.txt").write_text("staged work\n", encoding="utf-8")
        self.git("add", "notes.txt")
        index = (self.repo / ".git/index").read_bytes()
        prepare_engine.prepare()
        self.assertEqual(index, (self.repo / ".git/index").read_bytes())
        self.assertEqual(self.file.read_text(encoding="utf-8"), self.after)

    def test_unrecognized_edits_are_rejected_and_preserved(self):
        prepare_engine.prepare()
        self.file.write_text(self.after + "// unrelated local work\n", encoding="utf-8")
        edited = self.file.read_bytes()
        with self.assertRaisesRegex(SystemExit, "Unrecognized local edits"):
            prepare_engine.prepare()
        self.assertEqual(self.file.read_bytes(), edited)

    def test_known_android_layer_can_be_removed_before_repeated_preparation(self):
        prepare_engine.prepare()
        android = self.root / "android/patches/rustel-android.patch"
        android.parent.mkdir(parents=True)
        android.write_text(self.make_patch(self.after, self.after + "// Android layer\n"), encoding="utf-8")
        self.git("apply", str(android))
        prepare_engine.prepare()
        self.assertEqual(self.file.read_text(encoding="utf-8"), self.after)


class DiffConfigurationTests(unittest.TestCase):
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
            (patches/"browser-portability.patch").write_bytes(prepare_engine.engine_diff(checkout))
            source.write_bytes(baseline)
            with patch.object(prepare_engine,"CHECKOUT",checkout),patch.object(prepare_engine,"REVISION",revision),patch.object(prepare_engine,"HERE",root):
                prepare_engine.prepare() # Fresh clone: applies the patch.
                self.assertEqual(source.read_bytes().replace(b"\r\n",b"\n"),expected)
                for autocrlf in ("true","false"):
                    git("config","core.autocrlf",autocrlf)
                    git("config","core.abbrev","12")
                    git("config","diff.algorithm","histogram")
                    git("config","diff.context","8")
                    git("config","diff.noprefix","true")
                    for newline in (b"\r\n",b"\n"):
                        source.write_bytes(expected.replace(b"\n",newline))
                        prepare_engine.prepare() # Subsequent CI/build preparation.
                        prepare_engine.prepare()
                changed=expected.replace(b"{ 2 }",b"{ 3 }")
                source.write_bytes(changed)
                with self.assertRaisesRegex(SystemExit,"Unrecognized local edits"):
                    prepare_engine.prepare()
                self.assertEqual(source.read_bytes(),changed,"refused edits must remain intact")


if __name__ == "__main__":
    unittest.main()
