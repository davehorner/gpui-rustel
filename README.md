# GPUI Rustel

A music-first GPUI application with shared native and WebGPU Nightshade 3D and a self-contained browser WASM audio host. The renderer integration lives in [gpui-nightshade](https://github.com/davehorner/gpui-nightshade), pinned here as a submodule. No sibling bespoke_rustel checkout is required to build.

## License

GPUI Rustel's original application and integration code is licensed under the
[GNU Affero General Public License, version 3 or later](LICENSE)
(`AGPL-3.0-or-later`), matching Rustel. This includes the desktop, Android and
browser hosts, Studio adapter, music-link integration and project build scripts.
Existing third-party code, assets and vendored components retain their own
licenses and copyright notices; this project license does not replace them.
In particular, gpui-nightshade remains under its upstream MIT/Apache licenses.

## Browser

```powershell
python scripts/prepare.py
rustup toolchain install 1.100.0 --target wasm32-unknown-unknown
rustup toolchain install nightly-2026-10-31 --target wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked --root target/wasm-tools
python web/build.py
python web/serve.py
```

Open http://127.0.0.1:18766/. **Bachata bruma de canela.strudel** loads by default and starts automatically when browser audio permissions allow; otherwise, click **Play** to enable it. It is also the default for new and reset Studio workspaces; saved drafts and explicit demo links take precedence. The dropdown includes the same JavaScript `.strudel` sources as the native app: Arpeggio, Counterpoint, Many lanes, Bachata, Sample bank and Custom samples. QuickJS, scheduling and actual Rustel DSP run in WASM, with sample-bank fetching, browser decoding and General MIDI soundfont zones. No native engine process is required. See [audio architecture, limitations and tests](wasm-audio/README.md).

Both targets use the same Nightshade stage: named-part colors, time/cycle and pitch/MIDI axes, lane labels, and an embedded skinned Fox for every visible lane. Each fox uses its const color; its Run clip and box-to-box jump arc follow the music clock and freeze on pause. Camera controls are hidden by default; **Show camera** reveals the left panel with Fit/Top/Front/Side views, rotation, pan, deep zoom, Fox focus and 35/65/100% fox opacity. **Fullscreen** toggles the viewer window. Stage labels keep a stable projected size as the camera zooms. Mouse-wheel zoom supports the same extended range. On mobile, one-finger drag zooms, two-finger drag pans, pinching zooms toward the point between the fingers, twisting two fingers rotates around the scene, and three-finger drag adjusts yaw and pitch. The browser uses WebGPU with asynchronous readback; Windows native presentation defaults to readback so Studio and stage can switch without Vulkan/D3D11 shared fences. Const declarations and references use stable name colors, with note identities recovered from exact runtime source contexts when the producer does not supply them. `?mini=1` starts with the earlier mini-notation synth demos. `?hub=wss%3A%2F%2FYOUR_SERVER` connects a native producer instead; HTTPS pages require a secure WebSocket.

## Rustel Studio

Desktop Studio also has revision-checked MCP tools to read/edit its actual draft, validate without playback, and execute through the existing runtime. See [Native Studio draft tools](docs/music-mcp.md#native-studio-drafts) for schemas and an example.

**DJ** plays a scene set in Rustel Studio. Select scenes to edit without changing playback; explicitly launch one to crossfade into it. Independent Rustel sessions share one audio output, with a live editable queue and automatic handoffs. [DJ controls and MCP tools](docs/dj-mode.md).

On desktop, **Studio** opens the real Rustel Ratatui editor inside the GPUI window. GPUI paints its colored cells and handles keyboard, pointer, clipboard and text composition. It starts with the current running score; **Play / Evaluate** (or F5) sends the draft to the existing owned Rustel runtime and waits for its acknowledgement. **Stop** (or F8) controls that same session. Note events and master/per-visual audio analysis drive Studio's piano rolls, scopes and spectra. **Back to stage** keeps the Studio draft and returns to the 3D view. External score changes follow into a clean Studio editor; an unsent draft is preserved.

This native pane starts no browser, WASM audio host, Studio engine worker or additional audio device. It reuses the existing runtime process, including that runtime's current behavior of restarting its owned child when installing an edited score. The Studio master fader and mute control the existing runtime output, including boost up to +64 dB; changes are generation-checked and acknowledged without re-evaluating the score. Native plugin/device configuration, recording, orbit mixer/slider changes and mini-only evaluation are not exposed through the current bridge; unsupported host requests report that limitation. Studio's scene scratch files are private temporary files; the original running score file is preserved.

All `.strudel` scores in `demos/`, including the Bachata, Salsa and spoken-count practice arrangements, ship in the shared WASM catalogue. Desktop GPUI discovers that folder automatically. Single-instrument lanes stay unexpanded by default, giving each part one named, color-matched fox dancer; mixed lanes still expand into named parts. `Bachata ocho luceros.strudel` demonstrates eight independently animated instrument characters.

Open the same site with `?studio` to run upstream Rustel Studio entirely in the browser. Its real Ratatui editor and menus render through a WASM cell backend, with browser audio, inline scope/piano roll/spectrum, local drafts and scenes, file import/download, a mobile keyboard button and fullscreen. This route does not require WebGPU or a server. Native plugins, device APIs and filesystem workers still need browser-specific adapters. See [the Studio port, build and tests](wasm-studio/README.md).

Studio supports colored fox tracks in both 2D and the actual 3D stage:

```javascript
$: note("c3 e3 g3").s("sine")._foxy() // this pattern, light 2D
_all_foxy()                           // every part, light 2D
// Use either call with {mode: "3d"} for the real Nightshade stage:
// _all_foxy({mode: "3d"})
```

The 2D foxes run across stationary thin note bars with animated legs, then jump to the next note. Rests become gaps to jump across; chords land on the highest note. They keep a fixed facing direction and share the stage's const-name colors. `{cycles: 8}` changes the visible time window; `{height: 48}` reserves more rows for a large arrangement.

Every visible `{mode: "3d"}` widget has an independent camera and output image. Studio queues those views through one shared Nightshade scene and device, resizing its render targets for each widget, instead of creating a renderer per widget. This works for both `_all_foxy()` and tagged `_foxy()` views on desktop and in the browser. Each image fills its widget at the widget’s own aspect ratio and display pixel density, including after resizing or changing monitors. There is one frame in flight; targets are reused at the same size and replaced only after a frame completes. Extremely large requests are scaled proportionally to a four-megapixel, 4,096-pixel-per-side budget. Drag to orbit, Shift/right-drag to pan, wheel/pinch to zoom, and double-click to reset that camera. Browser touch also supports two-finger pan/pinch/twist and three-finger orbit. Offscreen views stop rendering and release their output images; their camera positions survive scrolling. The common frame budget is shared, so per-view refresh rate decreases as more views are visible.

The editor accepts up to 1,024 layout widgets. Global `_all_foxy()` views consume no audio-visualizer slots; per-pattern painters retain the engine's 64-slot limit. Choose **Foxy Studio.strudel** to compare per-pattern 2D tracks, an all-parts 2D view, and two independently controlled all-parts 3D views. No additional audio runtime is started. Native `_foxy` scores need the maintained runtime built with `python upstream-adapter/build_runtime.py`; an older clean upstream executable will not recognize these methods.

Link directly to a Studio demo with `?studio&demo=Foxy%20Studio.strudel`. Demo names may omit `.strudel` and are matched without case sensitivity; `?sudio` is accepted as an alias. The link opens the verified catalogue score without autoplay and preserves existing drafts. Reopening the same score reuses an unchanged scene. Loading a demo also updates the address bar so its link can be copied.

The WASM viewer also has a **Code & Console** panel. Edit the current score and press **Run** (Ctrl/Command+Enter) to evaluate it in Rustel's worker, or **Stop** to pause playback. The panel keeps a local draft and shows sample loading, evaluation errors and Rustel logs. Use `console.log('message')` for literal text; double-quoted strings follow Strudel's mini-notation rules. **Load current score** replaces the draft after confirmation. Messages are capped at 200 entries.

The GPUI viewer’s **Commands** button opens a searchable palette, also available with **Ctrl+Shift+P** (**Command+Shift+P** on macOS). Search transport actions, demos, views, camera controls, fullscreen and desktop editor commands. Unavailable actions are disabled, and availability is checked again before execution. Runtime status appears in the footer.

## Native

```powershell
python scripts/prepare.py
cargo run --release --locked -- --hub=127.0.0.1:9612
# Or let GPUI own an upstream Rustel CLI process:
python upstream-adapter/build_runtime.py
cargo run --release --locked -- --rustel=FULL/PATH/TO/rustel.exe --score=FULL/PATH/TO/demos/Counterpoint.strudel
```

Hub mode receives the compatible music-link protocol used by [bespoke_rustel](https://github.com/davehorner/bespoke_rustel). Executable hosting starts the upstream CLI, reads NDJSON and sends acknowledged controls, with child cleanup at app shutdown. Embedded hosting links the same native Session/CPAL host used on Android directly into GPUI, with no Rustel executable. Use `--silent` for validation without an audio device in either hosting mode. Windows native presentation defaults to readback. This adds a CPU image copy but avoids shared-fence device loss when switching between Studio and the stage. Use --presentation=auto or --presentation=vulkan-shared only to opt into shared-texture testing. See [the adapter notes](upstream-adapter/README.md).

Desktop hosting and music-link can be selected independently:

```powershell
# Native library host; starts stopped until Play or a remote Play command.
cargo run --release --locked -- --embedded --score=demos/Counterpoint.strudel

# The desktop itself is the hub: TCP 9612, WebSocket 9613, Bespoke HTTP 9614.
cargo run --release --locked -- --embedded --score=demos/Counterpoint.strudel --serve-hub

# An alternate base port uses that port and the following two ports.
cargo run --release --locked -- --embedded --score=demos/Counterpoint.strudel --serve-hub=127.0.0.1:19612

# Publish that host to an existing music-hub, accepting remote controls too.
cargo run --release --locked -- --embedded --score=demos/Counterpoint.strudel --publish-hub=127.0.0.1:9612

# Keep executable hosting, with the same optional hub publication.
cargo run --release --locked -- --rustel=FULL/PATH/TO/rustel.exe --score=demos/Counterpoint.strudel --publish-hub=127.0.0.1:9612

# A separate viewer/controller subscribes to the hub without owning audio.
cargo run --release --locked -- --hub=127.0.0.1:9612 --agent-port=9621
```

`--embedded` and `--rustel` are mutually exclusive. `--hub` selects the remote
client; `--publish-hub` exports a locally owned runtime to an existing hub.
`--serve-hub` makes this desktop process the hub, with native TCP, browser
WebSocket and Bespoke HTTP endpoints. Its listeners shut down with the app;
it starts no external hub process. Omit hub options for standalone owned playback.
Publication reconnects independently of local playback, publishes
snapshots/capabilities and scope/spectrum frames, and routes commands through
session/generation validation with correlated acknowledgements. It does not
enable PCM lane streaming into Bespoke. Network I/O runs outside the synthesis
and real-time audio callbacks. Score replacement and native DJ plans remain
host-only Studio/MCP operations; their resulting state is published to viewers.
Desktop embedded Studio evaluation keeps edits
in the running session without rewriting the opened score; runtime restart
retains that session source. Android retains its private session-file persistence.

## Desktop scene MCP

The 3D stage's **Timeline** menu offers **Whole session**, **Live follow**, **Last 8 cycles**, and **Last 32 cycles**. Whole session is the default: it shows the music played since this viewer connected, with a moving playhead. The recording continues while Studio is open, and score changes/restarts append another segment. Live follow restores the original scrolling playback window; recent views show a rolling slice of the recorded session. Switching views preserves the recording. Session history is in memory; closing/disconnecting the session clears it. Long performances combine older notes into visual envelopes and reduce detail to fit the draw budget, retaining the full recorded time span rather than trimming it to recent cycles.

The source sidebar always shows the complete highlighted score in compact monospace text, with colored lane labels above it. Clicking a single named instrument selects and reveals its underlying const definition; other lanes select their emitting statement. In **Commands**, choose **Lane labels: go to highlighted source** or **Lane labels: go to Studio** to set the destination. Navigation never evaluates the score or overwrites an unsent Studio draft. The browser opens the running source in a separate/reused Studio scene, retaining other drafts.

Desktop Rustel enables the same Nightshade viewer MCP endpoint on **http://127.0.0.1:9620**. Use `--agent-port=PORT` to change it or `--no-agent` to disable it. It binds to loopback only. `tools/list` gives the authoritative scene-tool catalogue; the endpoint uses the viewer's existing POST JSON-RPC transport, not a new Rustel server or a full modern Streamable HTTP transport.

```powershell
Invoke-RestMethod http://127.0.0.1:9620 -Method Post -ContentType application/json -Body '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}'
```

Run `python scripts/check_mcp.py` with desktop Rustel open to verify initialization, tool discovery, procedural scene discovery and a live transform query.

Scene queries and edits operate on the actual music-stage world. Procedural entities are added to the viewer catalogue and their rows refresh twice per second. Rustel regenerates note bars, fox transforms and the music camera, so edits to those generated values can be overwritten on subsequent updates. Viewer animation tools affect scene animation. The separate `*_music_*` tools below control the real music runtime. The WASM/static Pages app does not run a native HTTP MCP server. Port-binding failures remain viewer notices; the startup line reports the requested address, not confirmation that binding succeeded.

## Music MCP and desktop editor

See the [Music MCP guide](docs/music-mcp.md) for connection instructions, every tool and argument, Python/PowerShell examples, backend support, acknowledgement boundaries and troubleshooting.

The same desktop endpoint advertises `get_music_state`, `get_music_score`, `get_music_messages`, `set_music_transport`, `set_music_tempo`, `set_music_lane_transpose`, `set_music_lane_solo`, `select_music_demo`, and `execute_music_score`.

Read state first. Mutations require its exact `session` and `generation`; stale generations, invalid arguments and unsupported pause/seek requests fail before enqueueing. A successful mutation waits for its own runtime acknowledgement (or, for score loads, the new score snapshot). This confirms runtime control handling, not audible output or GPU presentation. An acknowledgement timeout reports an unknown outcome: query state before retrying. Hosted native Play restarts the owned process; pause/seek remain unavailable on that backend. Hub connections use the capabilities their producer advertises. Arbitrary source execution requires an owned runtime.

The owned runtime watches its demos folder through OS filesystem notifications, so added, changed, renamed and removed `.strudel` files refresh the dropdown without periodic directory scans or a restart. An editor score that matches a saved demo (allowing Windows CRLF versus LF line endings) resolves that demo’s name before launching; startup snapshots carry that name rather than a temporary Editor selection. `python scripts/check_demo_identity.py` checks this through real MCP execution. Catalogue updates preserve the running generation and playback. `python scripts/check_demo_watch.py` verifies live add/rename/remove events without restarting playback.

Desktop **Code & Console** opens a native GPUI multiline editor and the latest 200 runtime messages (newest first). **Run** or **Ctrl+Enter** validates and executes a private sibling `.js` score file, preserving the original and relative asset base directory. Invalid edits leave the previous score playing. Validation has an eight-second deadline; loading a valid edit restarts the owned runtime. The temporary files are removed at normal shutdown. The editor automatically follows new running source from MCP, demo changes and successful Run actions. Playback ticks leave the buffer and cursor alone. If a running-source change replaces unsaved text, **Restore previous draft** recovers the previous buffer. **Load current score** replaces the editor buffer; **Stop** stops playback. Editing is kept in memory while the window is open; use the original source files for permanent saving. This does not add a desktop editor to external hub producers.

`python scripts/check_music_mcp.py` exercises real transport acknowledgements, stale/unsupported controls, score execution, error recovery and messages, then restores the initial demo. Run it against an owned desktop runtime.

## Publishing

`Publish WASM to GitHub Pages` builds the GPUI application and JavaScript-enabled Rustel engine from pinned source and deploys on pushes to main/master or manual dispatch. Project-relative asset URLs work under `/gpui-rustel/`. The single-threaded browser app starts directly over HTTPS without waiting for an isolation service worker. Remote samples require CORS. WebAudio autoplays when the browser permits; otherwise Play unlocks it.

Expected GitHub Pages entry: https://davehorner.github.io/gpui-rustel/ (redirects to the account's custom Pages domain when configured).

## Tests

```powershell
cargo test --locked
# Optional real GPU scene, skinning and pause check (Vulkan required):
cargo test --lib stage::gpu_tests -- --ignored --nocapture
python wasm-audio/build.py --target nodejs --out target/rustel-browser-audio-test
node wasm-audio/test-javascript.cjs
node wasm-audio/test-wasm.cjs
```

Open `/audio-validation.html` for the shipped host/worker/worklet browser integration check. Its master device gain is muted while validating played PCM before gain. Native plugin, MIDI hardware, Csound and filesystem integrations are not available in the browser host.

## Source and licenses

GPUI integration is MIT OR Apache-2.0. Rustel engine and `wasm-audio` are AGPL-3.0-or-later, with source pin, patches, build scripts and license supplied in the downloadable web bundle. QuickJS and WASM libc notices are included. Music protocol and broker dependency attribution is recorded in [vendor/README.md](vendor/README.md).

The embedded Fox asset and its animation/conversion credits are listed in [assets/README.md](assets/README.md).

### Android and constrained GPUs

Phones use an aspect-preserving Nightshade render budget of 960x640 at up to
25 frames/second with two readback slots. Every lane keeps its animated fox.
`?safe=1` selects 640x480 at up to 15 frames/second on any device. Slow GPU
readback applies backpressure instead of accumulating render submissions.
Matching audio device rates reuse the initially prepared score and sample banks.
JavaScript and viewer WASM ship together under a content-versioned directory;
startup panics preserve the original Rust message in the visible error panel.

The browser material texture arrays are bounded to 256-pixel layers and 64 layers
per color space (about 43 MiB total with mipmaps), replacing the desktop-sized
2.7 GiB reservation. Native material texture sizing is unchanged.

For startup failures, open `?diagnostics=1` and use **Copy diagnostics** before
starting the app. It pauses before GPU calls or loading either WASM engine.
`diagnostics.html` reads the saved startup stage without GPU calls.
`gpu-check.html` explicitly tests copy/readback, indirect drawing and simultaneous
GPU devices without a scene, GPUI, WASM or audio. Reports are copied manually.
On narrow screens the stage uses the full width; **Show code** opens the source
panel below it. A desktop test at phone dimensions does not validate a phone GPU.

The browser renderer uses an 8 MiB SDF atlas (desktop: 343 MiB), smaller lookup
buffers and reduced environment-lighting filter budgets. Initial rendering
completion is checked before copying the first frame to isolate device losses.

Mobile browsers use the renderer's compact material profile, preserving the
animated per-lane foxes, const tints and alpha while avoiding the full advanced
PBR fragment shader. Desktop/native retain full shading. Browser overrides are
`?materials=compact` and `?materials=full`; `?safe=1` also selects compact materials
unless full is explicitly requested. See the renderer README for profile limits.

`mesh-check.html` reproduces the captured compact opaque mesh pipeline without
WASM/audio and compares actual vertex/fragment stages, target state and sampler
variants using small zero-filled resources. It preserves per-case GPU errors.

The browser mesh path reconstructs affine UVs and transparency depth from
perspective varyings to work around the reproduced Adreno pipeline failure.
`interpolation-check.html` checks equivalence against hardware-linear interpolation.

Studio 3D Foxy cameras require a click or tap to select the view before dragging or zooming. Clicking elsewhere or using a menu releases camera focus. Unselected wheel/touch drags scroll the editor. Menus and logs cover only their overlapping area; the rest of each 3D view stays visible, using the shared renderer.

The web Stage and Studio now include the scene DJ queue: choose **DJ**, start a set, and select a song to edit its Studio scene without stopping playback. Studio, Stage, and the shared Foxy renderer stay in one document with direct calls; switching surfaces preserves the browser audio output and editor drafts. Ordinary Apply remains direct playback outside a DJ set. See [DJ mode](docs/dj-mode.md).

### Transport tempo and meter

The Stage transport provides a BPM slider (commit on release), a BPM preset
selector, beats per bar, and beat-unit selectors. Changes rewrite real
`setcpm`/`setcps` calls and BPM/meter comments, with a `// @tempo` marker to
retain the selected meter. Known arrangement duration estimates update too.
The owned desktop host saves its active score file and a matching demo when
Studio is executing a private copy; playback uses the existing runtime clock.
The browser bends the existing WASM clock without restarting the song or reloading
samples. It retains edited tempo/source per demo in local storage and follows
it into Studio’s Live document. Live mirrors the running score, including when
restoring a workspace or returning from Stage; other scene drafts remain separate. A new published demo invalidates that local
copy. Browser transport edits do not write files in the repository.
DJ decks keep the scene set's shared tempo; the single-song controls are
inactive there.

The shared GPUI DJ view shows the on-air song, Play/Stop, per-song Play
(crossfade) and Play immediately (hard cut from the beginning, followed by the
remaining queue). Its master fader shares Studio's output bus: -60 dB mutes,
0 dB resets, and boost extends to +64 dB.

In browser Studio, Keyboard toggles a compact arrow-key, Tab, Esc, and Ctrl+Enter overlay. Holding an arrow repeats until release or dismissal.
It supports desktop mouse and mobile touch; on mobile it also focuses text
input for the software keyboard.

The DJ monitor is drawn in GPUI on desktop and web, with a live post-master
waveform and peak meter. Native DJ decks also publish per-pattern audio taps
for Studio scopes. Named Studio song tabs retain independent source drafts
when A/B decks are reused for other songs; only Live follows runtime source
changes. Loading a browser demo selects its existing tab when available and
plays it, without importing the entire catalogue into the workspace.


## Nightshade startup performance

The browser renderer restores the known-good `011e9d7` startup path: eager
pipeline creation, original shader sources and original WASM compiler profile.
Mobile automatically uses compact materials; desktop uses full materials.
`?materials=full` explicitly selects full materials on either platform, while
`?materials=compact` or `?safe=1` selects compact materials.

The deferred-pipeline and material-field experiments are retired. Their query
switches no longer affect rendering. Improved first-error GPU diagnostics remain.
Native dev builds retain shader-compiler optimization. See
[the rollback and historical measurements](docs/nightshade-startup.md).


## Native Android prototype

The ARM64 APK opens the shared GPUI Rustel Stage, Studio and DJ application with
in-process Rustel audio and native Nightshade Vulkan rendering. Its music, Studio,
DJ and scene MCP tools are accessible over USB forwarding.
Build it with `python android/build.py`. See [Android build, MCP and hardware
validation](android/README.md) for the tested native Vulkan shader fixes and current
prototype limitations. Core playback, score execution, lifecycle and two-deck
crossfading have passed phone checks; long sessions and broader device coverage
still need validation. This does not yet demonstrate a startup-performance improvement.
