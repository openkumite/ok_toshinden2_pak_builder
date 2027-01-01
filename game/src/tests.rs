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
                    let held = shoulder | across | down | attacks >> 1 << 12 | attacks % 2 * pad::START;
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
            Call::SaveRead(_) => None,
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
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return };
    const TICKS: usize = 2400;
    let meeting = Arc::new(Mutex::new(Meeting::default()));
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
        press(&mut g, button::UP);
        (0..20).for_each(|_| tick(&mut g, 0));
        assert_eq!((g.mode(), g.console.line()), (mode::TITLE, page::LINE), "from the first line up to ours");
        press(&mut g, cross);
        assert_eq!(g.mode(), mode::OPTIONS);
        if seat == 1 {
            press(&mut g, cross);
        }
        (0..4 - seat).for_each(|_| press(&mut g, button::DOWN));
        press(&mut g, cross);
        let (mut modes, mut seed, mut held) = (vec![], seat as u32 + 5, 0);
        while meeting.lock().unwrap().ticks.len() < TICKS {
            if g.party.as_ref().is_some_and(|p| p.stalled > 0) {
                std::thread::yield_now();
            } else {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if seed >> 29 == 0 {
                    held = 1 << (seed >> 16 & 15) & !(button::START | button::TAG | button::TARGET);
                }
            }
            tick(&mut g, held);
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
        modes
    };
    let modes = std::thread::scope(|s| {
        let other = s.spawn(|| play(1));
        [play(0), other.join().unwrap()]
    });
    assert!(modes[0].contains(&mode::VERSUS) && modes[0].contains(&0x4220), "{modes:x?}");
    let m = meeting.lock().unwrap();
    let both: Vec<_> = m.ticks.iter().filter_map(|[a, b]| a.zip(*b)).collect();
    assert!(both.len() >= TICKS - 1);
    assert!(both.iter().any(|(a, b)| a.0 != b.0));
    assert_eq!(both.iter().position(|(a, b)| a.1 != b.1), None, "the same on both");
}
