//! The fights of two to four as their players see and hear them: the choice, every arena and every color, the pause,
//! and the way back. TESTING.md lists the cases. (All need `OK_TOSHINDEN2_PAK`.)
use super::*;
use crate::{brawl::Brawl, melee::Phase};
use sdk::Call;

/// What the match asked the engine for.
#[derive(Default)]
struct Heard {
    sounds: std::collections::BTreeSet<String>,
    /// Names of files that are not in the pak, and numbers that are none.
    bad: std::collections::BTreeSet<String>,
    music: Vec<Option<(String, f64)>>,
}

fn listen(path: std::ffi::OsString) -> Arc<Mutex<Heard>> {
    let heard = Arc::new(Mutex::new(Heard::default()));
    let all = heard.clone();
    let mut pak = Pak::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let names: std::collections::HashSet<String> = pak.names().unwrap().into_iter().collect();
    let mut last = (String::new(), vec![]);
    sdk::set_handler(move |call| {
        let mut h = all.lock().unwrap();
        let known = |h: &mut Heard, path: &str| {
            if !names.contains(path) {
                h.bad.insert(path.into());
            }
        };
        match call {
            Call::FileSize(path) | Call::FileRead { path, .. } => {
                if last.0 != path {
                    last = (path.into(), pak.read(path).unwrap_or_else(|e| panic!("{path}: {e:#}")));
                }
                match call {
                    Call::FileRead { from, len, .. } => {
                        let at = |n: u64| (n as usize).min(last.1.len());
                        Some(last.1[at(from)..at(from + u64::from(len))].to_vec())
                    }
                    _ => postcard::to_allocvec(&(last.1.len() as u64)).ok(),
                }
            }
            Call::SoundFile(s) => {
                known(&mut h, s.path);
                if !(0. ..=1.).contains(&s.volume) || s.speed <= 0. {
                    h.bad.insert(format!("{} at {} times {}", s.path, s.volume, s.speed));
                }
                h.sounds.insert(s.path.into());
                Some(vec![])
            }
            Call::MusicFile(m) => {
                known(&mut h, m.path);
                h.music.push(Some((m.path.into(), m.start)));
                Some(vec![])
            }
            Call::Music { .. } => {
                h.music.push(None);
                Some(vec![])
            }
            _ => Some(vec![]),
        }
    });
    heard
}
/// The first chooses `who`, in this color; all others go along.
fn choose(b: &mut Brawl, who: [usize; 4], color: usize) {
    let step = |b: &mut Brawl, pads: [u16; 4]| {
        for p in [[0; 4], pads] {
            assert!(b.choosing() && b.tick(p, &mut None).unwrap());
            b.draw([1280., 720.]).unwrap();
        }
    };
    // (they begin on the first four)
    for k in 0..4 {
        step(b, [0, 1, 2, 3].map(|i| if k < who[i] / 5 { pad::DOWN } else { 0 }));
        step(b, [0, 1, 2, 3].map(|i| if k < (who[i] % 5 + 5 - i) % 5 { pad::RIGHT } else { 0 }));
    }
    let buttons = [pad::CROSS, pad::CIRCLE, pad::SQUARE, pad::TRIANGLE];
    step(b, [0, 1, 2, 3].map(|i| buttons[(color + i) % 4]));
    assert!((0..100).any(|_| (b.tick([0; 4], &mut None).unwrap(), !b.choosing()).1), "no fight");
}

