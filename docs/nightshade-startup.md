# Nightshade stage startup

## Current browser behavior

The renderer startup path is restored to the known-good `011e9d7` revision after
the user confirmed it worked on the affected phone. This restores original eager
pipeline creation, shader sources, WASM compiler profile and the timing of initial
stage settings. The pinned renderer dependency is unchanged from that revision.

| Browser option | Materials |
| --- | --- |
| Plain mobile URL | Compact (the original automatic mobile default) |
| Plain desktop URL | Full |
| `?materials=full` | Full on either platform, overriding safe mode |
| `?materials=compact` or `?safe=1` | Compact |

The deferred pipeline, mobile-eager wrapper and material-field patches are
retired. `scripts/prepare.py` removes those patches from existing checkouts and
applies only the original viewer extensions. The patch files remain as historical
experiments; `pipelines` and `materialLoads` query switches are inactive.
Native dev shader-compiler optimization remains; the browser profile has no
package-specific shader-compiler overrides.

First-error GPU reporting remains enabled. It captures WebGPU uncaptured errors,
recent pipeline descriptors and available shader messages, retaining the original
failure across cascading command-buffer errors. Use `?diagnostics=1` and Copy
diagnostics when reporting a startup failure.

The failing phone report identified Vulkan pipeline creation failures for opaque,
skinned and skinned-OIT pipelines on Adreno 6xx. The startup optimization also
changed the plain mobile URL from compact to full, so that report does not isolate
pipeline deferral as the cause. Restoring the baseline avoids both changes.
Desktop validation cannot establish success on the physical phone; it must be
retried there.

## Rollback validation

The restored WASM build and browser policy, startup/error-reporting and app-shell
regressions pass. The native library suite passes 57 tests (four ignored), and the
explicit stage GPU test passes its settings, animation and pause checks. A desktop
Chrome smoke test completed a real rendered Foxy frame. An initial smoke attempt
hit the existing 15-second GPU-frame timeout; the retry completed. No phone
compatibility or restored-startup speedup is claimed from these desktop checks.

## Historical deferred-pipeline measurement (retired)

The following measurements describe the experimental version, **not the current
restored renderer**. No equivalent startup improvement is claimed for this rollback.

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

## Reproduce historical measurements

Build the original and experimental revisions with `python web/build.py --out DIR`.
Wrap only generated benchmark copies, because this replaces their index.html:

```text
python scripts/prepare_stage_startup_benchmark.py BEFORE_DIR
python scripts/prepare_stage_startup_benchmark.py AFTER_DIR
node scripts/benchmark-nightshade-startup.mjs BEFORE_DIR AFTER_DIR 4 target/nightshade-startup-comparison full-both
```

The harness records readiness, GPU information, stages, screenshots and individual
runs. Set `CHROME_BINARY` when Chrome is outside the default Windows location.
Keep builds and other validation out of timed sampling. Normal app builds use
`python web/build.py` with the original app index.
