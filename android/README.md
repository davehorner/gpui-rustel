# Rustel native Android prototype (work in progress)

An isolated ARM64 Android application using native GPUI, Nightshade Vulkan and
Rustel synthesis through CPAL/AAudio. It does not embed a browser or WASM module.
Desktop and web retain their existing entry points.

The product target is the shared GPUI Rustel application: Stage, Studio and DJ.
The default APK now opens that shared UI with an in-process native score host;
core application phone validation is described below. It packages the demo
catalogue into private app storage and uses Android's clipboard for Studio.
Studio's Keyboard button opens Android text input and a native navigation keypad
with Esc, Tab, arrows and Ctrl+Enter. Its layout accounts for system bars, display
cutouts and the text keyboard. Preferences and sample caches use app-private storage.

Native score and DJ playback use a media-playback foreground service with a
media notification and Stop control. A partial wake lock keeps the audio clock
running with the screen off. Hiding the Stage releases its Vulkan renderer and
recreates it when shown again, without pausing the native audio output. Music,
Studio and DJ MCP tools keep their process-owned server while the GPU is absent.
The service is requested before score/deck preparation. GPU initialization and
native audio startup are serialized to avoid overlapping allocation peaks;
returning to Stage can therefore show its last frame while the renderer reloads.
Audio-focus loss pauses audible output; a permanent loss or unplugging headphones
stops playback. Pausing or finishing
the DJ queue releases the service and wake lock. This does not survive force-stop
or guarantee survival under Android memory pressure.

Background playback validation (2026-12-01, Moto G 5G / Android 15): native score
playback advanced with nonzero output while locked, then paused and released its
service. A fresh three-track DJ run completed both crossfades and all 20 reference
bars (37.5 seconds) while locked, in the same process. An extended six-track set
completed 62 reference bars (116.25 seconds); the native Vulkan Stage was rebuilt
during playback before another screen-off interval. Music MCP remained available
without the renderer, and queue completion released the foreground service.
These checks followed reproducible LOW_MEMORY failures in earlier builds;
foreground-service preparation, serialized startup and GPU retirement are all
needed for the validated lifecycle. Native APK build, Android renderer/MCP patch
roundtrips and the WASM library check passed.

Native Android instrument sources have a 2× amplitude trim (+6.02 dB) before
effects and mixing. Score gain relationships and master gain are retained;
the existing output limiter still handles peaks. This applies to Android's
built-in synth/sample voices, not external MIDI instruments or desktop/web audio.

Android's DJ catalogue accepts up to 64 scenes. A score can opt out of the
default 128 BPM beatmatching with `// @dj bpm=180 bars=24`; its normal `setcpm`
should specify the same tempo. Deck audio, source clocks and displayed durations
then use that tempo. The set clock and overlap length remain in reference bars
at 128 BPM, so a two-bar crossfade lasts 3.75 seconds across different tempos.

The renderer uses Nightshade's standard native GPU animation, skinning, indirect
draws, full material shaders, batching and culling. The Fox retains its imported
texture and receives scene lighting and shadows. The earlier custom unlit Fox
pass and CPU pose/palette fallbacks have been removed.

The optional `--renderer-probe` APK displays the embedded animated Fox, a floor and a Play/Pause control. The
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
`ANDROID_BUILD_TOOLS` and `ANDROID_PLATFORM` can pin installed SDK versions;
the release workflow selects `35.0.0` and `android-35` explicitly.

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

### Stage an APK release

Run **Stage native Android APK release** from the repository's Actions page.
The manual workflow builds the shared application with Rust 1.100.0, JDK 21 and
NDK 28.2.13676358, verifies the APK signature, uploads a build artifact and creates
an unpublished draft prerelease containing the APK and its SHA-256 checksum.
Each run/attempt receives its own prototype tag at the selected commit.

For in-place updates, set the optional repository Actions secret
`ANDROID_DEBUG_KEYSTORE_BASE64` to the base64 of the existing `debug.keystore`
(alias `androiddebugkey`, password `android`). For the default local build path:

```powershell
$key = (Resolve-Path 'target/android-native/debug.keystore').Path
[Convert]::ToBase64String([IO.File]::ReadAllBytes($key)) | gh secret set ANDROID_DEBUG_KEYSTORE_BASE64
```

Use the overridden `CARGO_TARGET_DIR` path if applicable. Without that secret,
each CI run generates a fresh debug key, so an existing installation signed by a
different key must be uninstalled before installing that APK. The workflow does
not publish the draft; review its attached build before publishing it manually.

