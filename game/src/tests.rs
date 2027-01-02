//! The parts, and with `OK_TOSHINDEN2_PAK` the disc's program itself.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::{
    cpu::{Cpu, HOOK, Host, Then},
    gpu::Gpu,
    spu::Spu,
};
use kumite_pak::Pak;
use std::{
    cell::RefCell,
    fs::File,
    io::BufReader,
    sync::{Arc, Mutex},
};

mod original;
mod rules;
mod screen;

const BASE: u32 = 0x8001_0000;

/// A program of these instructions, which the hook after them ends.
fn cpu(code: &[u32]) -> Cpu {
    let mut exe = vec![0; 0x800];
    for (at, v) in [(0x10, BASE), (0x18, BASE), (0x1c, code.len() as u32 * 4 + 4), (0x30, 0x801f_fff0)] {
        exe[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    exe[..8].copy_from_slice(b"PS-X EXE");
    exe.extend(code.iter().chain(&[HOOK]).flat_map(|w| w.to_le_bytes()));
    Cpu::new(&exe).unwrap()
}
struct Stop;
impl Host for Stop {
    fn call(&mut self, _: &mut Cpu, _: u32) -> Result<Then> {
        Ok(Then::Wait)
    }
}

#[test]
fn runs_the_processor_and_the_vector_unit() {
    let mut c = cpu(&[
        0x2404_fffd, // li a0, -3
        0x2405_0004, // li a1, 4
        0x1000_0002, // b +2, and what follows it still runs
        0x0085_0018, // mult a0, a1
        0x2404_0000, // (jumped over)
        0x0000_1012, // mflo v0
        0x4884_4800, // mtc2 a0, IR1
        0x4885_5000, // mtc2 a1, IR2
        0x4aa0_0428, // SQR
        0x4803_c800, // mfc2 v1, MAC1
        0x4806_d000, // mfc2 a2, MAC2
    ]);
    c.run(&mut Stop).unwrap();
    assert_eq!([c.r[2] as i32, c.r[3] as i32, c.r[6] as i32], [-12, 9, 16]);
}

#[test]
fn draws_lists_as_the_console() {
    let mut c = cpu(&[]);
    let mut put = |at: u32, words: &[u32]| words.iter().enumerate().for_each(|(i, w)| c.set_u32(at + 4 * i as u32, *w));
    put(BASE + 0x160, &[0, 240 << 16 | 512, 0, 0, 0, 0, 1]);
    put(BASE + 0x180, &[0x0480_0000, 0x2000_00ff, 0, 8, 8 << 16]);
    // the lower picture, cleared to blue; the screen shows it
    put(BASE + 0x100, &[240 << 16, 240 << 16 | 512, 240 << 16, 0, 0, 0, 0xff00_0001]);
    put(BASE + 0x140, &[240 << 16, 240 << 16 | 512]);
    // a triangle and one too large to be drawn, then, inside (10, 20) to (29, 39), half of white over what is there
    let next = (BASE + 0x240) & 0xff_ffff;
    let triangles = [0x2000_00ff, 0, 8, 8 << 16, 0x2000_ff00, (-600i32 & 0x7ff) as u32, 600, 100 << 16];
    put(BASE + 0x200, &[0x0800_0000 | next]);
    put(BASE + 0x204, &triangles);
    put(BASE + 0x240, &[0x06ff_ffff, 0xe300_0000 | 260 << 10 | 10, 0xe400_0000 | 279 << 10 | 29]);
    put(BASE + 0x24c, &[0xe100_0000, 0x62ff_ffff, 0, 100 << 16 | 100]);
    let mut g = Gpu::default();
    g.show(&c, BASE + 0x140);
    g.target(&c, BASE + 0x100);
    g.list(&c, BASE + 0x200);
    let rgba = g.picture(1);
    let count = |rgb: [u8; 3]| rgba.as_chunks::<4>().0.iter().filter(|p| p[..3] == rgb).count();
    assert_eq!(g.size(), [512, 240]);
    assert!(g.changed() && !g.changed(), "a new picture, once");
    g.target(&c, BASE + 0x160);
    g.list(&c, BASE + 0x180);
    assert!(!g.changed(), "drawn where the screen is not");
    // rows of 8, 7 ... 1 pixels: the right and the lower side are not the triangle's
    assert_eq!((rgba[..4].to_vec(), count([255, 0, 0])), (vec![255, 0, 0, 255], 36));
    assert_eq!((count([0, 255, 0]), count([123, 123, 255])), (0, 400));
}

#[test]
fn enlarges_the_picture() {
    let mut c = cpu(&[]);
    for (i, v) in [(0, 1 << 16 | 2), (4, 1 << 16 | 2), (8, 0x7fff_001f)] {
        c.set_u32(BASE + 0x100 + i, v);
    }
    let mut g = Gpu::default();
    g.load(&c, [2, 1, 2, 1], BASE + 0x108);
    g.show(&c, BASE + 0x100);
    let (red, white) = ([255, 0, 0, 255], [255; 4]);
    assert_eq!(g.picture(1), [red, white].concat());
    assert_eq!(g.picture(2), [red, red, white, white].concat());
}

#[test]
fn plays_a_looped_sample() {
    let mut c = cpu(&[]);
    // every sample 0x7000: shift 0, no filter; it starts over at its end
    let mut block = [0x77; 16];
    block[..2].copy_from_slice(&[0, 7]);
    let mut spu = Spu::default();
    spu.write(0x1000, &block);
    for (port, v) in
        [(0, 0x3fff), (2, 0), (4, 0x1000), (6, 0x200), (8, 0x000f), (10, 0), (0x180, 0x3fff), (0x182, 0x3fff)]
    {
        c.set_u16(0x1f80_1c00 + port, v);
    }
    c.set_u16(0x1f80_1d88, 1);
    spu.keys(&mut c);
    let mut out = [[0.; 2]; 2000];
    spu.mix(&c, &mut out);
    assert!((out[1999][0] - 0.875).abs() < 0.01 && out[1999][1] == 0., "{:?}", out[1999]);
}

#[test]
fn keeps_the_rate_of_the_sound() {
    let (mut rate, mut next, mut out) = (Rate::default(), 0., vec![]);
    for wanted in [800, 0, 1, 1599, 800] {
        let more = |b: &mut [[f32; 2]]| {
            for f in b {
                *f = [next; 2];
                next += 1.;
            }
            Ok(())
        };
        out.extend(rate.turn(44_100. / 48_000., wanted, more).unwrap());
    }
    assert_eq!(out.len(), 3200 * 2);
    assert!(out[16..].windows(3).all(|w| (w[2] - w[0] - 0.918_75).abs() < 0.01), "even steps");
}

#[test]
fn presses_the_consoles_buttons() {
    assert_eq!(buttons(button::START | button::ATTACKS[2]), pad::START | pad::CROSS);
    assert_eq!(buttons(button::TARGET), buttons(button::SHOULDERS[0]));
    assert_eq!(buttons(0xffff).count_ones(), 13);
}

struct PakDisc(Files, RefCell<Pak<BufReader<File>>>);
impl Disc for PakDisc {
    fn find(&self, name: &str) -> Option<(u32, u32)> {
        self.0.find(name)
    }
    fn read(&self, sector: u32, count: u32) -> Vec<u8> {
        let (f, at) = self.0.list.iter().rev().find(|(_, at)| *at <= sector).unwrap();
        let data = self.1.borrow_mut().read(&format!("assets/{}", f.file)).unwrap();
        let from = ((sector - at) * 2048) as usize;
        data[from.min(data.len())..(from + count as usize * 2048).min(data.len())].to_vec()
    }
}

/// From the console's start through the menus into fights of two players who press anything, twice the same.
#[test]
fn the_original_plays_and_repeats() {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    let run = || {
        let mut pak = Pak::open(BufReader::new(File::open(&path).unwrap())).unwrap();
        let data: Catalog = serde_json::from_slice(&pak.read("assets/manifest.json").unwrap()).unwrap();
        let program = pak.read("assets/disc/SLUS_00.220").unwrap();
        let disc = PakDisc(Files::new(&data), RefCell::new(pak));
        let mut c = Console::new(&program, Box::new(disc), 100).unwrap();
        let (mut modes, mut seed, mut held, mut loud, mut hurt) = (vec![0], 7u32, [0; 2], 0f32, 0);
        let mut sound = [[0.; 2]; 735];
        let mut movie = 0;
        for beat in 0..16_000 {
            let fights = modes.last().unwrap() & mode::FIGHT != 0;
            if beat % 8 == 0 {
                for h in &mut held {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let pick = seed >> 16;
                    *h = if fights { 1 << (4 + pick % 12) } else { [pad::CROSS, 0, 0, 0][pick as usize % 4] };
                }
                // the third line of the title's menu: two players
                if *modes.last().unwrap() == mode::TITLE {
                    held = [if beat < 700 { [pad::DOWN, 0][beat / 8 % 2] } else { pad::CROSS }, 0];
                    if (520..700).contains(&beat) {
                        held[0] = 0;
                    }
                }
            }
            sound.fill([0.; 2]);
            c.beat(held, &mut sound).unwrap();
            movie += u32::from(c.movie().is_some());
            loud = sound.iter().fold(loud, |a, f| a.max(f[0].abs()));
            let now = c.cpu().u16(mode::AT);
            if now != *modes.last().unwrap() {
                modes.push(now);
            }
            hurt = hurt.max(c.cpu().u16(0x1f80_025c + 0xa0));
        }
        (modes, movie, loud, hurt, c.cpu().bytes(0, 0x20_0000).to_vec())
    };
    let (one, two) = std::thread::scope(|s| {
        let other = s.spawn(run);
        (run(), other.join().unwrap())
    });
    assert!(one == two, "the same buttons give the same game");
    let (modes, movie, loud, hurt, _) = one;
    assert!(modes.contains(&mode::TITLE) && modes.iter().any(|m| m & mode::FIGHT != 0), "{modes:x?}");
    assert_eq!(movie, 100);
    assert!(loud > 0.2 && hurt > 0, "{loud} {hurt}");
}

/// The fighters behind "?" are there from the start if the player wants them, and a fight's music goes on after a pause.
#[test]
fn unlocks_and_keeps_the_place_of_the_music() {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    let mut pak = Pak::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let list = pak.read("assets/manifest.json").unwrap();
    let data: Catalog = serde_json::from_slice(&list).unwrap();
    let lengths: serde_json::Value = serde_json::from_slice(&list).unwrap();
    for (i, track) in lengths["music"].as_array().unwrap().iter().enumerate().take(console::TRACKS.len() - 1) {
        // (the program's own table of the disc)
        let sectors = f64::from(console::TRACKS[i + 1] - console::TRACKS[i]);
        assert!((sectors / 75. - 2. - track["seconds"].as_f64().unwrap()).abs() < 0.05, "track {}", i + 2);
    }
    let program = pak.read("assets/disc/SLUS_00.220").unwrap();
    let mut c = Console::new(&program, Box::new(PakDisc(Files::new(&data), RefCell::new(pak))), 0).unwrap();
    let beats = |c: &mut Console, held: u16, n: u32| (0..n).for_each(|_| c.beat([held, 0], &mut []).unwrap());
    let mode = |c: &Console| c.cpu().u16(mode::AT);
    while mode(&c) != mode::TITLE {
        beats(&mut c, 0, 1);
    }
    assert_eq!(c.cpu().u16(0x1f80_004c), 0);
    c.unlock();
    beats(&mut c, 0, 300);
    assert_eq!(c.cpu().u16(0x1f80_004c), 2, "the title keeps it");
    let wait = |c: &Console| matches!(c.tune(), Some((Tune::Track(_), _)));
    for _ in 0..40 {
        beats(&mut c, pad::CROSS, 4);
        beats(&mut c, 0, 60);
        if wait(&c) {
            break;
        }
    }
    let track = c.tune().expect("the fight's music").0;
    beats(&mut c, 0, 300);
    beats(&mut c, pad::START, 4);
    beats(&mut c, 0, 60);
    assert!(c.tune().is_none(), "paused");
    beats(&mut c, pad::START, 4);
    beats(&mut c, 0, 60);
    assert_eq!(c.tune().map(|t| t.0), Some(track));
    assert!(c.tune_seconds() > 5., "from where it was: {}", c.tune_seconds());
}

#[test]
fn keeps_the_rows_even() {
    let (vertices, indices) = rows([10., 20., 400., 300.], 3, 4.);
    let v: Vec<f32> = vertices.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    // (place and place in the sheet, and the color) two vertices each
    let ends: Vec<_> = v.chunks(10).map(|v| (v[1], v[3] * 3.)).collect();
    let want = [(20., 0.5), (107.5, 0.5), (132.5, 1.5), (207.5, 1.5), (232.5, 2.5), (320., 2.5)];
    assert!(ends.iter().zip(want).all(|(a, b)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.001), "{ends:?}");
    assert_eq!((v[0], v[5]), (10., 410.));
    assert_eq!((ends.len(), indices.len()), (6, 5 * 6 * 4));
}

#[test]
fn a_room_carries_every_button() {
    for shoulder in [0, pad::L1, pad::R1, pad::L2, pad::R2] {
        for across in [0, pad::LEFT, pad::RIGHT] {
            for down in [0, pad::UP, pad::DOWN] {
                for attacks in 0..32u16 {
                    let held = shoulder | across | down | attacks >> 1 << 12 | (attacks % 2 * pad::START);
                    let sent = party::pack(held);
                    assert!(sent < 1 << 11, "{held:x}: {sent:x}");
                    assert_eq!(party::unpack(sent), held);
                }
            }
        }
    }
    (0..=u16::MAX).for_each(|sent| assert_eq!(party::unpack(sent) & 7, 0));
}

/// What two players' engines share: who is in, and each tick's pads and states.
#[derive(Default)]
struct Meeting {
    setup: Option<String>,
    guest: bool,
    ticks: Vec<[Option<(u16, u32)>; 2]>,
    left: bool,
    /// The options that each saved.
    saved: [Vec<u8>; 2],
    /// What both had in their match.
    options: [Option<Options>; 2],
    /// Where the host's music was started.
    music: Vec<f64>,
    /// Nobody else plays: the other pad stays free.
    alone: bool,
}

/// An engine with this pak for one of two players.
fn engine(path: std::ffi::OsString, seat: usize, meeting: Arc<Mutex<Meeting>>) {
    use sdk::{Call, Room};
    let mut pak = Pak::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let mut files = std::collections::HashMap::<String, Vec<u8>>::new();
    let mut tick = 0;
    sdk::set_handler(move |call| {
        let reply = |v: &Room| postcard::to_allocvec(v).ok();
        let mut file = |path: &str| files.entry(path.into()).or_insert_with(|| pak.read(path).unwrap()).clone();
        let mut m = meeting.lock().unwrap();
        match call {
            Call::FileSize(path) => postcard::to_allocvec(&(file(path).len() as u64)).ok(),
            Call::FileRead { path, from, len } => {
                let all = file(path);
                let at = |n: u64| (n as usize).min(all.len());
                Some(all[at(from)..at(from + u64::from(len))].to_vec())
            }
            Call::Random => postcard::to_allocvec(&(seat as u64 + 77)).ok(),
            Call::SaveRead(SAVE) if !m.saved[seat].is_empty() => Some(m.saved[seat].clone()),
            Call::SaveRead(_) => None,
            Call::MusicFile(file) if seat == 0 => {
                m.music.push(file.start);
                Some(vec![])
            }
            Call::SaveWrite { name: SAVE, data } => {
                m.saved[seat] = data.into();
                Some(vec![])
            }
            Call::RoomOpen { host, setup, .. } => {
                if host {
                    m.setup = Some(setup.into());
                } else {
                    m.guest = true;
                }
                Some(vec![])
            }
            Call::RoomState if m.left => reply(&Room::Failed("The other player left".into())),
            Call::RoomState => reply(&match &m.setup {
                Some(s) if m.guest => Room::Playing { seat: seat as u8, setup: s.clone() },
                _ => Room::Waiting { connected: 1 },
            }),
            Call::RoomAdvance { pad, hash } => {
                if m.ticks.len() <= tick {
                    m.ticks.resize(tick + 1, [None; 2]);
                }
                m.ticks[tick][seat] = Some((pad, hash));
                if m.alone {
                    m.ticks[tick][1 - seat] = Some((0, hash));
                }
                let [one, two] = m.ticks[tick];
                let all = one.zip(two).map(|(one, two)| [one.0, two.0, 0, 0]);
                tick += usize::from(all.is_some());
                postcard::to_allocvec(&all).ok()
            }
            Call::RoomLeave => {
                m.left = true;
                Some(vec![])
            }
            _ => Some(vec![]),
        }
    });
}

/// Two players meet by the title's own line, fight, and one leaves: all the time both programs are the same.
#[test]
fn two_players_meet_in_a_room() {
    meet(party::Rule::Duel, 2400);
}
/// And with two of the computer's.
#[test]
fn two_of_four_meet_in_a_room() {
    meet(party::Rule::Free, 2400);
}
fn meet(rule: party::Rule, ticks: usize) {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    // each has their own options and shoulder buttons
    let host: Options = [3, 6, 2, 3, 4, 1, 2, 1, 0, 0, 8, 7, 5, 4, 7, 7, 7, 7];
    let guest: Options = [1, 1, 1, 1, 1, 0, 0, 2, 1, 1, 10, 9, 6, 5, 4, 4, 4, 4];
    let saved = [host, guest].map(|o| serde_json::to_vec(&o).unwrap());
    let meeting = Arc::new(Mutex::new(Meeting { saved, ..Default::default() }));
    let play = |seat: usize| {
        engine(path.clone(), seat, meeting.clone());
        let mut g = Toshinden::open().unwrap();
        let tick = |g: &mut Toshinden, held: u16| {
            g.tick(&Input { pads: [held, 0, 0, 0], ..Default::default() }).unwrap();
        };
        let press = |g: &mut Toshinden, held: u16| [held, held, held, held, 0, 0].into_iter().for_each(|h| tick(g, h));
        let [_, _, cross, _] = button::ATTACKS;
        press(&mut g, button::START);
        (0..300).for_each(|_| tick(&mut g, 0));
        (0..2).for_each(|_| press(&mut g, button::UP));
        (0..20).for_each(|_| tick(&mut g, 0));
        assert_eq!((g.mode(), g.console.line()), (mode::TITLE, page::PARTY), "from the first line up to ours");
        press(&mut g, cross);
        assert_eq!(g.mode(), mode::OPTIONS);
        // to a host's room, or to join one; the rules are the host's
        (0..1 + seat).for_each(|_| press(&mut g, button::RIGHT));
        if seat == 0 {
            press(&mut g, button::DOWN);
            (0..rule as usize).for_each(|_| press(&mut g, button::RIGHT));
            press(&mut g, button::UP);
        }
        (0..if seat == 0 { 7 } else { 3 }).for_each(|_| press(&mut g, button::DOWN));
        press(&mut g, cross);
        let (mut modes, mut seed, mut held, mut fought) = (vec![], seat as u32 + 5, 0, false);
        while meeting.lock().unwrap().ticks.len() < ticks {
            // (a button would leave a room that still waits)
            if g.party.as_ref().is_some_and(|p| p.stalled > 0 || p.phase != Phase::Match) {
                std::thread::yield_now();
            } else {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if seed >> 29 == 0 {
                    held = 1 << (seed >> 16 & 15) & !(button::START | button::TAG | button::TARGET);
                }
            }
            tick(&mut g, held);
            if g.greeting == 0 && g.party.as_ref().is_some_and(|p| p.phase == Phase::Match) {
                meeting.lock().unwrap().options[seat] = Some(g.console.options());
            }
            fought |= g.brawl.as_ref().and_then(brawl::Brawl::melee).is_some_and(|m| m.ticks > 300);
            if modes.last() != Some(&g.mode()) {
                modes.push(g.mode());
            }
        }
        if seat == 0 {
            for _ in 0..2 {
                g.tick(&Input { keys: vec![(0, Key::Back)], ..Default::default() }).unwrap();
            }
        } else {
            while !meeting.lock().unwrap().left {
                tick(&mut g, 0);
            }
            tick(&mut g, 0);
        }
        assert!(g.party.as_ref().is_some_and(|p| p.phase == Phase::Setup), "the page again");
        assert_eq!(g.mode(), mode::OPTIONS);
        assert!(g.brawl.is_none());
        assert_eq!(fought, rule != party::Rule::Duel);
        modes
    };
    let modes = std::thread::scope(|s| {
        let other = s.spawn(|| play(1));
        [play(0), other.join().unwrap()]
    });
    let original = modes[0].contains(&mode::VERSUS) && modes[0].contains(&0x4220);
    assert_eq!(original, rule == party::Rule::Duel, "{modes:x?}");
    let m = meeting.lock().unwrap();
    let both: Vec<_> = m.ticks.iter().filter_map(|[a, b]| a.zip(*b)).collect();
    assert!(both.len() >= ticks - 1);
    assert!(both.iter().any(|(a, b)| a.0 != b.0));
    assert_eq!(both.iter().position(|(a, b)| a.1 != b.1), None, "the same on both");
    if original {
        let mut match_of_both = host;
        match_of_both[14..].copy_from_slice(&guest[10..14]);
        assert_eq!(m.options, [Some(match_of_both); 2], "the host's rules and everybody's own buttons");
    } else {
        let starts = &m.music;
        assert!(!starts.is_empty() && starts.iter().all(|s| *s < 0.1), "with each round: {starts:?}");
    }
}

#[test]
fn reads_the_discs_pictures() {
    let block = |x: u16, size: [u16; 2], data: &[u16]| {
        let head = [12 + 2 * data.len() as u16, 0, x, 0, size[0], size[1]];
        head.iter().chain(data).flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()
    };
    // four dots of two palettes' colors
    let mut file = [0x10u32, 8].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
    file.extend(block(0, [16, 2], &(0..32).map(|i| if i % 16 == 1 { 31 } else { 0 }).collect::<Vec<_>>()));
    file.extend(block(0, [1, 1], &[0x0010]));
    let t = hud::Tim::parse(&file).unwrap();
    assert_eq!((t.size, &t.texels[..], t.palettes.len()), ([4, 1], &[0, 1, 0, 0][..], 2));
    assert_eq!(t.rgba(Some(&t.palettes[1]))[..8], [0, 0, 0, 0, 255, 0, 0, 255]);
    (0..file.len()).for_each(|n| assert!(hud::Tim::parse(&file[..n]).is_err(), "{n}"));
}

fn setup(rule: party::Rule, fighters: u8, humans: u8, seed: u32) -> party::Setup {
    party::Setup { rule, fighters, humans, arena: 0, seed, all: true, options: None }
}

#[test]
fn everybody_chooses_a_fighter() {
    use brawl::Choice;
    let mut c = Choice::new(&setup(party::Rule::Free, 4, 2, 9), 15);
    c.tick([0; 4]);
    // up from the first row to the last, and both take the same
    c.tick([pad::UP, pad::LEFT, 0, 0]);
    c.tick([0; 4]);
    assert_eq!([c.picks[0].who, c.picks[1].who], [10, 0]);
    c.tick([pad::CROSS, pad::UP, 0, 0]);
    c.tick([0; 4]);
    c.tick([pad::DOWN, pad::CROSS, 0, 0]);
    assert_eq!([c.picks[0].who, c.picks[1].who], [10, 10], "who has chosen stays");
    assert!(c.picks[0].costume != c.picks[1].costume, "they differ");
    assert!(c.picks.iter().all(|p| p.ready && p.who < 15 && p.costume < 4));
    assert!(
        (0..4).all(|i| (0..i).all(|j| (c.picks[i].who, c.picks[i].costume) != (c.picks[j].who, c.picks[j].costume)))
    );
    assert!((0..100).any(|_| c.tick([0; 4]).0));
}

#[test]
fn a_setup_from_a_room_is_checked() {
    use party::Rule::*;
    for (rule, fighters, humans, good) in
        [(Free, 4, 1, true), (Free, 3, 3, true), (Free, 2, 2, false), (Free, 4, 5, false), (Free, 4, 0, false)]
            .into_iter()
            .chain([(Teams, 4, 4, true), (Teams, 3, 2, false), (Duel, 2, 2, true), (Duel, 2, 1, false)])
    {
        assert_eq!(setup(rule, fighters, humans, 0).valid(), good, "{rule:?} {fighters} {humans}");
    }
    assert!(!party::Setup { arena: 16, ..setup(Free, 4, 2, 0) }.valid());
}

/// The pak's fighters, if there is one: `who`.
fn fighters(who: &[usize]) -> Option<Vec<Arc<ok_toshinden2_fight::Fighter>>> {
    let path = std::env::var_os("OK_TOSHINDEN2_PAK")?;
    let mut pak = Pak::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let all: ok_toshinden2_fight::Manifest =
        serde_json::from_slice(&pak.read("assets/manifest.json").unwrap()).unwrap();
    let mut one = |n: &usize| {
        let file = pak.read(&format!("assets/{}", all.fighters[*n].file)).unwrap();
        Arc::new(ok_toshinden2_fight::Fighter::read(&all, *n, &file).unwrap())
    };
    Some(who.iter().map(&mut one).collect())
}

fn rules_hold(m: &melee::Melee) {
    for (i, s) in m.seats.iter().enumerate() {
        let (at, life) = (s.guest.position(), s.health(&m.seats));
        assert!(at.is_finite() && (0..=10000).contains(&life), "{i}: {at} {life}");
        assert!(s.out.is_some() || at.x.abs().max(at.z.abs()) < melee::EDGE + 1., "{i} at {at} in {:?}", m.phase);
        assert!(m.foes(i, s.target) || m.seats.len() < 2, "{i} is after a friend");
        assert!((0. ..=1.).contains(&s.guest.power()));
        if let Some(j) = s.holds {
            assert_eq!(m.seats[j].held, Some(i));
        }
        if let Some(j) = s.held {
            assert_eq!(m.seats[j].holds, Some(i));
        }
    }
    assert!((m.axis.length() - 1.).abs() < 0.01 && m.wins.iter().all(|w| *w <= melee::GOAL));
}

/// Whole matches of the computer's fighters, and of buttons pressed at random, by every rule.
fn brawl(teams: bool, who: [usize; 4], count: usize, humans: usize, seed: u32) {
    let Some(all) = fighters(&who[..count]) else { return };
    let mut games = [0, 1].map(|_| melee::Melee::new(&all, humans, teams));
    let mut ends = std::collections::HashSet::new();
    let (mut seed, mut held, mut blows) = (seed, [0u16; 4], 0);
    for tick in 0..80_000 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        if seed >> 29 == 0 {
            held[(seed >> 8 & 3) as usize] =
                (seed >> 12) as u16 & !pad::START & party::unpack((seed >> 17) as u16 & 0x7ff);
        }
        let life: i32 = games[0].seats.iter().map(|s| s.health(&games[0].seats)).sum();
        games.iter_mut().for_each(|m| m.tick(held));
        let m = &games[0];
        blows += usize::from(m.seats.iter().map(|s| s.health(&m.seats)).sum::<i32>() < life);
        rules_hold(m);
        if let melee::Phase::Down(0, end) = m.phase {
            ends.insert(format!("{end:?}"));
        }
        if tick % 16 == 0 {
            assert_eq!(games[0].hash(), games[1].hash(), "tick {tick}");
        }
        if m.phase == melee::Phase::Over {
            let best = m.wins.iter().max().unwrap();
            assert!(*best == melee::GOAL || m.round == 9);
            println!("{count} fighters, {humans} at random: {tick} ticks, {} rounds, {ends:?}, {blows} blows", m.round);
            assert!(blows > 20, "nobody fights");
            return;
        }
    }
    panic!("no end: {:?} in round {}", games[0].phase, games[0].round);
}

#[test]
fn four_fight_for_themselves() {
    brawl(false, [0, 5, 8, 11], 4, 0, 1);
}
#[test]
fn two_fight_two() {
    brawl(true, [1, 2, 6, 14], 4, 0, 2);
}
#[test]
fn three_fight_with_any_buttons() {
    brawl(false, [3, 10, 12, 0], 3, 3, 3);
}
#[test]
fn teams_fight_with_any_buttons() {
    brawl(true, [4, 7, 9, 13], 4, 2, 4);
}

/// Numbers without a pattern, the same each time.
struct Dice(u32);
impl Dice {
    fn roll(&mut self, of: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % of
    }
}

#[test]
fn any_buttons_and_rooms_on_the_page() {
    use sdk::{Call, Room};
    for (seed, more) in (0..8).flat_map(|s| [(s, true), (s, false)]) {
        let (mut rooms, mut saved) = (Dice(seed), None::<Vec<u8>>);
        sdk::set_handler(move |call| match call {
            Call::Random => postcard::to_allocvec(&u64::from(rooms.roll(1 << 24))).ok(),
            Call::SaveRead(_) => saved.clone(),
            Call::SaveWrite { data, .. } => {
                saved = Some(data.to_vec());
                // (or what something else left there)
                if rooms.roll(4) == 0 {
                    let at = rooms.roll(data.len() as u32) as usize;
                    saved.as_mut()?[at] = rooms.roll(256) as u8;
                }
                Some(vec![])
            }
            Call::RoomOpen { .. } if rooms.roll(5) == 0 => None,
            Call::RoomOpen { .. } => Some(vec![]),
            Call::RoomState => {
                let n = |r: &mut Dice| r.roll(7);
                let rule = ["Free", "Teams", "Duel", "Other"][rooms.roll(4) as usize];
                let setup = format!(
                    "{{\"rule\":\"{rule}\",\"fighters\":{},\"humans\":{},\"arena\":{},\"seed\":1,\"all\":true}}",
                    n(&mut rooms),
                    n(&mut rooms),
                    rooms.roll(20)
                );
                let room = match rooms.roll(40) {
                    0 => Room::Failed("No such room".into()),
                    1 => Room::Playing { seat: rooms.roll(4) as u8, setup },
                    2 => Room::Playing { seat: 0, setup: setup[..rooms.roll(setup.len() as u32) as usize].into() },
                    n => Room::Waiting { connected: (n % 4) as u8 },
                };
                postcard::to_allocvec(&room).ok()
            }
            _ => None,
        });
        let (mut party, mut dice, mut begun) = (party::Party::new(true, more), Dice(seed + 100), 0);
        for _ in 0..20_000 {
            let held = if dice.roll(50) == 0 { 0x5a50 } else { 1 << dice.roll(16) & 0xfff8 };
            let held = if dice.roll(2) == 0 { 0 } else { held as u16 };
            match party.tick(held, &sdk::Input::default()) {
                party::News::None => {}
                party::News::Begin => {
                    assert!(party.setup.valid(), "{:?}", party.setup);
                    assert!(more || party.setup.rule == party::Rule::Duel);
                    begun += 1;
                    party.close("");
                }
                party::News::Leave => party = party::Party::new(true, more),
            }
            let (lines, _) = party.page();
            assert!(!lines.is_empty());
        }
        assert!(begun > 0, "no match in all that");
    }
}

#[test]
fn damaged_pictures_are_refused() {
    // (one of 4 bits with two palettes)
    let word = |n: u32| n.to_le_bytes();
    let half = |n: u16| n.to_le_bytes();
    let mut whole = [word(0x10), word(8), word(12 + 64)].concat();
    whole.extend([0, 480, 16, 2].map(half).concat());
    whole.extend([0x42; 64]);
    whole.extend(word(12 + 32));
    whole.extend([320, 0, 4, 4].map(half).concat());
    whole.extend([0x21; 32]);
    let tim = hud::Tim::parse(&whole).unwrap();
    assert_eq!((tim.size, tim.palettes.len()), ([16, 4], 2));
    let mut dice = Dice(5);
    for n in 0..20_000 {
        let mut bad = whole.clone();
        for _ in 0..=dice.roll(4) {
            // (mostly its heads)
            let at = [dice.roll(24), 84 + dice.roll(12), dice.roll(whole.len() as u32)][n % 3] as usize;
            bad[at] = dice.roll(256) as u8;
        }
        bad.truncate(whole.len() - (dice.roll(3) == 0) as usize * dice.roll(whole.len() as u32) as usize);
        if let Ok(t) = hud::Tim::parse(&bad) {
            let rgba = t.rgba(t.palettes.first().map(|p| &p[..]));
            assert_eq!(rgba.len(), 4 * t.size[0] * t.size[1]);
        }
    }
}

/// The arenas' lights are where the program had them in its own fights, and what moves in them does.
#[test]
fn arenas_live() {
    use crate::arena::Arena;
    use glam::Vec3;
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    let mut pak = Pak::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let data: ok_toshinden2_fight::Manifest =
        serde_json::from_slice(&pak.read("assets/manifest.json").unwrap()).unwrap();
    let program = pak.read("assets/disc/SLUS_00.220").unwrap();
    let mut open = |n: usize| {
        let a = &data.arenas[n];
        let textures = ["F0", "F1"].map(|f| pak.read(&format!("assets/disc/{0}/{0}_{f}.TIM", a.id)).unwrap());
        let image = pak.read(&format!("assets/{}", a.texture)).unwrap();
        let image = image::load_from_memory(&image).unwrap().into_rgba8();
        (Arena::new(&program, n, &textures, &a.tiles).unwrap(), image)
    };
    let moving = [0, 1, 2, 3, 4, 5, 6, 8, 12, 14];
    for (n, arena) in data.arenas.iter().enumerate().take(15) {
        let (mut a, image) = open(n);
        assert_eq!(a.picture().is_some(), moving.contains(&n), "arena {n}");
        let Some(looks) = a.picture().cloned() else { continue };
        assert!(looks.width().max(looks.height()) <= 4096, "arena {n}: {:?}", looks.dimensions());
        // every look is in the picture, and differs from the one before
        let size = [image.width(), image.height()];
        let mut tiles = vec![];
        for t in &arena.tiles {
            let uv = |dx: usize, dy: usize| {
                [((t[7] + dx) as f32 + 0.5) / size[0] as f32, ((t[8] + dy) as f32 + 0.5) / size[1] as f32]
            };
            let corners = [uv(0, 0), uv(t[5] - 1, 0), uv(t[5] - 1, t[6] - 1)];
            tiles.extend(a.moved(corners, size).map(|(i, at)| (i, at, [t[5], t[6]])));
        }
        let mut changed = 0;
        for _ in 0..1207 {
            changed += usize::from(a.tick(1).unwrap());
            for (i, at, size) in &tiles {
                let [u, v] = a.now(*i, at[0]);
                let end = a.now(*i, at[2]);
                let wide = [(end[0] - u) * looks.width() as f32, (end[1] - v) * looks.height() as f32];
                assert!(u > 0. && v > 0. && end[0] < 1. && end[1] < 1., "arena {n}");
                assert!((0..2).all(|k| (wide[k] - size[k] as f32 + 1.).abs() < 0.1), "arena {n}: {wide:?} {size:?}");
            }
        }
        assert!(changed > 20, "arena {n}: {changed}");
        println!("arena {n}: {:?}, {changed} changes", looks.dimensions());
    }
    let near = |a: Vec3, b: [i32; 3]| (a * 4096. - Vec3::from(b.map(|v| v as f32))).abs().max_element() < 3.;
    for (n, want) in [
        (8, [[1860, 3138, 1861], [0, 4096, 0], [0, 4096, 0]]),
        (4, [[0, 1403, 3848], [2047, 2896, -2047], [-2048, 2896, -2047]]),
        (1, [[3578, 1925, 509], [4096, 0, 0], [-1403, 0, -3848]]),
    ] {
        let (a, _) = open(n);
        if n == 4 {
            let floor = (a.walls.on(Vec3::Y) * 255. - Vec3::new(109., 109., 138.)).abs();
            assert!(floor.max_element() < 2., "{floor}");
        }
        for (light, want) in a.fighters.lights.iter().zip(want) {
            assert!(near(light.0, want), "arena {n}: {light:?} {want:?}");
        }
    }
    // Master's lights the floor up for a while, and turns one of its lights
    let (mut a, _) = open(12);
    let calm = a.walls;
    // (the color of its floor in the program's own drawing lists)
    let floor = (calm.on(Vec3::Y) * 255. - Vec3::new(89., 159., 255.)).abs();
    assert!(floor.max_element() < 2., "{floor}");
    let all: Vec<_> = (0..600).map(|_| (a.tick(1).unwrap(), a.walls.ambient.x).1).collect();
    assert!((calm.ambient.x - 384. / 4096.).abs() < 1e-6 && all.contains(&(1280. / 4096.)), "{calm:?}");
    assert!(a.fighters.lights[0].0.y < -0.99 && a.walls.lights[0].0.y > 0.99, "from below, and from above");
}

/// What was set on the options page stays when the program restarts, and is there the next time; not so in a room.
#[test]
fn options_stay() {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    let meeting = Arc::<Mutex<Meeting>>::default();
    engine(path, 0, meeting.clone());
    let mut g = Toshinden::open().unwrap();
    let tick = |g: &mut Toshinden, held: u16, keys: &[(u8, Key)]| {
        g.tick(&Input { pads: [held, 0, 0, 0], keys: keys.to_vec(), ..Default::default() }).unwrap();
    };
    let press =
        |g: &mut Toshinden, held: u16| [held, held, held, held, 0, 0, 0, 0].iter().for_each(|&h| tick(g, h, &[]));
    let wait = |g: &mut Toshinden| (0..300).for_each(|_| tick(g, 0, &[]));
    let [_, _, cross, circle] = button::ATTACKS;
    press(&mut g, button::START);
    wait(&mut g);
    let plain = g.console.options();
    (0..3).for_each(|_| press(&mut g, button::UP));
    assert_eq!((g.mode(), g.console.line()), (mode::TITLE, page::SETTINGS));
    press(&mut g, cross);
    wait(&mut g);
    assert_eq!(g.mode(), mode::OPTIONS);
    for _ in 0..12 {
        (0..4).for_each(|_| tick(&mut g, button::RIGHT, &[]));
        (0..12).for_each(|_| tick(&mut g, 0, &[]));
        (0..4).for_each(|_| tick(&mut g, button::DOWN, &[]));
        (0..12).for_each(|_| tick(&mut g, 0, &[]));
    }
    let set = g.console.options();
    assert_eq!(plain.iter().zip(&set).filter(|(a, b)| a != b).count(), 12, "{plain:?} {set:?}");
    let driver = |g: &Toshinden| (g.console.cpu().u32(0x801c_b494), g.console.cpu().u16(0x801e_b44c));
    // (the page tells the sound driver at its exit)
    press(&mut g, cross);
    wait(&mut g);
    let mono = driver(&g);
    assert!(g.at_title() && g.mode() != mode::TITLE && mono == (1, 1), "{:x} {mono:?}", g.mode());
    // by our pages, from the title as the options leave it, too; by the Back key, and the next time
    let second = |g: &mut Toshinden, held: u16| {
        [held, held, held, held, 0, 0].into_iter().for_each(|h| {
            g.tick(&Input { pads: [0, h, 0, 0], ..Default::default() }).unwrap();
        });
    };
    for line in [page::ENDINGS, page::PARTY] {
        g.console.choose_line(line);
        // (by the second pad, which the title takes too)
        second(&mut g, cross);
        assert_eq!(
            (g.mode(), g.endings.is_some(), g.party.is_some()),
            (mode::OPTIONS, line == page::ENDINGS, line == page::PARTY)
        );
        press(&mut g, circle);
        wait(&mut g);
        assert_eq!((g.mode(), g.console.options()), (mode::TITLE, set));
    }
    g.console.choose_line(0);
    press(&mut g, cross);
    wait(&mut g);
    assert_eq!(g.mode(), 0x110, "the choice of a fighter");
    tick(&mut g, 0, &[(0, Key::Back)]);
    wait(&mut g);
    assert_eq!((g.mode(), g.console.options(), driver(&g)), (mode::TITLE, set, mono));
    let saved = meeting.lock().unwrap().saved[0].clone();
    assert_eq!(serde_json::from_slice::<Options>(&saved).unwrap(), set);
    let mut next = Toshinden::open().unwrap();
    press(&mut next, button::START);
    wait(&mut next);
    assert_eq!((next.mode(), next.console.options(), driver(&next)), (mode::TITLE, set, mono));
    // what a broken file says is not taken
    next.options = Some([99; 18]);
    next.reset().unwrap();
    assert_eq!(next.console.options(), plain);
    // in a room all have the host's
    next.options = Some(set);
    let mut party = Party::new(true, true);
    party.meet();
    next.party = Some(party);
    next.begin().unwrap();
    assert_eq!((next.mode(), next.console.options()), (mode::VERSUS, plain));
    next.party.as_mut().unwrap().setup.options = Some(set);
    next.begin().unwrap();
    assert_eq!((next.mode(), next.console.options()), (mode::VERSUS, set));
}

/// A demonstration, and a stopped fight's own menu: its options are kept as well, and RESET ends a room's match.
#[test]
fn a_stopped_fight_has_a_menu() {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    engine(path, 0, Arc::new(Mutex::new(Meeting { alone: true, ..Default::default() })));
    let mut g = Toshinden::open().unwrap();
    let tick = |g: &mut Toshinden, held: u16| {
        g.tick(&Input { pads: [held, 0, 0, 0], ..Default::default() }).unwrap();
    };
    let press = |g: &mut Toshinden, held: u16| {
        (0..4).for_each(|_| tick(g, held));
        (0..40).for_each(|_| tick(g, 0));
    };
    let [_, _, cross, _] = button::ATTACKS;
    let fight = |g: &mut Toshinden| {
        for _ in 0..60 {
            if g.mode() & mode::FIGHT != 0 {
                break;
            }
            press(g, cross);
        }
        (0..400).for_each(|_| tick(g, 0));
        press(g, button::START);
        assert_eq!(g.console.cpu().u16(mode::PAUSED), 1, "{:x}", g.mode());
    };
    press(&mut g, button::START);
    // a demonstration's music ends with it: the drive reads the title
    for _ in 0..1500 {
        if g.console.tune().is_some() {
            break;
        }
        tick(&mut g, 0);
    }
    (0..60).for_each(|_| tick(&mut g, 0));
    assert!(g.console.tune().is_some() && !g.at_title());
    press(&mut g, button::START);
    (0..200).for_each(|_| tick(&mut g, 0));
    assert!(g.console.tune().is_none() && g.at_title());
    g.console.choose_line(0);
    fight(&mut g);
    let plain = g.console.options();
    press(&mut g, button::DOWN);
    press(&mut g, button::START);
    press(&mut g, button::RIGHT);
    let set = g.console.options();
    assert!(plain != set && g.options == Some(set), "{set:?}");
    press(&mut g, button::START);
    // RESET, YES
    let reset = [button::DOWN, button::DOWN, button::START, button::DOWN, button::START];
    reset.into_iter().for_each(|b| press(&mut g, b));
    for _ in 0..1200 {
        if g.at_title() {
            break;
        }
        tick(&mut g, 0);
    }
    tick(&mut g, 0);
    assert!(g.at_title() && g.console.options() == set, "{:x}", g.mode());

    let mut party = Party::new(true, true);
    party.meet();
    g.party = Some(party);
    g.begin().unwrap();
    // (the second player's choice runs out of time)
    for _ in 0..3000 {
        if g.mode() & mode::FIGHT != 0 {
            break;
        }
        press(&mut g, cross);
    }
    fight(&mut g);
    reset.into_iter().for_each(|b| press(&mut g, b));
    for _ in 0..1200 {
        if g.party.as_ref().is_some_and(|p| p.phase == Phase::Setup) {
            break;
        }
        tick(&mut g, 0);
    }
    assert_eq!((g.mode(), g.party.as_ref().map(|p| p.phase)), (mode::OPTIONS, Some(Phase::Setup)));
}

/// Every fighter's ending and the credits can be seen from the title, and lead back to their page.
#[test]
fn all_endings_are_open() {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    engine(path, 0, Arc::default());
    let mut g = Toshinden::open().unwrap();
    let tick = |g: &mut Toshinden, held: u16| {
        g.tick(&Input { pads: [held, 0, 0, 0], ..Default::default() }).unwrap();
    };
    let press = |g: &mut Toshinden, held: u16| [held, held, held, held, 0, 0].into_iter().for_each(|h| tick(g, h));
    let [_, _, cross, circle] = button::ATTACKS;
    press(&mut g, button::START);
    (0..300).for_each(|_| tick(&mut g, 0));
    press(&mut g, button::UP);
    assert_eq!((g.mode(), g.console.line()), (mode::TITLE, page::ENDINGS));
    press(&mut g, cross);
    let plays = |g: &Toshinden| g.endings.as_ref().map(|e| e.plays.is_some());
    assert_eq!((g.mode(), plays(&g)), (mode::OPTIONS, Some(false)));
    let mut tunes = std::collections::HashSet::new();
    for n in 0..16 {
        press(&mut g, cross);
        (0..120).for_each(|_| tick(&mut g, 0));
        assert_eq!((g.mode(), plays(&g)), (if n < 15 { 0x6920 } else { 0x6800 }, Some(true)), "{n}");
        tunes.insert(format!("{:?}", g.console.tune().expect("its music").0));
        // one to its end, the others as a player leaves them
        for _ in 0..if n == 14 { 6000 } else { 0 } {
            if plays(&g) == Some(true) {
                tick(&mut g, 0);
            }
        }
        press(&mut g, if n == 14 { 0 } else { circle });
        assert_eq!((g.mode(), plays(&g)), (mode::OPTIONS, Some(false)), "{n}");
        press(&mut g, button::DOWN);
    }
    assert_eq!(tunes.len(), 16);
    press(&mut g, cross);
    let title = |g: &Toshinden| (g.mode(), g.console.line(), g.endings.is_some(), g.party.is_some());
    (0..200).for_each(|_| tick(&mut g, 0));
    assert_eq!(title(&g), (mode::TITLE, page::ENDINGS, false, false));
    // and so does the page for matches
    press(&mut g, button::UP);
    press(&mut g, cross);
    assert!(g.party.is_some());
    press(&mut g, circle);
    (0..200).for_each(|_| tick(&mut g, 0));
    assert_eq!(title(&g), (mode::TITLE, page::PARTY, false, false));
}
