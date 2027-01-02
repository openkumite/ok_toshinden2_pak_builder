# Battle Arena Toshinden 2 for OpenKumite

Build a standalone [OpenKumite](https://github.com/openkumite/openkumite) pak from your own **PlayStation USA disc
(SLUS-00220)**. The builder runs locally. The pak **is the original game**: it runs the disc's own program, so the
menus, fights, opponents, camera, effects, sound driver and endings are the original's, not a remake. It needs no BIOS.

This repository contains no game data. Please keep your disc image and the resulting pak private.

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

A full pak takes about 809 MB. Combine any of these options to reduce it to as little as 16 MB.

| CLI option | Omitted content | Space saved |
| --- | --- | ---: |
| `--without toshinden2/fights` | Models, effects and voices for fights of three and four | 213 MB |
| `--without toshinden2/music` | CD tracks 02 through 18 | 436 MB |
| `--without toshinden2/endings` | Ending audio | 81 MB |
| `--without toshinden2/movies` | Opening AVI and audio | 63 MB |

Omitting CD music allows a data-only image with complete raw sectors. The other options leave files
out of the pak after the converter reads them, so they still require an intact data track.

## Controls

The buttons are the original's, and **Options** in the game's menu changes what the shoulder buttons do.
What is set there is kept for the next time. In a room the host's settings count, and everybody
keeps their own shoulder buttons in a match of two.

| PlayStation | In a fight | Solo keyboard | Pad |
| --- | --- | --- | --- |
| Direction buttons | Move, jump, crouch, guard (away) | Arrows | Direction buttons |
| Square / Triangle | Light / heavy weapon | U / I | Square / Triangle |
| Cross / Circle | Light / heavy kick; Cross confirms in menus | J / K | Cross / Circle |
| L1 / R1 | As set in Options | O / L | L1 / R1 |
| L2 / R2 | As set in Options | | L2 / R2 |
| Start | Pause | Enter | Start |

- Any button skips the opening, logos and movie, at once.
- Esc goes back to the title as the console's reset button does, and leaves the game from there.
- In **VS HUMAN** two players share the keyboard: P1 uses WASD with F, G, V, B and P2 uses the arrows with semicolon,
  quote, period, slash. In a one-player game a second pad can join at any time with Start.
- A fight pauses when the window loses the focus.
- On a touch screen the four shoulder buttons (the steps aside) are around the attack buttons.
- With the launcher's **Unlock all characters** the fighters behind "?" (Uranus, Master, Vermilion, Sho) can be chosen
  from the start; without it the title's codes or winning the game show them, as on the console.

- **ENDINGS**, the last line of the title's menu, shows every fighter's ending and the credits. Cross, circle,
  square or Start leaves one.

## Multiplayer

**MULTIPLAYER**, under **OPTIONS** in the title's menu, opens a page for matches with others:

- **Connection**: on this device, or in a room over the network. The host's room has a code of five digits; who joins
  enters it and the same server (the launcher's server is the default).
- **Rules**: **Free for all** for three or four fighters, **2 VS 2**, or **1 VS 1**, which is the original's own
  VS HUMAN. The computer takes the places that no player has.
- All 15 fighters and their arenas can be chosen. An attack button chooses the costume, too.
- In fights of more than two, L1 and L2 step aside to the front and to the back of the picture, and R1 or R2 turns to
  the next opponent, whom an arrow marks. Friends cannot hurt each other.
- Two rounds win. Who is struck over the ring's edge is out of the round.
- In a room Esc twice leaves the match.

The disc's program knows of two fighters only. Fights of more are the disc's models, motions, blows, sounds and display
by rules written in Rust (`fight/` and `game/src/melee.rs`), so blows weigh a little differently there. The arenas' lights
and moving textures there are the program's own routines.

## How it works

`game/` holds a small console of its own, in Rust compiled to WebAssembly:

- `cpu.rs` runs the program's MIPS code and the vector unit (GTE).
- `console.rs` does what the program asked the PlayStation's libraries for: files, the screen's beat, pads, CD audio.
  These functions are replaced at their addresses; everything else is the disc's code.
- `gpu.rs` draws the program's lists into the PlayStation's video memory, pixel for pixel: 512 x 240, with its rounding,
  blending and dithering. The engine only enlarges the finished picture.
- `page.rs` adds the title's two lines and their pages to the program; `party.rs` and `endings.rs` are what they do.
- `arena.rs` runs the program's routines for an arena's lights and moving textures, for the fights of three and four.
- `melee.rs`, `ring.rs`, `hud.rs` and `brawl.rs` are the fights of three and four: their rules, 3D picture, display and
  choice of fighters.
- `spu.rs` plays the 24 voices the program's sound driver sets.

Checked against an emulator with the same buttons: over 10,000 game ticks of fights the fighters, hits, camera and random
numbers were the same, and pictures of all eleven arenas had at most 58 of 122,880 pixels that differ.

What differs from a console: loading takes only a moment; any button skips the opening; the engine plays
the opening movie; sound samples are interpolated linearly. The game never used a memory card, so
nothing is saved, as on the console.

## Development

- `src/` implements the shared `PakBuilder`, CLI and installable module. The engine reads `manifest.json` and
  `logic.wasm` at the root. The converter index is `assets/manifest.json`, with paths relative to `assets/`.
- Run `sh build_logic.sh` to rebuild only the logic. The current pak data version is 5.
- With a sibling checkout of [ok_pak_common](https://github.com/openkumite/ok_pak_common), run
  `CARGO_ARGS=--locked sh ../ok_pak_common/build_module.sh . out` to create `out/toshinden2.builder`.
  The [CI workflow](.github/workflows/ci.yml) also uploads the module as the `builder` artifact.
- On macOS, put the OpenKumite executable at `out/openkumite` alongside `out/toshinden2.pak`. With a sibling
  OpenKumite checkout, run `sh macos/bundle.sh` to build a local app containing your game data.

Run `sh check.sh` for formatting, Clippy and tests ([what they play](TESTING.md)). Optional inputs enable full and compact disc conversions,
pak verification, module checks, a run of the original program from its start into fights, and headless OpenKumite
renders.

```sh
TOSHINDEN2_DISC="/path/to/Battle Arena Toshinden 2 (USA).cue" \
OK_TOSHINDEN2_PAK="$PWD/out/toshinden2.pak" \
OK_TOSHINDEN2_BUILDER="$PWD/out/toshinden2.builder" \
OPENKUMITE="$PWD/out/openkumite" sh check.sh
```

[MIT](LICENSE). Based on the [Last Bronx builder](https://github.com/openkumite/ok_lastbronx_pak_builder).
Unofficial project, unaffiliated with the game's developers or publishers. Battle Arena Toshinden belongs to its
respective owners.