The application targets Android 10/API 29 or newer (the native MIDI backend uses
AMidi) and requires Vulkan. The manifest requests no runtime permissions.
The bundled scores and synths work offline; scores that request remote samples
still need those samples to be available.

## Install and inspect

```powershell
adb install -r target/android-native/rustel-native-arm64-debug.apk
adb shell am start -W -n dev.rustel.android/.RustelActivity
adb logcat -s RustelAndroid gpui-android AndroidRuntime
```

The renderer-probe logs include the Java activity start, native entry, first completed Nightshade
GPU frame, audio readiness and first playing audio callback. Native
`startup_ms` starts at the Rust entry point; compare logcat timestamps with
`activity_onCreate` to include library loading. Audio callback timing requires
tapping Play and does not measure physical speaker latency.

## Native renderer and dependency patches

- GPUI Mobile is pinned to `7548ebc4b24f00494af9976af8852c7163ded9ce`.
  `patches/gpui-mobile-0.3.14.patch` aligns its GPUI dependencies with this app's
  snapshot and supplies the newer surface-config argument. Its optional offscreen
  rendering feature is not used by this prototype.
- QuickJS uses the existing Rustel revision with its `bindgen` feature because
  that revision does not include pregenerated ARM64 Android bindings.
- `patches/nightshade-android.patch` selects bounded texture, shadow, SDF and
  environment budgets for Android while retaining the full native material path. Desktop
  texture arrays alone reserved about 2.67 GiB and caused Android to kill the app.
  Android now reserves 32 layers per 256×256 material array (about 21.3 MiB
  for the two full-mip RGBA arrays). The browser keeps its 64-layer budget.
  It also disables the standalone viewer entry point for this embedded host and
  returns an unsupported response for desktop-only scene export.
- `patches/wgpu-hal-android.patch` fixes native Vulkan shader generation for
  Android Qualcomm devices. Preparation verifies the SHA-256 of the pinned
  wgpu-hal 29.0.4 archive before applying the patch. SPIR-V Tools normalizes
  function calls and chained buffer accesses without replacing Nightshade's
  shaders or removing material features. Other vendors and platforms keep the
  upstream backend behavior.
- The backend also retains checked buffer generation for trusted internal
  shaders on this path. On the tested Adreno 619, wgpu's unchecked indirect
  validator changed a valid `[1728, 1, 0, 0, 0]` command into
  `[0, 1, 0, 0, 0]`, hiding the Fox. The checked version preserves the command
  and still rejects an out-of-range command. Indirect validation remains enabled.
- Hi-Z SPD omits redundant generated shared-memory initialization on Android:
  its shader already writes all 4,096 slots before the first barrier.
  Mesh culling, GPU animation, palette multiplication and material shaders use
  their original sources. See [the headless GPU regression probe](gpu-probe/README.md).
- GPUI owns the activity and native surface; Nightshade renders into a bounded
  readback ring on a separate worker. The shared Stage target preserves aspect
  ratio within 230,400 pixels (the renderer probe uses 640×360), while GPUI controls
  retain device resolution. GPUI uploads the latest completed frame. This starts
  with the established readback path rather than
  introducing Android GPU texture sharing at the same time.
- The Android Rustel patch uses 512 active/pending live voice slots per output
  instead of the desktop 4,096. Default polyphony remains 128 and configurable
  polyphony remains bounded at 256; very dense pending/fading workloads have
  less headroom. It also adapts Studio's clipboard and private workspace path.

The common preparation removes the Android renderer, viewport and Studio patches
before normal desktop/web preparation; `android/prepare.py` reapplies them afterward. Avoid running
different target preparation scripts concurrently against the shared vendor tree.

## Android MCP

The debug APK enables the native Nightshade scene MCP server on
`127.0.0.1:9620` inside the phone. Forward it over USB:

```powershell
adb forward tcp:19620 tcp:9620
```

Connect an HTTP MCP client to `http://127.0.0.1:19620`. The default application
registers the shared music, Studio and DJ tools alongside the scene tools.
Read `get_music_state` for the
current session/generation before changing playback or executing a score;
Studio draft edits also require the current draft ID and revision.

The separately verified renderer-probe server exposes 51 tools: the scene tools plus `rustel_android_status` and
`rustel_android_transport` (`action: play` or `pause`). The status tool reports the
actual audio clock, foreground state and first retained error. Scene tools keep
being serviced while backgrounded, with audio silent and the clock stopped,
as long as Android keeps the app process alive. No foreground service is installed.

