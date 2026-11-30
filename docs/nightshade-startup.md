# Nightshade stage startup

Full-quality browser stage startup was measured on November 29, 2026 with
Chrome 157.0.8103.79 and an NVIDIA GeForce RTX 4080 (ANGLE D3D11).

| Navigation to completed music-stage frame | Original | Optimized |
| --- | ---: | ---: |
| Median | 6.271 s | 1.560 s |
| Range | 3.664–8.317 s | 1.293–1.670 s |

This is a **75.1% reduction**, saving 4.71 seconds at the median. Both builds
explicitly selected `?materials=full`. All ten runs, including warm-ups,
produced identical 640×360 frame hashes (`2376769b`, 123 distinct RGB colors).
The final screenshots were inspected. [Raw measurements](nightshade-startup-results.json)
include construction time, first completed frame time and created pipeline names.

## Changes

- Queue Rustel's existing grid, sky, atmosphere, bloom and SSAO settings before
  constructing `ViewerRuntime`. Its constructor renders once, so applying the
  settings afterward performed unwanted work before the music scene existed.
- Optimize `naga` and `naga_oil` in Rustel's own dev and web profiles. Dependency
  workspace profiles do not apply to this application workspace.
- On desktop WASM, create mesh, skinned-mesh, sky, fog-sky and SDF graphics pipelines
  on first use. Mobile now defaults to eager creation; see the rollback policy below. The recipe owns the same device, shader, layout, vertex attributes,
  formats, depth state, entry points, raster state and sample count as before.
  It creates and retains one pipeline, shared by clones. This stage uses six
  of the 25 deferred graphics pipelines. Unused variants no longer delay it.

Full materials are the default on desktop and mobile, with compact mode opt-in
through `?materials=compact` or `?safe=1`; `?materials=full` overrides the safe
setting. Image dimensions, skinning, transparency and effects remain available. A newly used pipeline variant may compile on its first use. Native
pipeline creation remains eager. Native dev builds benefit from the compiler
profile and initial-setting changes; no native speedup percentage is claimed.

The first two changes alone measured 8.321 s versus 8.175 s in an earlier
four-pair run (1.8%, overlapping ranges), so that result was not treated as a
meaningful browser win. Deferring unused GPU pipeline creation supplied the
large measured improvement. Renderer construction alone was not the bottleneck.

## Method and limits

Four alternating before/after page-load pairs followed one warm-up pair in a
single headless Chrome process, with a fresh target for each load. A local HTTP
server served each generated build. No builds or tests ran during sampling.
The first observed loads were 10.238 s original and 1.893 s optimized; these
single observations are not controlled cold-start statistics.

The test imports the real Rustel WASM module, calls its exported shared Foxy
renderer, supplies a fixed paused music snapshot, then renders and reads back
its first frame into a canvas. It includes WASM initialization, embedded Fox
asset import and real GPU work. It excludes audio/sample loading and GPUI shell
startup. This is a desktop local-server result, not a mobile or network-speed
claim. OS, browser and driver caches were not forcibly cleared.

## Validation

The native library suite passed 57 tests (four GPU tests ignored by default).
The explicit stage GPU regression passed initial-setting, fox skin/animation,
color/pixel, camera and pause checks. Its old animation assertion also failed
on the untouched baseline: it expected motion while paused. The test now
exercises playback before verifying the stable paused pose. Final WASM builds
and native library/test type checks pass; existing unrelated warnings remain.

`patches/nightshade-deferred-browser-pipelines.patch` maintains the vendored
renderer changes. `scripts/prepare.py` removes/reapplies it with the existing
Rustel extensions when preparing pinned dependencies.

## Reproduce

Build the original and optimized revisions with `python web/build.py --out DIR`.
Wrap only generated benchmark copies, because this replaces their index.html:

```text
python scripts/prepare_stage_startup_benchmark.py BEFORE_DIR
python scripts/prepare_stage_startup_benchmark.py AFTER_DIR
node scripts/benchmark-nightshade-startup.mjs BEFORE_DIR AFTER_DIR 4 target/nightshade-startup-comparison full-both
```

The Node harness uses a separate headless Chrome profile and records readiness,
GPU information, stages, screenshots and individual runs. Set `CHROME_BINARY`
when Chrome is installed outside the default Windows location. Keep builds and
other validation out of the timed sampling period. Normal app builds continue
to use `python web/build.py` and its original app index.


## Mobile GPU failure diagnostics

An Adreno 6xx/Chrome Android report reached the first opaque mesh draw and then
reported an invalid RenderGraph command buffer. That submission error did not
identify the original pipeline or shader failure. Desktop startup measurements
do not establish compatibility on that mobile GPU.

