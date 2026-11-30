"""Initialize pinned dependencies and the maintained Rustel viewer extensions."""
from pathlib import Path
import subprocess,sys
ROOT=Path(__file__).resolve().parents[1]
android_frontend=ROOT/'android/patches/gpui-nightshade-android.patch'
renderer=ROOT/'vendor/gpui-nightshade'
if android_frontend.exists() and (renderer/'.git').exists():
    if subprocess.run(['git','apply','--reverse','--check',str(android_frontend)],cwd=renderer,capture_output=True).returncode==0:
        subprocess.run(['git','apply','--reverse',str(android_frontend)],cwd=renderer,check=True)
# The native Studio UI uses the same pinned, maintained host seam as WASM.
subprocess.run([sys.executable,str(ROOT/'wasm-audio/prepare_engine.py')],check=True)
subprocess.run(['git','submodule','update','--init','--depth','1','--','vendor/gpui-nightshade'],cwd=ROOT,check=True)
engine=ROOT/'vendor/gpui-nightshade/upstream/nightshade'
patches=[ROOT/'patches'/name for name in ['viewer-generated-scene.patch','viewer-music-extension.patch']]
# Remove the retired startup experiments from existing checkouts as well.
retired=[ROOT/'patches'/name for name in ['nightshade-deferred-browser-pipelines.patch','nightshade-web-material-fields.patch','nightshade-mobile-eager-pipelines.patch']]
# Android applies its target-specific patch after this common preparation.
android_patch=ROOT/'android/patches/nightshade-android.patch'
if android_patch.exists() and (engine/'.git').exists():
    if subprocess.run(['git','apply','--reverse','--check',str(android_patch)],cwd=engine,capture_output=True).returncode==0:
        subprocess.run(['git','apply','--reverse',str(android_patch)],cwd=engine,check=True)
# Remove only our verified patches before the renderer checks its own maintained
# integration diff; then apply them again in dependency order.
if (engine/'.git').exists():
    for patch in reversed(patches+retired):
        if subprocess.run(['git','apply','--reverse','--check',str(patch)],cwd=engine,capture_output=True).returncode==0:
            subprocess.run(['git','apply','--reverse',str(patch)],cwd=engine,check=True)
subprocess.run([sys.executable,str(ROOT/'vendor/gpui-nightshade/scripts/prepare.py')],check=True)
# This frontend patch belongs to the renderer repository, not its engine submodule.
renderer=ROOT/'vendor/gpui-nightshade'
frontend_patch=ROOT/'patches/nightshade-first-gpu-error.patch'
if subprocess.run(['git','apply','--check',str(frontend_patch)],cwd=renderer,capture_output=True).returncode==0:
    subprocess.run(['git','apply',str(frontend_patch)],cwd=renderer,check=True)
else:
    subprocess.run(['git','apply','--reverse','--check',str(frontend_patch)],cwd=renderer,check=True)

for patch in patches:
    subprocess.run(['git','apply','--check',str(patch)],cwd=engine,check=True)
    subprocess.run(['git','apply',str(patch)],cwd=engine,check=True)
