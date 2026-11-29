# Ocho esquinas

Eight original practice arrangements, created and validated through Studio MCP. Select **DJ Ocho esquinas** to play the continuous set, or select any individual demo. The demo catalogue includes these files automatically on the next web build.

All tracks use 128 BPM, four beats per cycle/bar, and 96-bar forms: 8 intro, 16 verse, 16 chorus, 8 bridge, 16 solo, 24 chorus, 8 outro. Each individual arrangement lasts 3:00 before repeating. These are explicit musical lengths; Rustel's looping patterns do not have an automatically discoverable song ending.

| Start | Track | Key | End |
|---|---|---|---|
| 0:00 | Bachata seda de medianoche | D minor | 3:00 |
| 2:45 | Bachata cafe y lluvia | A minor | 5:45 |
| 5:30 | Bachata cartas de azahar | C major | 8:30 |
| 8:15 | Bachata marea de amatista | E minor | 11:15 |
| 11:00 | Salsa patio de mango | G minor | 14:00 |
| 13:45 | Salsa farol de laton | D minor | 16:45 |
| 16:30 | Salsa puerto de coral | C major | 19:30 |
| 19:15 | Salsa reloj de papel | A minor | 22:15 |

The salsa tracks deliberately use a slower practice tempo so the complete set stays beat-matched. Each song has its own melodic hook, bass route, percussion tuning and arrangement. Tonal instruments are synthesized; percussion uses explicit Dirt sample URLs rather than General MIDI banks. First playback needs access to `https://strudel.b-cdn.net/Dirt-Samples/` unless those samples are already cached.

## Transitions

The incoming song starts during the outgoing song's final eight bars. Over those 15 seconds, incoming `postgain` follows `sin(t*pi/2)` and outgoing `postgain` follows `cos(t*pi/2)`. At the midpoint both are approximately 0.707. This preserves each instrument's authored gain. The envelope is sampled at note onsets, with existing short release tails; it is not continuous automation of a separate mixer bus.

All eight arrangements share one score, runtime and audio device. Each occupies its own scheduled lane, with silence outside its window. Switching individual demos through MCP would restart the runtime and is not used for these transitions. Each track's intro, main form and outro are retained; only the end of one and beginning of the next overlap.

One pass is 712 bars, **22:15**. The final track fades out over its last eight bars. The complete arrangement repeats afterward; it does not automatically stop. Use Stop to end the set.

Validation included all eight individual Studio drafts and the combined score, followed by acknowledged execution through Studio MCP. Offline event queries checked all seven overlap midpoints: exactly two scheduled lanes were active, both at the expected equal-power gain.