The manifest includes Android's normal INTERNET permission for the local TCP
server. It does not require a permission prompt. Scene export remains unsupported.
The renderer-probe transport controls its prepared loop; use the default app
for live score editing and the shared DJ/Studio tool set.

## Phone validation

Application checks on the same Moto G 5G (2024), Android 15/API 35, Adreno 619:

- Shared Stage, Studio and DJ UI launched with 72 MCP tools. Real native audio
  advanced the clock; pause and backgrounding held it fixed; resume continued it.
- Studio drafts were changed without changing playback, validated in an isolated
  native session, then executed through the acknowledged runtime bridge.
- Bundled Arpeggio and Counterpoint scores played on independent A/B sessions
  sharing one output. The 0.5 crossfader position produced equal-power gains of
  about 0.707 each, and stop was acknowledged.
- An isolated 0.1-gain sine voice measured a 0.060000002 peak with the +6 dB
  source trim, without a master-gain command.
- The native Keyboard button opened Android text input and the navigation overlay;
  the editor resized above the keyboard and touch navigation preserved the draft.
  DJ-to-standalone-Studio evaluation exposed a prefill/start race. The host now
  holds a paused device clock until the first batch publishes and remains editable
  after scheduling errors. A clean final handoff validation is still outstanding:
  a later check lost the MCP endpoint and its process-exit diagnosis was declined.
- Earlier combined runs were killed under Android memory pressure. The bounded
  render target, material arrays and pending-voice budget allowed a complete
  Stage/Studio/lifecycle/DJ run. This is prototype evidence, not a long-duration
  reliability result. Large sample banks, long DJ sets, external MIDI and advanced
  material effects still need hardware coverage.

Renderer-probe validation on a Moto G 5G (2024), Android 15/API 35, Adreno 619 Vulkan
(these checks do not establish Stage/Studio/DJ application completion):

- Signed ARM64 APK installed and launched; GPUI UI, textured/lit Fox, visible
  shadow and native audio callback all ran without a browser. Native GPU
  animation, skinning, normal indirect draws, batching and culling were enabled.
- MCP initialization, discovery of all 51 tools, status and real transport calls
  passed, including status calls while backgrounded.
- GPU readbacks matched the reference matrix product and interpolated animation
  pose. The original culling and Hi-Z shaders compiled. The internal-validator
  regression accepted valid commands and rejected the out-of-range command.
- The textured Fox mask contained 8,577 pixels. Paused captures were identical;
  playback changed 4,095 mask pixels. The audio clock stayed fixed in the
  background, builtin scene MCP calls completed there, and audio resumed on return.
  The test ended paused with no retained error or GPU validation failure.

Observed native runs reached initial GPUI layout in roughly 1–2 seconds and
audio readiness in roughly 1.5–3 seconds. The final lifecycle validation reached
GPUI layout at 1.16 seconds, audio readiness at 1.54 seconds and the first native
scene frame at 28.52 seconds from Rust entry. These are process-start observations with
uncontrolled driver/OS caches, not a controlled browser comparison.
**This prototype does not yet demonstrate a startup speedup.** It still eagerly
initializes many unused viewer pipelines. Full advanced material effects beyond
this Fox scene have not been validated on Android.


Foreground DJ stop/recovery investigation (Moto G 5G, 2026-11-30):

- Reproduced a three-track DJ set stopping at cycle 14.42: CPAL reported
  `ErrorKind::Xrun` (buffer underrun/overrun). The error callback incorrectly
  stopped the entire set even though AAudio kept the stream open. Recoverable
  xruns now log a warning and continue playback; this does not eliminate glitches.
- The same 20-bar queue completed both transitions and stopped normally at
  cycle 20.01 after the fix. This is a short reproduction test, not a soak test.
- Actual stream failures remain in snapshot `file_error` and MCP music `error`.
  A three-second foreground callback watchdog also reports stalled outputs.
  DJ Start recreates unhealthy output hosts; Android Restart runtime recreates
  the audio device/worker instead of restarting only the existing score.
- The physical Stage Restart runtime button opened a fresh `android-score-2`
  session with advancing playback and nonzero audio output after DJ stopped.
- The subsequent final-build restart-button test lost its process during early
  DJ startup. Android exit-info confirmed LOW_MEMORY, foreground importance 100,
  RSS 289 MB. This remains unresolved; the underrun fix does not address OS kills.
