# Test cases

`cargo test --workspace --profile dist` runs them all. Those that play the game need a pak built from your own disc, and
pass without doing anything if there is none:

- `OK_TOSHINDEN2_PAK`: the finished pak.
- `TOSHINDEN2_ASSETS`: the folder of the converted disc (with `manifest.json`), for the fighters by themselves.
- `tests/builder.rs` names what the builder's own tests need.

With both, the tests take some minutes. CI has no disc: it runs only those that need none.

## The disc's own game (`game/src/tests/original.rs`, `game/src/tests.rs`)

| Case | What is played |
| --- | --- |
| o1 | VS HUMAN: each of the 15 fighters, both sides, in each of the 15 arenas with its own music, to the match's end |
| o2 | 1P GAME won: opponents, ending, credits, title; for one fighter of the first row and two behind "?" |
| o3 | 1P GAME lost: with CONTINUE the same opponent again, without it the title |
| o4 | The second player joins a 1P GAME |
| o5 | Time runs out: a draw, a winner, 60 and 99 seconds, no limit |
| o6 | FULL BATTLE against eleven different opponents; VS COMPUTER |
| o7 | Matches of one, two and three bouts |
| o8 | Each of the seven actions of the buttons above, on each of the four |
| o9 | Nobody chooses a fighter: the game begins by itself |
| `the_original_plays_and_repeats` | The same buttons give the same game, twice |
| `options_stay`, `a_stopped_fight_has_a_menu` | OPTIONS from the title and the pause menu, RESET, the demonstrations |
| `all_endings_are_open` | ENDINGS: every fighter's, and the credits |
| `unlocks_and_keeps_the_place_of_the_music` | The hidden fighters, and the music after a pause |

## Fights of two to four (`game/src/tests/rules.rs`, `game/src/tests/screen.rs`)

| Case | What is played |
| --- | --- |
| m1 | All 225 pairs: one walks up to the other, stays on their side, and throws them |
| m2, m3, m4 | Knocked out, both at once (nine rounds at most), time: each for themselves and in teams |
| m5 | Every fighter drives another out of the ring; who only walks stays in |
| m6 | Teams: one goes on alone, friends do not hurt each other, nobody aims at the gone |
| m7, m8 | R1 turns to the next foe; out of a throw with both hands |
| s1 | Every arena drawn in four sizes, every fighter and color chosen by pad, every sound is in the pak |
| s2 | The pause, who may use it, and when the music plays |
| `four_fight…`, `two_fight_two`, `three_…`, `teams_…` | Whole matches of the computer's and of buttons at random, twice the same |
| `two_players_meet…`, `two_of_four_meet…` | A room: both programs are the same at each tick, and one leaves |
| `any_buttons_and_rooms_on_the_page` | The MULTIPLAYER page with buttons, rooms and saved files at random |

## Each fighter (`fight/src/tests.rs`)

| Case | What is played |
| --- | --- |
| `everybody_obeys_the_pad` | Every command by pad, light and heavy, at three paces, from both sides; the great ones only when allowed; each button near, far and crouching; walks, dashes, steps aside, jumps, throws, getting up |
| `everybody_fights` | What every blow and move does, guarded and not, and that it ends |

## Not covered

- A room between two real devices: the room's other side is played by the test.
- How things look and sound: compare with the disc by eye and ear.
