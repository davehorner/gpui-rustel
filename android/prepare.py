"""Fetch a pinned Android platform and apply only verified compatibility patches."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
APP = ROOT.parent
MOBILE_REV = "7548ebc4b24f00494af9976af8852c7163ded9ce"

def run(*args, cwd=ROOT):
    subprocess.run(args, cwd=cwd, check=True)

def patch(repo, path):
    if subprocess.run(["git", "apply", "--check", str(path)], cwd=repo, capture_output=True).returncode == 0:
        run("git", "apply", str(path), cwd=repo)
    else:
        run("git", "apply", "--reverse", "--check", str(path), cwd=repo)

def prepare():
    run(sys.executable, str(APP / "scripts/prepare.py"), cwd=APP)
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
