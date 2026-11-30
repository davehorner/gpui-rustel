"""Fetch a pinned Android platform and apply only verified compatibility patches."""
from pathlib import Path
import hashlib
import io
import os
import subprocess
import sys
import tarfile
import urllib.request

ROOT = Path(__file__).resolve().parent
APP = ROOT.parent
MOBILE_REV = "7548ebc4b24f00494af9976af8852c7163ded9ce"
HAL_VERSION = "29.0.4"
HAL_SHA256 = "97ace1c17727311c22a46e4e3faf56ea6de81af99dcc839bdfb54857b94d448d"

def run(*args, cwd=ROOT):
    subprocess.run(args, cwd=cwd, check=True)

def patch(repo, path):
    if subprocess.run(["git", "apply", "--check", str(path)], cwd=repo, capture_output=True).returncode == 0:
        run("git", "apply", str(path), cwd=repo)
    else:
        run("git", "apply", "--reverse", "--check", str(path), cwd=repo)

def prepare_hal():
    destination = ROOT / "vendor/wgpu-hal"
    if not destination.exists():
        cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
        cached = list((cargo / "registry/cache").glob(f"*/wgpu-hal-{HAL_VERSION}.crate"))
        if cached:
            archive = cached[0].read_bytes()
        else:
            url = f"https://static.crates.io/crates/wgpu-hal/wgpu-hal-{HAL_VERSION}.crate"
            with urllib.request.urlopen(url) as response:
                archive = response.read()
        if hashlib.sha256(archive).hexdigest() != HAL_SHA256:
            raise SystemExit("wgpu-hal archive checksum mismatch")
        with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as package:
            prefix = f"wgpu-hal-{HAL_VERSION}/"
            for member in package.getmembers():
                if not member.name.startswith(prefix) or not member.isfile():
                    continue
                relative = Path(member.name[len(prefix):])
                if relative.is_absolute() or ".." in relative.parts:
                    raise SystemExit("Invalid wgpu-hal archive path")
                output = destination / relative
                output.parent.mkdir(parents=True, exist_ok=True)
                output.write_bytes(package.extractfile(member).read())
    # Run from the app root so patch paths have an explicit, bounded prefix.
    args = ["git", "apply", "--directory=android/vendor/wgpu-hal"]
    path = str(ROOT / "patches/wgpu-hal-android.patch")
    if subprocess.run([*args, "--check", path], cwd=APP, capture_output=True).returncode == 0:
        run(*args, path, cwd=APP)
    else:
        run(*args, "--reverse", "--check", path, cwd=APP)

def prepare():
    prepare_hal()
    run(sys.executable, str(APP / "scripts/prepare.py"), cwd=APP)
    patch(APP / "vendor/gpui-nightshade", ROOT / "patches/gpui-nightshade-android.patch")
    patch(APP / ".build-sources/rustel-browser-engine", ROOT / "patches/rustel-android.patch")
    mobile = ROOT / "vendor/gpui-mobile"
    if not (mobile / ".git").exists():
        run("git", "clone", "https://github.com/longbridge/gpui-mobile.git", str(mobile))
        run("git", "checkout", "--detach", MOBILE_REV, cwd=mobile)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=mobile, text=True).strip()
    if revision != MOBILE_REV:
        raise SystemExit(f"Expected GPUI Mobile {MOBILE_REV}; found {revision}. Preserve local work before changing it.")
    patch(mobile, ROOT / "patches/gpui-mobile-0.3.14.patch")
    patch(APP / "vendor/gpui-nightshade/upstream/nightshade", ROOT / "patches/nightshade-android.patch")

if __name__ == "__main__":
    prepare()
