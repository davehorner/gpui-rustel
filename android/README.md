# Rustel native Android prototype (work in progress)

An isolated ARM64 Android application using native GPUI, Nightshade Vulkan and
Rustel synthesis through CPAL/AAudio. It does not embed a browser or WASM module.
The desktop and web application manifests and entry points are unchanged.

This checkpoint preserves hardware diagnostics and temporary rendering workarounds.
The goal remains the standard native Nightshade rendering path; the custom unlit
Fox pass and CPU fallbacks are diagnostic experiments, not the finished prototype.

The prototype displays the embedded animated Fox, a floor and a Play/Pause control. The
real Rustel runtime evaluates `note("c4 e4 g4 c5").s("sine").gain(0.18)` and
renders a four-second stereo buffer, which the native audio callback loops.
The callback's frame clock drives animation. Playback and animation stop while
the activity is in the background and continue on return. This is an audio and
rendering prototype, not yet the complete score editor, live scheduler or DJ UI.

## Build on Windows

Requires Rust with `aarch64-linux-android`, Android SDK/build tools and NDK r28,
JDK 21, Python, Git, and LLVM's `libclang.dll` for QuickJS bindings. Defaults use
the SDK under `%LOCALAPPDATA%/Android/Sdk` and JDK under
`C:/Program Files/Java/jdk-21`; override `ANDROID_HOME`, `ANDROID_NDK_HOME`,
`JAVA_HOME` and `LIBCLANG_PATH` as needed.

```powershell
rustup target add aarch64-linux-android
python android/build.py --check
python android/build.py
```

`build.py` prepares pinned dependencies, builds the native library, compiles the
small Java activity and packages/signs the APK directly with SDK tools. Gradle
and cargo-ndk are not required. The default output is
`target/android-native/rustel-native-arm64-debug.apk`; `CARGO_TARGET_DIR` overrides
the output directory. The debug keystore is generated locally in that directory
and is never committed. APKs from different debug keys cannot update each other.

The prototype targets Android 8/API 26 or newer and requires Vulkan. The manifest
requests no runtime permissions. The Fox and score are embedded and work offline.

## Install and inspect

```powershell
adb install -r target/android-native/rustel-native-arm64-debug.apk
adb shell am start -W -n dev.rustel.android/.RustelActivity
adb logcat -s RustelAndroid gpui-android AndroidRuntime
```

Logs include the Java activity start, native entry, first completed Nightshade
GPU frame, audio readiness and first playing audio callback. Native
`startup_ms` starts at the Rust entry point; compare logcat timestamps with
`activity_onCreate` to include library loading. Audio callback timing requires
tapping Play and does not measure physical speaker latency.

## Maintained compatibility changes

- GPUI Mobile is pinned to `7548ebc4b24f00494af9976af8852c7163ded9ce`.
  `patches/gpui-mobile-0.3.14.patch` aligns its GPUI dependencies with this app's
  snapshot and supplies the newer surface-config argument. Its optional offscreen
  rendering feature is not used by this prototype.
- QuickJS uses the existing Rustel revision with its `bindgen` feature because
  that revision does not include pregenerated ARM64 Android bindings.
- `patches/nightshade-android.patch` selects compact materials for native Android
  and the bounded browser texture, shadow, SDF and environment budgets. Desktop
  texture arrays alone reserved about 2.67 GiB and caused Android to kill the app.
  It also disables the standalone viewer entry point for this embedded host and
  returns an unsupported response for desktop-only scene export.
- On the tested Adreno 619, native compilation crashed in Mesh Culling and Hi-Z
  SPD. Direct culling storage-field loads and omission of SPD's redundant shared
  memory initialization passed those compilation points. The GPU animation
  pipeline still crashed, so Android uses CPU pose evaluation and palette products.
  A GPU readback verified corrupted compute-produced matrices and correct
  CPU-produced matrices. Other platforms retain their existing GPU path.
- The application-owned `fox_draw` pass renders the single unlit Fox using GPU
  weighted vertex blending and explicit vector-column loads. It reads Nightshade's
  imported geometry, evaluated joints, camera and material color. This is a
  compatibility prototype; it does not establish general Android PBR, transparency,
  shadow or postprocessing correctness. The original skinned material path did
  not produce visible Fox geometry on this phone.
- GPUI owns the activity and native surface; Nightshade renders into a bounded
  640×360 readback ring on a separate worker. GPUI uploads the latest completed
  frame. This deliberately starts with the established readback path rather than
  introducing Android GPU texture sharing at the same time.

The common `scripts/prepare.py` removes the Android engine patch before normal
desktop/web preparation; `android/prepare.py` reapplies it afterward. Avoid running
different target preparation scripts concurrently against the shared vendor tree.

## Android MCP

The debug APK enables the native Nightshade scene MCP server on
`127.0.0.1:9620` inside the phone. Forward it over USB:

```powershell
adb forward tcp:19620 tcp:9620
```

Connect an HTTP MCP client to `http://127.0.0.1:19620`. The verified server exposes
51 tools: the scene tools plus `rustel_android_status` and
`rustel_android_transport` (`action: play` or `pause`). The status tool reports the
actual audio clock, foreground state and first retained error. Scene tools keep
being serviced while backgrounded, with audio silent and the clock stopped,
as long as Android keeps the app process alive. No foreground service is installed.

The manifest includes Android's normal INTERNET permission for the local TCP
server. It does not require a permission prompt. Scene export remains unsupported.
The prototype transport controls its prepared loop; it does not expose live score
editing or the desktop DJ/Studio tool set.

## Phone validation

Verified on a Moto G 5G (2024), Android 15/API 35, Adreno 619 Vulkan:

- Signed ARM64 APK installed and launched; GPUI UI, visible Fox and native audio
  callback all ran without a browser.
- MCP initialization, discovery of all 51 tools, status and real transport calls
  passed, including status calls while backgrounded.
- Two paused Fox masks were identical; playing changed 7,130 mask pixels in the
  captured pair. Audio time stayed identical across background samples and
  advanced after returning to the app. The test ended paused.

Observed prototype runs reached initial GPUI layout in roughly 1–2 seconds and
audio readiness in roughly 2–3 seconds. First scene frames took roughly 11–15
seconds. These are process-start observations with uncontrolled driver/OS caches,
not a controlled browser comparison. **This prototype does not yet demonstrate a
startup speedup.** It still initializes many unused viewer pipelines, and its
modest compiler optimization favors development iteration over release performance.
