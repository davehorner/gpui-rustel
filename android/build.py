"""Build an ARM64 native debug APK with the installed Android SDK/NDK; no Gradle required."""
from pathlib import Path
import argparse
import os
import re
import subprocess
import zipfile
import prepare

ROOT = Path(__file__).resolve().parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT.parent / "target/android-native")).resolve()

def run(*args, env=None):
    subprocess.run([str(a) for a in args], cwd=ROOT, env=env, check=True)

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--skip-prepare", action="store_true")
    parser.add_argument("--gpu-probe", action="store_true")
    parser.add_argument("--renderer-probe", action="store_true")
    args = parser.parse_args()
    if not args.skip_prepare:
        prepare.prepare()
    sdk = Path(os.environ.get("ANDROID_HOME", Path(os.environ["LOCALAPPDATA"]) / "Android/Sdk"))
    version = lambda path: tuple(int(part) for part in re.findall(r"\d+", path.name))
    ndk = Path(os.environ.get("ANDROID_NDK_HOME", max((sdk / "ndk").iterdir(), key=version)))
    tools = (sdk / "build-tools" / os.environ["ANDROID_BUILD_TOOLS"]
             if os.environ.get("ANDROID_BUILD_TOOLS") else max((sdk / "build-tools").iterdir(), key=version))
    platform_dir = (sdk / "platforms" / os.environ["ANDROID_PLATFORM"]
                    if os.environ.get("ANDROID_PLATFORM") else max((sdk / "platforms").iterdir(), key=version))
    platform = platform_dir / "android.jar"
    java = Path(os.environ.get("JAVA_HOME", "C:/Program Files/Java/jdk-21")) / "bin"
    llvm = ndk / "toolchains/llvm/prebuilt/windows-x86_64"
    env = os.environ.copy()
    env.update({
        "CARGO_TARGET_DIR": str(TARGET),
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER": str(llvm / "bin/aarch64-linux-android29-clang.cmd"),
        "CC_aarch64_linux_android": str(llvm / "bin/aarch64-linux-android29-clang.cmd"),
        "CXX_aarch64_linux_android": str(llvm / "bin/aarch64-linux-android29-clang++.cmd"),
        "AR_aarch64_linux_android": str(llvm / "bin/llvm-ar.exe"),
        "LIBCLANG_PATH": env.get("LIBCLANG_PATH", "C:/Program Files/LLVM/bin"),
        "BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android": f'--sysroot="{llvm / "sysroot"}" --target=aarch64-linux-android29',
        "JAVA_HOME": str(java.parent),
    })
    manifest = ROOT / "gpu-probe/Cargo.toml" if args.gpu_probe else ROOT / "Cargo.toml"
    features = ["--features", "renderer-probe"] if args.renderer_probe and not args.gpu_probe else []
    run("cargo", "check" if args.check else "build", "--manifest-path", manifest,
        "--locked", "--target", "aarch64-linux-android", "--profile", "dev" if args.check else "prototype", *features, env=env)
    if args.check:
        return
    if args.gpu_probe:
        print(f"Built {TARGET / 'aarch64-linux-android/prototype/rustel-gpu-probe'}")
        return
    package = TARGET / "package"
    classes = package / "classes"
    dex = package / "dex"
    classes.mkdir(parents=True, exist_ok=True)
    dex.mkdir(parents=True, exist_ok=True)
    mobile_java = ROOT / "vendor/gpui-mobile/example/android/gradle/app/src/main/java/dev/gpui/mobile"
    sources = list((ROOT / "java").rglob("*.java")) + [mobile_java / "GpuiInputActivity.java", mobile_java / "GpuiClipboard.java"]
    run(java / "javac.exe", "-encoding", "UTF-8", "-source", "8", "-target", "8", "-classpath", platform, "-d", classes, *sources)
    run(java / "jar.exe", "cf", package / "activity.jar", "-C", classes, ".")
    run(tools / "d8.bat", "--min-api", "29", "--lib", platform, "--output", dex, package / "activity.jar", env=env)
    unsigned = package / "unsigned.apk"
    run(tools / "aapt2.exe", "link", "-o", unsigned, "-I", platform,
        "--manifest", ROOT / "AndroidManifest.xml")
    library = TARGET / "aarch64-linux-android/prototype/libgpui_rustel_android.so"
    with zipfile.ZipFile(unsigned, "a", compression=zipfile.ZIP_DEFLATED) as apk:
        apk.write(dex / "classes.dex", "classes.dex")
        apk.write(library, "lib/arm64-v8a/" + library.name)
        # Nightshade's mesh/texture codecs use the NDK C++ runtime.
        cpp = llvm / "sysroot/usr/lib/aarch64-linux-android/libc++_shared.so"
        apk.write(cpp, "lib/arm64-v8a/libc++_shared.so")
    aligned = package / "aligned.apk"
    run(tools / "zipalign.exe", "-f", "-P", "16", "4", unsigned, aligned)
    key = TARGET / "debug.keystore"
    if not key.exists():
        run(java / "keytool.exe", "-genkeypair", "-keystore", key, "-storepass", "android",
            "-keypass", "android", "-alias", "androiddebugkey", "-dname", "CN=Rustel Android Debug",
            "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000")
    result = TARGET / ("rustel-renderer-probe-arm64-debug.apk" if args.renderer_probe else "rustel-native-arm64-debug.apk")
    run(tools / "apksigner.bat", "sign", "--ks", key, "--ks-pass", "pass:android",
        "--key-pass", "pass:android", "--out", result, aligned, env=env)
    run(tools / "apksigner.bat", "verify", "--verbose", result, env=env)
    print(f"Built {result} ({result.stat().st_size / 1024**2:.1f} MiB)")

if __name__ == "__main__":
    main()
