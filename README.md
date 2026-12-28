# Battle Arena Toshinden 2 for OpenKumite

Build a standalone [OpenKumite](https://github.com/openkumite/openkumite) pak from your own **PlayStation USA disc
(SLUS-00220)**. The builder runs locally. The pak contains converted assets and Rust game logic compiled to
WebAssembly. It runs without a PlayStation BIOS or emulator.

**Alpha 0.2.0** includes local matches, an arcade ladder, practice and a motion gallery. The combat rules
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

Press **Enter** at the title to select a mode. **K** starts a quick CPU match. **J** starts a demo.
Press Enter during the demo to take over. Use the arrows to choose fighters and arenas, **U / I** to
change costumes, **Enter** to confirm and **Esc** to go back.

| Action | Solo keyboard | Pad |
| --- | --- | --- |
| Approach or retreat | Left / Right | Left / Right |
| Jump | Up, optionally with Left / Right | Up, optionally with Left / Right |
| Crouch | Down | Down |
| Sidestep | L / O | R1 / L1 |
| Quick strike | U | 1 |
| Kick | I | 2 |
| Guard | J | 3 |
| Heavy attack | K | 4 |
| Jumping strike or kick | U or I while jumping | 1 or 2 while jumping |
| Sweep | Down + I | Down + 2 |
| Low guard | Down + J | Down + 3 |
| Special | Down + K or U + I | Down + 4 or 1 + 2 |
| Dash attack | Toward opponent + K | Toward + 4 |
| Pause or confirm | Enter | Start |
| Restart while paused | J | 3 |
| Return to title during a match | Esc | Back |

**Combat** lets you duck under quick strikes and jump over sweeps. Use standing guard against jumping
attacks and low guard against sweeps. Heavy hits and sweeps knock opponents down. A fighter is protected
while getting back up. You can start an air attack at takeoff or during the jump.

**Arcade** pits your fighter against the other 14 in sequence. Win two rounds per match. Each round
lasts 30 seconds. Win by knockout, ring-out or a health lead at time up. Draws score no point.
Press Enter after a match to advance or retry. Clearing the ladder plays the chosen fighter's ending audio
if included.

**Ring-outs** apply on the 15 regular platforms. An EDGE warning appears below your health bar near the
boundary. An unblocked hit can send you over the edge even when you have more health. Walking and
blocking keep you on the platform. The ending backdrop and practice mode disable ring-outs.

**VS CPU** and **VS Player** let you pick both fighters and the arena. On one shared keyboard, P1 uses WASD
and F, G, V, B. P2 uses the arrows and the semicolon, quote, period and slash keys. Sidestep with L / O
for P1 or backslash / comma for P2. Both can use gamepads.

**Practice** has no timer. The opponent stands still and recovers after two seconds without a hit.

**Motion Gallery** plays all the clips for the selected fighter. Use Left / Right to orbit, Up / Down to zoom,
U / I to cycle clips, J to pause and K to change arena. Enter returns to the roster.

## What comes from the disc

The [converter](https://github.com/openkumite/ok_toshinden2_converter) supplies 15 fighters, four costumes each,
3,424 animation clips, 16 arenas, selection models, shadows, 75 image sheets, 619 sounds and the optional media.
The player uses each model's rigid node hierarchy, costume variants, visibility keys, loop points and sound events.
The title, portraits and impact sprites use artwork from the selected disc.

The 60 Hz match simulation uses six ground attacks and two airborne attacks per fighter. It samples the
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
