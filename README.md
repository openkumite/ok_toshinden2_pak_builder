# Battle Arena Toshinden 2 for OpenKumite

Build a standalone [OpenKumite](https://github.com/openkumite/openkumite) pak from your own **PlayStation USA disc
(SLUS-00220)**. The builder runs locally. The pak contains converted assets and Rust game logic compiled to
WebAssembly. It runs without a PlayStation BIOS or emulator.

**Alpha 0.3.0** includes local matches, an arcade ladder, practice and a motion gallery. The combat rules
are approximate. This repository contains no game data. Please keep your disc image and the resulting pak private.

## Build and play

With a copy of `toshinden2.builder`, open **Game data → Pak builders → Add one from a file** in OpenKumite.
Choose the builder, then choose your USA disc. Use a CUE with all its BIN tracks beside it, a CHD, or a ZIP or
7z archive containing the image. The full disc has one data track and 17 audio tracks. A plain ISO lacks the
raw sectors used by the converter.

To build a pak directly, use stable Rust and a shell with `sh`. Cargo builds the game logic automatically.

```sh
rustup target add wasm32-wasip1
mkdir -p out
cargo run --locked --release -- toshinden2 out/toshinden2.pak --toshinden2 "/path/to/Battle Arena Toshinden 2 (USA).zip"
openkumite out/toshinden2.pak
```

The CLI also accepts the folder containing a CUE and BIN files. Work files go beside the destination.
If conversion fails or is cancelled, the previous finished pak stays in place.

A full pak takes about 879 MB. Combine any of these options to reduce it to as little as 298 MB.

| CLI option | Omitted content | Space saved |
| --- | --- | ---: |
| `--without toshinden2/music` | CD tracks 02 through 18 | 436 MB |
| `--without toshinden2/endings` | Ending audio | 81 MB |
| `--without toshinden2/movies` | Opening AVI and audio | 63 MB |

Omitting CD music allows a data-only image with complete raw sectors. The other two options leave files
out of the pak after the converter reads them, so they still require an intact data track.

## Controls

Choose a mode on the title screen with the arrow keys and press **Enter**. **K** starts a quick CPU match
and **J** starts a demo. Press Enter during a demo to take over.

On the roster, move to a fighter or the **?** for a random pick. Press **U / I / J / K** to confirm with one
of four costumes, or **Enter** to confirm the current costume. In VS Player, both players choose at the same
time. On one keyboard, P1 uses WASD with F, G, V, B and P2 uses the arrows with semicolon, quote, period,
slash. Both can use gamepads.

| Default action | Solo keyboard | Pad |
| --- | --- | --- |
| Approach or retreat | Left / Right | Left / Right |
| Jump | Up, optionally with Left / Right | Up, optionally with Left / Right |
| Crouch | Down | Down |
| Sidestep | L / O | R1 / L1 |
| Light / heavy weapon | U / I | 1 / 2 |
| Light / heavy kick | J / K | 3 / 4 |
| Standing guard | Hold away from the opponent during an attack | Back |
| Low guard | Down + away | Down + Back |
| Jumping weapon / kick | U or J while jumping | 1 or 3 while jumping |
| Sweep | Down + J or K | Down + 3 or 4 |
| Special | Down + I or U + I | Down + 2 or 1 + 2 |
| Dash attack | Toward opponent + I | Toward + 2 |
| Pause or confirm | Enter | Start |
| Restart while paused | J | 3 |
| Return to title during a match | Esc | Back |

**Options** changes CPU level, round duration (30, 60, 99 seconds or unlimited), wins required (1–3),
life per player (50–150%), controls and arena selection for this session. The defaults are CPU level 4,
60 seconds, two wins and 100% life. Choose **Guard Button** for the earlier control layout with U to strike,
I to kick, J to guard and K for a heavy attack. In that layout, hold Down with I for a sweep, J for a low
guard or K for a special. Hold forward with K for a dash attack.

**Combat** lets you duck under quick strikes and jump over sweeps. Use standing guard against jumping
attacks and low guard against sweeps. Heavy weapon hits and sweeps knock opponents down. A fighter is
protected while getting up. You can start an air attack at takeoff or during the jump.

**Arcade** gives you eight opponents in a shuffled order. **Gauntlet** takes you through all 14 opponents.
Win by knockout, ring-out or a health lead at time up. Draws score no point. Press Enter after a match to
advance or retry. Clearing the ladder plays the chosen fighter's ending audio if included.

**Ring-outs** apply on the 15 regular platforms. An EDGE warning appears below your health bar near the
boundary. An unblocked hit can send you over the edge even when you have more health. Walking and
blocking keep you on the platform. The ending backdrop and practice mode disable ring-outs.

**VS CPU**, **VS Player** and **Practice** use the second fighter's arena by default. Set **Arena** to
**Select** in Options to choose a stage after both fighters are ready. Use Left / Right to browse and
Enter to confirm. In VS Player, P1 sidesteps with L / O and P2 uses backslash / comma.

**Practice** has no timer. The opponent stands still and recovers after two seconds without a hit.

**Motion Gallery** plays all the clips for the selected fighter. Use Left / Right to orbit, Up / Down to zoom,
U / I to cycle clips, J to pause and K to change arena. Enter returns to the roster.

## What comes from the disc

The [converter](https://github.com/openkumite/ok_toshinden2_converter) supplies 15 fighters, four costumes each,
3,424 animation clips, 16 arenas, selection models, shadows, 75 image sheets, 619 sounds and the optional media.
The player uses each model's rigid node hierarchy, costume variants, visibility keys, loop points and sound events.
The title, portraits and impact sprites use artwork from the selected disc.

The 60 Hz match simulation uses seven ground attacks and two airborne attacks per fighter. It samples the
30 Hz poses to estimate reach and contact timing. Jump height follows the animation. The simulation
limits the speed of ground attacks and straightens diagonal lunges that would miss a stationary target.
Attack assignments, damage, guard and combo rules, CPU decisions, camera, stage boundaries, audio choices and
UI layout are specific to this alpha. The original hit volumes and input tables remain undecoded.
The gallery shows individual throw animations. Paired throws, secondary cloth motion, animated stages, story sequences,
movie playback, save data and network play are unimplemented. The opening is included for archival use.

## Development

- `src/` implements the shared `PakBuilder`, CLI and installable module. The engine reads `manifest.json` and
  `logic.wasm` at the root. The converter index is `assets/manifest.json`, with paths relative to `assets/`.
- `game/` implements the local game. Run `sh build_logic.sh` to rebuild only the logic. The current pak data
  version is 1.
- With a sibling checkout of [ok_pak_common](https://github.com/openkumite/ok_pak_common), run
  `CARGO_ARGS=--locked sh ../ok_pak_common/build_module.sh . out` to create `out/toshinden2.builder`.
  The [CI workflow](.github/workflows/ci.yml) also uploads the module as the `builder` artifact.
- On macOS, put the OpenKumite executable at `out/openkumite` alongside `out/toshinden2.pak`. With a sibling
  OpenKumite checkout, run `sh macos/bundle.sh` to build a local app containing your game data.

Run `sh check.sh` for formatting, Clippy and tests. Optional inputs enable full and compact disc conversions,
pak verification, module checks, a pass through every costume and clip, and headless OpenKumite renders.

```sh
TOSHINDEN2_DISC="/path/to/Battle Arena Toshinden 2 (USA).cue" \
OK_TOSHINDEN2_PAK="$PWD/out/toshinden2.pak" \
OK_TOSHINDEN2_BUILDER="$PWD/out/toshinden2.builder" \
OPENKUMITE="$PWD/out/openkumite" sh check.sh
```

[MIT](LICENSE). Based on the [Last Bronx builder](https://github.com/openkumite/ok_lastbronx_pak_builder).
Unofficial project, unaffiliated with the game's developers or publishers. Battle Arena Toshinden belongs to its
respective owners.