- After relaunch and renderer startup, the physical Stage Restart button also
  restarted the stopped DJ set: active clock cycle 0.738, output peak 0.00621.
  Playback was stopped through MCP after verification.


Native memory follow-up (same phone, 2026-11-30):

- Android now uses 1,024 audio-event slots per output instead of 8,192. Each
  compact queued event is 4,952 bytes on ARM64: two DJ decks reserve 9.67 MiB
  instead of 77.38 MiB, saving 67.70 MiB without lowering polyphony.
- Bionic's immediate free-page decay is enabled; unused pages are purged on the
  bridge worker after retiring an output. The optional Scudo large-allocation
  cache setting returned unsupported on this phone; immediate decay succeeded.
- Three 20-bar sets and two physical runtime replacements completed without an
  OS kill. End-of-set allocated native heap was 253.1, 252.4 and 251.6 MiB;
  after runtime replacements it returned to about 176.5–177.0 MiB.
- The full seven-salsa set then completed at all seven source tempos, with six
  crossfades. The process survived all memory samples. This remains finite
  hardware coverage: Android can still kill the process under external pressure.
- Bounded `files/android-memory.log` diagnostics record ring depth/refusals and
  process RSS off the audio callback, so future pressure can be distinguished
  from an audio-device failure. No renderer/material quality mode was changed.


Studio scene navigation follow-up (2026-12-01):

- Named Studio documents follow the audible DJ track by default, using the same
  crossfade visibility choice as Stage. The separate Playing/Stopped title always
  identifies the runtime track while the editor can browse another scene.
- Selecting or editing a scene pins that document and turns Follow playing off.
  The touch button turns following back on and immediately selects the audible
  scene. Following changes selection, not saved document contents.
- The scene strip's three-column overflow counters now step backward/forward.
  This fix is in the shared browser-portability patch, so it is not restricted
  to Android input handling. When remaining tabs fit, they can be selected directly.
- Phone checks observed automatic Medianoche -> Cafe y lluvia editor/title changes,
  navigated through scene 30 with the right counter, selected the final visible
  Studio tab, and returned through the left counter. An unsent Sample bank draft
  survived a set restart and a DJ track change; the draft was restored afterward,
  Follow playing returned to Cafe y lluvia, and playback was stopped through MCP.
- Android APK build and the combined browser/Android engine patch reverse/apply
  roundtrip passed (135 files restored byte-for-byte). No push was performed.


Portrait menu follow-up (2026-12-01):

- The shared Studio menu reduces title padding when the full row would clip.
  Smaller widths also abbreviate Transport/Options to Trans/Opts. Drawing,
  click targets and dropdown anchors use the same responsive layout.
- The ARM64 APK was installed and all seven menu titles, including Help, were
  visible in portrait. Tapping Help opened Keyboard reference/About inside the
  screen. Automatic rotation was restored after the portrait check.
- The combined engine patch reverse/apply roundtrip passed for 136 files.


Android Studio touch editing/keypad follow-up (2026-12-01):

- Android tap-and-drag now selects text like the existing WASM Studio. Direct
  claimed touch gestures deliver down/drag/up to the real Studio mouse handler.
  WASM sources and behavior were left unchanged in this follow-up.
- Navigation keys use equal 52-by-48 logical-pixel cells: Up/Down share the same
  column and Ctrl+Enter spans the grid. The panel has no fill and ghost keys have
  transparent backgrounds with faint borders, keeping the source visible.
- The keypad sits above the actual footer/meter boundary, including the partial
  terminal row. The geometry accessor is Android-only in rustel-android.patch.
- Held arrows act immediately, repeat after 350 ms and then every 75 ms. GPUI's
  normal synthesized touch click happens after release, so native touch starts
  are claimed directly. Release, cancellation, hiding Studio/keypad and Android
  backgrounding cancel repeat. Other keys retain single activation behavior.
- Phone verification passed: larger key bounds, aligned centers, all keys above
  the meter, drag selection, exactly one movement for a tap, all four held arrows,
  release outside, and background/return cancellation. A Right hold moved 12 bytes
  and Left 13; the score remained unchanged. Automatic rotation was restored.
- Read-only Studio MCP state includes selection and rendered navigation/editor
  geometry for reliable inspection without hardcoded screen coordinates.
- ARM64 APK build, whitespace checks and the combined engine-patch reverse/apply
  roundtrip passed. Installed on the connected phone; no push was performed.
