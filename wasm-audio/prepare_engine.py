"""Prepare a pinned, isolated Rustel checkout with the browser portability patch."""
from pathlib import Path
import subprocess
import os
import tempfile
HERE=Path(__file__).resolve().parent
ROOT=HERE.parent
REVISION="79fd1fb3fd64c0a637f475ad24de675fd5b2ac59"
CHECKOUT=ROOT/".build-sources/rustel-browser-engine"
def engine_diff(checkout, *, env=None, cached=False):
    # Compare canonical Git patches rather than platform-dependent diff output.
    # Windows checkouts may contain CRLF even when the pinned blobs use LF.
    return subprocess.check_output([
        "git","-c","core.autocrlf=true","-c","core.safecrlf=false","-C",str(checkout),"diff",
        "--no-ext-diff","--no-textconv","--full-index","--no-color",
        "--src-prefix=a/","--dst-prefix=b/","--unified=3",
        "--diff-algorithm=myers","--no-renames",*(["--cached"] if cached else []),"--","crates",
    ], env=env)

def expected_diff(checkout, patch):
    # Patch text can omit index headers or use separate hunks for the same file.
    # Compare Git's canonical result, not the patch author's formatting. An
    # isolated index preserves the real index/worktree and still rejects extras.
    with tempfile.TemporaryDirectory(prefix="rustel-expected-index-") as temporary:
        env=dict(os.environ, GIT_INDEX_FILE=str(Path(temporary)/"index"))
        subprocess.run(["git","-C",str(checkout),"read-tree","HEAD"],env=env,check=True)
        subprocess.run(["git","-C",str(checkout),"apply","--cached","-"],
                       input=patch.read_bytes().replace(b"\r\n",b"\n"),env=env,check=True)
        return engine_diff(checkout,env=env,cached=True)

def prepare():
    if not (CHECKOUT/".git").exists():
        if CHECKOUT.exists() and any(CHECKOUT.iterdir()):
            raise SystemExit(f"Engine source lacks its own Git metadata: {CHECKOUT}")
        CHECKOUT.parent.mkdir(parents=True,exist_ok=True)
        local=ROOT/"target/rustel-upstream"
        origin=str(local) if (local/".git").is_dir() else "https://github.com/tzfm/rustel.git"
        subprocess.run(["git","clone","--no-checkout",origin,str(CHECKOUT)],check=True)
        subprocess.run(["git","-C",str(CHECKOUT),"checkout","--detach",REVISION],check=True)
    top=Path(subprocess.check_output(["git","-C",str(CHECKOUT),"rev-parse","--show-toplevel"],text=True).strip()).resolve()
    if top!=CHECKOUT.resolve():raise SystemExit(f"Unexpected engine repository root: {top}")
    head=subprocess.check_output(["git","-C",str(CHECKOUT),"rev-parse","HEAD"],text=True).strip()
    if head!=REVISION:raise SystemExit(f"Unexpected browser engine revision: {head}")
    android_patch=ROOT/"android/patches/rustel-android.patch"
    if android_patch.exists() and subprocess.run(["git","apply","--reverse","--check",str(android_patch)],cwd=CHECKOUT,capture_output=True).returncode==0:
        subprocess.run(["git","apply","--reverse",str(android_patch)],cwd=CHECKOUT,check=True)
    patch=HERE/"patches/browser-portability.patch"
    changes=engine_diff(CHECKOUT)
    if not changes:subprocess.run(["git","-C",str(CHECKOUT),"apply",str(patch)],check=True)
    elif changes.replace(b"\r\n",b"\n")!=expected_diff(CHECKOUT,patch).replace(b"\r\n",b"\n"):
        raise SystemExit(f"Unrecognized local edits in {CHECKOUT}; inspect them before building")
    return CHECKOUT
if __name__=="__main__":print(prepare())
