# Desktop DJ scene sets

Start a set from **DJ**. Playback opens the real Rustel Studio scene strip and editor, rather than making deck buttons the main interface. Each scene keeps its ordinary score text, syntax coloring, editing history and inline visualizations.

## Select, edit and launch

Selecting a scene only opens its code. It does not change the music. **Launch / apply scene** (or Studio's normal evaluate gesture) has two behaviors:

- For an on-air scene, it applies the edited score to that scene's existing Rustel session. The other session and the set clock continue.
- For another scene, it validates the draft while the current music plays, then schedules a crossfade beginning at the next available whole bar. A launch during an existing overlap is refused until that handoff finishes.

A failing draft keeps the previous music and schedule. An unsent draft is preserved when selecting another scene. **Queue / mix** opens the optional scheduling and crossfader controls; the main editing workflow stays in Studio. The status row names the current and next scenes or the two scenes being crossfaded. The Stage combines song tracks on one set timeline. Incoming tracks appear when their song starts, before the handoff, so both songs are visible during the crossfade. Whole Session retains played tracks when the audio decks are reused. Highlighted code follows the louder on-air scene. Selecting a Studio scene only changes its editor target; the internal set clock is never a Stage document or dropdown entry.

## Sessions and output

The native host owns two independent `rustel_runtime::Session` instances. Each has its own score, JavaScript state, sample library, scheduler and generation. Two bounded producer endpoints feed render nodes in **one CPAL output stream**. Evaluation, asset loading, FFT analysis and UI work happen outside the audio callback. Deck gains use an equal-power crossfade; the callback only renders and mixes audio.

There is no combined JavaScript score, async wrapper or watched-file rewrite for queue changes. A transition reuses the silent session for the upcoming scene. Changing its clock mapping explicitly re-queries its scheduling cursor, so a reused session starts its new score rather than waiting on the previous song's cursor. The original demo files are never modified.

The normal player stream is retired before the shared scene output opens. **Restart runtime** returns to the ordinary owned CLI player. DJ mode is currently native desktop functionality; browser Studio remains available but does not yet host this scene mixer.

## Queue and crossfade

All 29 repository demos are available. **Add score files…** imports UTF-8 Strudel/JavaScript documents, and **Add Studio draft** imports the current editor text. The embedded Studio set supports up to 32 scene documents; the queue supports 1–32 entries, including repeated scenes.

Add, remove, reorder and resize upcoming entries while playing. Played/on-air entries and entries starting within the next 15 seconds stay protected. Wait for an outstanding queue update to finish before submitting another. Overlap stays fixed until Stop. Scene launch is an explicit interruption of the current song, and can shorten it to make the requested transition.

Scene sessions follow the shared 128 BPM clock. Original `setcpm` declarations remain visible in the score; the host owns playback tempo. The native runtime's supported Strudel features and sample-origin/local-file permissions still apply. Sample registries are separate per session.

Auto follows the set clock. For crossfader position `x` (0–1), gains are `cos(x*pi/2)` and `sin(x*pi/2)`. Moving the optional fader selects Manual; **Mix next now** cues the current outro/next intro and enables Auto. Scheduled scene boundaries still apply in Manual. The final scene fades out and the set stops.

## Length

Explicit comments take priority:

```js
// @dj bars=96
// or: @dj duration=3:00
```

Durations convert at the set tempo and round up to whole bars. Conventional bar-count comments are recognized. Literal `arrange([8, intro], [16, verse], [8, outro])` provides a 32-bar estimate. Dynamic JavaScript cannot always be analyzed completely. Endless patterns default to an editable 96 bars and are labelled as having no declared ending.

Each queue row shows how its duration was chosen. A scene must last at least twice the overlap. Scores are limited to 256 KiB each; the Studio scene workspace is limited to 2 MiB. Only two sessions render at once.

## MCP

| Tool | Purpose |
|---|---|
| `dj_state` | Queue revision, catalogue, current/next indices, set transport, loaded sessions, gains and post-mix output peak |
| `dj_select_scene` | Select catalogue `track` for editing without playing it |
| `get_studio_draft`, `set_studio_draft` | Read/edit the selected scene using draft revision guards |
| `validate_studio_draft` | Validate without playing |
| `execute_studio_draft` | Apply an on-air scene edit or explicitly crossfade into another selected scene |
| `dj_queue` | Replace upcoming queue metadata with `expected_revision`, `queue`, `overlap_bars` |
| `dj_import_score`, `dj_validate_score` | Import/validate original score documents and detect duration |
| `dj_start`, `dj_stop` | Start/stop the set |
| `dj_crossfader`, `dj_mix_next` | Optional direct mix controls |
| `dj_select_deck` | Compatibility tool: select the scene loaded in internal A or B |

Use the selected draft's `running_session` and `running_generation` for execution. An unlaunched scene targets the set transport until its new session is ready. `get_music_state` without a session lists identities when multiple sessions exist; pass an explicit session to inspect it. `dj_state.transport` identifies the set clock for guarded transport actions.

Queue acknowledgements confirm metadata installation. Studio execution waits for the requested original source to appear in its session's snapshot. `loading`, `updating`, `execution_pending`, and the status messages expose pending work and refusals.

## Verification

`python scripts/check_dj_demos.py --url http://127.0.0.1:9637` validates every original demo without changing playback. `scripts/check_dj_scenes.py` uses a dedicated desktop session to check independent edits, scene selection/launch, failed-draft recovery, and actual post-mix audio through the final reused session. It changes that session's queue and adds temporary synth test scenes. `scripts/check_dj_live_queue.py` checks upcoming edits and overlap protection.


Studio Apply executes directly when no DJ set is active, including after Stop or queue completion. It does not start a DJ set or crossfade. Only explicitly started DJ sets use scene-launch crossfades.

## Browser DJ and Studio

The web Stage and `?studio` both provide **DJ**. Start a set explicitly to enable two independent Rustel WASM sessions mixed into one AudioContext. The queue supports adding, removing, reordering, and editing upcoming song lengths while the protected playing/cued prefix remains unchanged. The crossfader supports manual control and automatic transitions.

Opening Studio from the Stage switches to a surface in the same document and keeps the existing audio host alive. No iframe or page reload is used. Selecting a queue song opens its independent Studio scene for editing. Apply edits a sounding deck at its current song position; an inactive scene is validated and scheduled after the current overlap. When no DJ set is active, Apply runs the score directly and never starts a set or crossfade. Stop and natural completion freeze the displayed set clock.

The browser Stage uses the same continuous song timeline and per-song rails as desktop. Browser audio still requires a Play/Start gesture if autoplay is blocked. Native HTTP music MCP remains desktop-only.