/// Every arena with four who were chosen, every fighter in every color, and nothing asked for that is not there.
#[test]
fn s1_every_arena_and_color() {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    let sounds = Mutex::new(std::collections::BTreeSet::new());
    std::thread::scope(|s| {
        for part in 0..3 {
            let (path, sounds) = (path.clone(), &sounds);
            s.spawn(move || {
                let heard = listen(path);
                for n in (part..15).step_by(3) {
                    let rule = if n % 2 == 0 { party::Rule::Free } else { party::Rule::Teams };
                    let setup = party::Setup { arena: n as u8 + 1, ..setup(rule, 4, 4, n as u32) };
                    assert!(setup.valid());
                    let mut b = Brawl::open(setup, None).unwrap();
                    let who = [n, (n + 4) % 15, (n + 8) % 15, (n + 12) % 15];
                    choose(&mut b, who, n);
                    let m = b.melee().unwrap();
                    assert_eq!([0, 1, 2, 3].map(|i| m.seats[i].guest.fighter().number), who);
                    let (mut dice, mut held) = (Dice(n as u32), [0; 4]);
                    for t in 0..1500 {
                        if t % 6 == 0 {
                            held = [0; 4]
                                .map(|_: u16| (dice.roll(0x1000) & dice.roll(0x1000)) as u16)
                                .map(|h| (h << 4) & !pad::START);
                        }
                        assert!(b.tick(held, &mut None).unwrap());
                        if t % 15 == 0 {
                            let size = [[1280., 720.], [2560., 1600.], [480., 320.], [720., 1280.]][t / 15 % 4];
                            assert!(!b.draw(size).unwrap().is_empty());
                        }
                    }
                }
                let h = heard.lock().unwrap();
                assert!(h.bad.is_empty(), "{:?}", h.bad);
                sounds.lock().unwrap().extend(h.sounds.iter().cloned());
            });
        }
    });
    let sounds = sounds.into_inner().unwrap();
    println!("{} sounds", sounds.len());
    assert!(sounds.len() > 60, "{sounds:?}");
}

/// The pause holds everything, the music goes on where it was, and the music is there only while they fight.
#[test]
fn s2_pause_and_music() {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    let heard = listen(path);
    let mut b = Brawl::open(party::Setup { arena: 3, ..setup(party::Rule::Free, 3, 2, 5) }, None).unwrap();
    // (Start stops nobody's choice, but chooses)
    choose(&mut b, [0, 1, 2, 3], 0);
    let go = |b: &mut Brawl, n: usize| (0..n).for_each(|_| assert!(b.tick([0; 4], &mut None).unwrap()));
    go(&mut b, 20);
    b.tick([pad::START, 0, 0, 0], &mut None).unwrap();
    assert!(!b.paused && heard.lock().unwrap().music.is_empty(), "before the fight");
    while !matches!(b.melee().unwrap().phase, Phase::Fight(_)) {
        go(&mut b, 1);
    }
    go(&mut b, 100);
    // the second player stops it, the first goes on
    b.tick([0, pad::START, 0, 0], &mut None).unwrap();
    assert!(b.paused);
    let hash = b.hash();
    go(&mut b, 50);
    assert_eq!(b.hash(), hash);
    b.draw([1280., 720.]).unwrap();
    b.tick([pad::START, 0, 0, 0], &mut None).unwrap();
    assert!(!b.paused);
    go(&mut b, 1);
    assert_ne!(b.hash(), hash);
    // (the computer's does not stop it)
    b.tick([0, 0, pad::START, 0], &mut None).unwrap();
    assert!(!b.paused);
    let m = std::mem::take(&mut heard.lock().unwrap().music);
    let [Some(a), None, Some(c)] = &m[..] else { panic!("{m:?}") };
    assert!(a.1 < 0.1 && a.0 == c.0 && (1.6..1.8).contains(&c.1), "{m:?}");
    // to the end of it all: on and off once for each round
    let mut rounds = 1;
    for _ in 0..80_000 {
        if !b.tick([0; 4], &mut None).unwrap() {
            break;
        }
        rounds = rounds.max(b.melee().unwrap().round);
    }
    assert!(b.melee().unwrap().phase == Phase::Over);
    let m = &heard.lock().unwrap().music;
    assert_eq!(m.len(), rounds as usize * 2 - 1, "{m:?}");
    assert!(m.last().unwrap().is_none() && m.iter().flatten().all(|m| m.1 < 0.1));
}