The frontend now captures WebGPU `uncapturederror` events before the Rust error
callback and preserves the first error across later submission failures. Copied
diagnostics include `gpuErrors` with device labels, recent pipeline descriptors,
and shader compilation messages when the browser exposes them. The Rust worker
also retains its first GPU error instead of overwriting it. The helper module
is versioned with the application build to avoid stale diagnostic code.

`gpu-error-test.html` deliberately creates an invalid pipeline and submits an
invalid command buffer. PASS means the original missing-entry-point validation
error survived the cascade; it does not mean full scene shaders are compatible.
The test passed in real desktop Chrome with three successive GPU errors, and
Node regression coverage checks shader messages and persisted/copied reports.

This diagnostics update does not change full/compact selection, shader content,
GPU limits or deferred pipeline behavior. The Adreno rendering failure remains
unverified until its original GPU error can be captured on the affected device.


## Full-material compatibility candidate for Adreno

The next mobile report captured `GPUInternalError: CreateGraphicsPipelines failed
with VK_ERROR_UNKNOWN` for opaque, skinned and skinned-OIT material pipelines.
Depth-only and composite pipeline failures were not reported. No shader parsing
or binding validation error identified a specific invalid shader expression.

Dawn documents an Adreno 7xx driver bug involving SPIR-V `OpCopyLogical` and
structs with differing layout decorations:
https://dawn.googlesource.com/dawn.git/+/5139969a7082f48a844f2b2a304e2cd0df689004
That is related evidence, not proof of the same cause on the reported Adreno 6xx.

`nightshade-web-material-fields.patch` avoids whole `Material` and nested
`TextureTransform` storage-to-value copies in the four browser mesh shaders.
It reads the same scalar/vector fields directly and preserves the original UV,
UV-gradient and reveal equations. Full PBR code, targets, resource bindings,
features and limits remain unchanged. Native shader source is unchanged.

The shader candidate is now opt-in through `?materialLoads=fields`. The original
copy path is the default; `?materialLoads=copy` selects it explicitly for A/B diagnosis. Startup records `Using field-wise WebGPU material
loads` for each rewritten shader. It does not select compact materials.

Validation: the balanced-call/source transformation unit test passed; the WASM
build passed; all four mesh shader variants composed in desktop Chrome. The
real Rustel scene produced identical completed pixels in both variants and both
runs (hash `2376769b`, 123 RGB colors). See
[validation data](material-field-loads-validation.json). This scene uses Rustel's
usual unlit fox materials, so this is not an exhaustive advanced-PBR image suite.
The affected Adreno is not connected to this workstation, and no mobile success
is claimed. Its next report must confirm whether the workaround avoids the
Qualcomm Vulkan pipeline failure.


## Mobile rollback and controlled pipeline comparison

The user confirmed that the phone worked before the deferred-pipeline change,
using a plain URL. That earlier mobile default selected compact materials. The
startup commit also changed the mobile material default to full, so the report
does not isolate pipeline deferral from material selection. Do not attribute the
regression to a pre-existing driver defect without controlling those variables.

`nightshade-mobile-eager-pipelines.patch` restores the original eager pipeline
creation lifecycle on mobile and keeps desktop deferral. Full material rendering
remains the default, as requested. The speculative material field-load rewrite
is disabled by default. The independent selectors are:

| Option | Behavior |
| --- | --- |
| Plain mobile URL | Eager pipelines, full materials, original shader loads |
| `?pipelines=eager` | Force eager creation on any browser |
| `?pipelines=deferred` | Force deferred creation on any browser |
| `?materials=compact` | Explicitly use the earlier mobile material profile |
| `?materialLoads=fields` | Opt into the separate field-load shader experiment |

The eager branch calls the original `Pipe::make()` immediately with its borrowed
shader, layout and vertex descriptor, then stores the completed handle in the
same wrapper. It does not invoke the deferred recipe at first draw.

Validation used one WASM package with `materials=full&materialLoads=copy` in both
cases and only changed `pipelines=eager` versus `pipelines=deferred`. Eager created
all 25 selected pipelines during construction; deferred created six on first use.
All four completed desktop frames had the same `2376769b` pixel hash. See
[policy validation](pipeline-policy-validation.json). This validates the two code
paths on desktop; it does not establish Adreno success or causality. The mobile
policy/source-selector regression tests pass and the WASM build passes.

To isolate the phone regression, first retry the plain URL (eager/full). If it
still fails, `?materials=compact` tests the earlier mobile material profile with
eager creation. If eager/full succeeds, `?pipelines=deferred` changes only pipeline
creation and can establish whether deferral itself triggers the failure.
