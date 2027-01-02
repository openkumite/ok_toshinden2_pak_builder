//! The disc's own program on the engine: what it asked the console's libraries for (the disc drive, the GPU, the sound
//! chip, the pads, the screen's beat) is done here instead.
use crate::{
    cpu::{Cpu, HOOK, Host, Then},
    gpu::Gpu,
    page,
    spu::{self, Spu},
};
use anyhow::{Context, Result};

/// The disc: a sector has 2048 bytes.
pub trait Disc {
    /// The first sector and the size of a file (`TIM/FONT0.TIM`).
    fn find(&self, name: &str) -> Option<(u32, u32)>;
    fn read(&self, sector: u32, count: u32) -> Vec<u8>;
}

/// Sectors of silence before an audio track.
const GAP: u32 = 150;
/// The first sector of each audio track from the second on, and where one after the last would begin: the program has
/// the USA disc's places in its code.
pub const TRACKS: [u32; 18] = {
    let lengths = [
        14432, 14776, 13543, 14797, 13888, 14553, 13379, 14382, 13959, 14099, 14324, 14140, 19424, 14566, 19888, 13925,
        14548,
    ];
    let mut starts = [47_633 + GAP; 18];
    let mut i = 0;
    while i < 17 {
        starts[i + 1] = starts[i] + lengths[i] + GAP;
        i += 1;
    }
    starts
};

/// What the drive plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tune {
    /// An audio track's number.
    Track(usize),
    /// A channel of a stream: the sector it starts at.
    Stream { sector: u32, channel: u8 },
}

/// The pad's buttons as the console has them.
pub mod pad {
    pub const START: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const RIGHT: u16 = 1 << 5;
    pub const DOWN: u16 = 1 << 6;
    pub const LEFT: u16 = 1 << 7;
    pub const L2: u16 = 1 << 8;
    pub const R2: u16 = 1 << 9;
    pub const L1: u16 = 1 << 10;
    pub const R1: u16 = 1 << 11;
    pub const TRIANGLE: u16 = 1 << 12;
    pub const CIRCLE: u16 = 1 << 13;
    pub const CROSS: u16 = 1 << 14;
    pub const SQUARE: u16 = 1 << 15;
}

/// The program's modes of the endings.
mod ending {
    pub const LOADS: u16 = 0x2900;
    pub const PLAYS: u16 = 0x6920;
    pub const CREDITS: u16 = 0x6800;
}
mod at {
    pub const INTERRUPTS: u32 = 0x8015_6a78;
    /// Plays an effect: its number, its voice.
    pub const EFFECT: u32 = 0x8018_9a64;
    pub const PADS: u32 = 0x8015_5f58;
    pub const PAD_DATA: [u32; 2] = [0x801e_2934, 0x801e_2956];
    pub const GLOBALS: u32 = 0x1f80_0000;
    /// The next number of the system's `rand`.
    pub const SEED: u32 = 0x8000_9010;
    /// Where the next sound data goes, in 8 bytes.
    pub const SOUND_TO: u32 = 0x801c_7f54;
    /// How many of the title's codes for hidden fighters were entered.
    pub const CODES: u32 = 0x1f80_004c;
    /// Set the sound library and the driver to stereo or mono.
    pub const STEREO: u32 = 0x8019_5db4;
    pub const MONO: u32 = 0x8019_5da0;
    pub const SOUND_TYPE: u32 = 0x8018_86a4;
    pub const TERMINATOR: u32 = 0x1c_5ec8;
    /// The GPU's kind and, 4 bytes on, the size of its memory: `ResetGraph` finds them out.
    pub const GRAPH: u32 = 0x801c_5e0c;
}

/// What the options page sets: where, and its least and highest value.
const OPTIONS: [(u32, u16, u16); 18] = [
    (0x1f80_0108, 1, 3), // bouts to win
    (0x1f80_010a, 0, 7), // difficulty
    (0x1f80_010e, 0, 2), // time
    (0x1f80_0110, 0, 5), // life
    (0x1f80_0112, 0, 5),
    (0x1f80_0114, 0, 2), // defense
    (0x1f80_0116, 0, 2),
    (0x1f80_011c, 0, 3), // camera
    (MONO, 0, 1),
    (0x1f80_0122, 0, 1),  // player select
    (0x801a_03cc, 4, 10), // what R1, R2, L1 and L2 do
    (0x801a_03ce, 4, 10),
    (0x801a_03d0, 4, 10),
    (0x801a_03d2, 4, 10),
    (0x801a_03d4, 4, 10),
    (0x801a_03d6, 4, 10),
    (0x801a_03d8, 4, 10),
    (0x801a_03da, 4, 10),
];
const MONO: u32 = 0x1f80_011e;
/// The values of the options page; the last ones are what each player's shoulder buttons do.
pub type Options = [u16; OPTIONS.len()];
pub const LAYOUT: usize = 4;
pub const LAYOUTS: usize = OPTIONS.len() - 2 * LAYOUT;

/// The library functions done here.
const HOOKS: [u32; 38] = [
    // the system's
    0xa0,
    0xb0,
    0xc0,
    0x8018_9d6c,
    0x8018_9e44, // the screen's beat, interrupts, the pads
    0x8019_504c,
    0x8019_5bbc,
    0x8019_9270,
    0x8019_9290, // the vector unit
    0x8019_084c, // the GPU
    0x8018_bbe4,
    0x8018_bfe8,
    0x8018_c084,
    0x8018_c218,
    0x8018_c2ac,
    0x8018_c4f0,
    0x8018_c5e8,
    0x8018_c65c,
    0x8018_c758,
    0x8018_2ab4, // the drive
    0x8019_0ab0,
    0x8019_0ad0,
    0x8019_0b08,
    0x8019_0b38,
    0x8019_0c80,
    0x8019_0dbc,
    0x8019_0f58,
    0x8019_0f9c,
    0x8019_0fbc,
    0x8019_3398,
    0x8019_35cc, // the sound chip
    0x8019_6b94,
    0x8019_7e78,
    0x8019_7fa0, // the opening movie, sound banks as they are read
    0x8017_f6e8,
    0x8017_fef0,
    0x8018_00ac, // messages
    0x8019_3388,
];

/// A sound bank read in parts.
#[derive(Default)]
struct Parts {
    sector: u32,
    left: u32,
    buffers: [u32; 2],
}

struct Machine {
    disc: Box<dyn Disc>,
    gpu: Gpu,
    spu: Spu,
    beat: u32,
    /// The beat `VSync` returned at last.
    synced: u32,
    /// Where the drive is, and its mode.
    sector: u32,
    channel: u8,
    /// The beat of the last read.
    read: u32,
    /// The opening movie ends at once.
    skip: bool,
    tune: Option<(Tune, u32)>,
    parts: Parts,
    /// Beats the opening movie has, and those it has played.
    movie_length: u32,
    movie: Option<u32>,
    pads: [u16; 2],
}

fn decimal(b: u8) -> u32 {
    u32::from(b >> 4) * 10 + u32::from(b & 15)
}
fn coded(v: u32) -> u8 {
    (v / 10 * 16 + v % 10) as u8
}
/// Minutes, seconds and sectors as the drive counts them.
fn place(sector: u32) -> [u8; 3] {
    let t = sector + 150;
    [coded(t / 4500), coded(t / 75 % 60), coded(t % 75)]
}

impl Machine {
    fn at(cpu: &Cpu, p: u32) -> u32 {
        let [m, s, f] = [0, 1, 2].map(|i| decimal(cpu.u8(p + i)));
        ((m * 60 + s) * 75 + f).saturating_sub(150)
    }
    fn command(&mut self, cpu: &mut Cpu, command: u8, param: u32, result: u32) {
        let mut reply = [2, 0, 0, 0, 0, 0, 0, 0];
        match command {
            2 | 0x15 | 0x16 if param != 0 => self.sector = Self::at(cpu, param),
            3 => {
                if param != 0 && cpu.u32(param) != 0 {
                    self.sector = Self::at(cpu, param);
                }
                let after = TRACKS.iter().take_while(|&&t| t <= self.sector + GAP).count().min(17);
                // 75 sectors a second
                let played = after.checked_sub(1).map(|i| self.sector.saturating_sub(TRACKS[i]) * 60 / 75);
                self.tune = played.map(|p| (Tune::Track(after + 1), self.beat.wrapping_sub(p)));
            }
            // a stream's sound: the ones with data are read by `CdRead`
            6 | 0x1b => {
                if param != 0 {
                    self.sector = Self::at(cpu, param);
                }
                self.tune = Some((Tune::Stream { sector: self.sector, channel: self.channel }, self.beat));
            }
            // a pause: the drive stays where it is, and 3 without a place goes on from there
            9 => {
                if let Some((Tune::Track(n), since)) = self.tune
                    && let Some(from) = TRACKS.get(n - 2)
                {
                    self.sector = from + self.beat.wrapping_sub(since) * 75 / 60;
                }
                self.tune = None;
            }
            8 => self.tune = None,
            0xd if param != 0 => self.channel = cpu.u8(param + 1),
            0x13 => (reply[1], reply[2]) = (1, coded(TRACKS.len() as u32)),
            0x14 if param != 0 => {
                let n = decimal(cpu.u8(param)) as usize;
                let sector = match n {
                    0 => TRACKS.last(),
                    1 => Some(&0),
                    n => TRACKS.get(n - 2),
                };
                let [m, s, _] = place(sector.copied().unwrap_or(0));
                (reply[1], reply[2]) = (m, s);
            }
            _ => {}
        }
        if result != 0 {
            (0..8).for_each(|i| cpu.set_u8(result + i, reply[i as usize]));
        }
    }
    /// The drive reads data: it cannot play meanwhile.
    fn reads(&mut self, sector: u32, count: u32) -> Vec<u8> {
        (self.read, self.tune) = (self.beat, None);
        self.disc.read(sector, count)
    }
    /// The track that plays is over.
    fn over(&self) -> bool {
        let Some((Tune::Track(n), since)) = self.tune else { return false };
        let (Some(from), Some(to)) = (TRACKS.get(n - 2), TRACKS.get(n - 1)) else { return false };
        self.beat.wrapping_sub(since) * 75 / 60 > to - from - GAP
    }
    fn system(&mut self, cpu: &mut Cpu, table: u32) -> u32 {
        let [a, b, c] = [cpu.r[4], cpu.r[5], cpu.r[6]];
        let compare = |n: u32| {
            (0..n)
                .map(|i| (cpu.u8(a + i), cpu.u8(b + i)))
                .find(|(x, y)| x != y || *x == 0)
                .map_or(0, |(x, y)| (i32::from(x) - i32::from(y)) as u32)
        };
        match (table, cpu.r[9]) {
            (0xa0, 0x13 | 0x2e) => 0,
            (0xa0, 0x17) => compare(u32::MAX - a.max(b)),
            (0xa0, 0x18) => compare(c),
            (0xa0, 0x1b) => cpu.text(a).len() as u32,
            (0xa0, 0x28) => {
                (0..b).for_each(|i| cpu.set_u8(a + i, 0));
                a
            }
            (0xa0, 0x2a) => {
                for i in 0..c {
                    let v = cpu.u8(b + i);
                    cpu.set_u8(a + i, v);
                }
                a
            }
            (0xa0, 0x2f) => {
                let seed = cpu.u32(at::SEED).wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
                cpu.set_u32(at::SEED, seed);
                seed >> 16 & 0x7fff
            }
            // no font of the system: its characters stay blank
            (0xb0, 0x51) => u32::MAX,
            _ => 1,
        }
    }
}

impl Host for Machine {
    #[allow(clippy::too_many_lines)] // one arm a function
    fn call(&mut self, cpu: &mut Cpu, pc: u32) -> Result<Then> {
        let [a, b, c, d] = [cpu.r[4], cpu.r[5], cpu.r[6], cpu.r[7]];
        let rect = |cpu: &Cpu, p: u32| [0, 2, 4, 6].map(|i| usize::from(cpu.u16(p + i)));
        cpu.r[2] = match pc {
            0xa0 | 0xb0 | 0xc0 => self.system(cpu, pc),
            // VSync
            0x8019_5bbc => match a as i32 {
                ..=-1 => self.beat,
                1 => 0x1f6,
                n => {
                    let until = if n == 0 { self.beat.max(self.synced + 1) } else { self.synced + a };
                    if self.beat < until || self.synced == self.beat {
                        return Ok(Then::Wait);
                    }
                    self.synced = self.beat;
                    0
                }
            },
            // InitGeom
            0x8019_084c => {
                for (i, v) in [(29, 0x155), (30, 0x100), (26, 0x3e8), (27, 0xef9e), (28, 0x140_0000), (24, 0), (25, 0)]
                {
                    cpu.set_gte(i, v);
                }
                0
            }
            // ClearImage
            0x8018_c218 => {
                let [x, y, w, h] = rect(cpu, a);
                let five = |v: u32| (v >> 3 & 31) as u16;
                let color = five(b) | five(c) << 5 | five(d) << 10;
                self.gpu.fill([x, y, w, h], color);
                0
            }
            // LoadImage
            0x8018_c2ac => {
                self.gpu.load(cpu, rect(cpu, a), b);
                0
            }
            // ClearOTagR
            0x8018_c4f0 => {
                (1..b).for_each(|i| cpu.set_u32(a + 4 * i, (a + 4 * i - 4) & 0xff_ffff));
                cpu.set_u32(a, at::TERMINATOR);
                a
            }
            // DrawOTag
            0x8018_c5e8 => {
                self.gpu.list(cpu, a);
                0
            }
            // SetDispMask, PutDispEnv
            0x8018_bfe8 => {
                self.gpu.turn(a != 0);
                0
            }
            0x8018_c758 => {
                self.gpu.show(cpu, a);
                a
            }
            // PutDrawEnv
            0x8018_c65c => {
                self.gpu.target(cpu, a);
                a
            }
            // CdSync, CdReady, CdReadSync, SpuIsTransferCompleted
            0x8019_0ab0 => 2,
            0x8019_0ad0 => {
                if self.over() {
                    4
                } else {
                    1
                }
            }
            0x8019_0f9c => 0,
            0x8019_7e78 => 1,
            // CdControl, CdControlF, CdControlB
            0x8019_0b38 | 0x8019_0dbc | 0x8019_0c80 => {
                self.command(cpu, a as u8, b, if pc == 0x8019_0c80 { 0 } else { c });
                1
            }
            // CdRead
            0x8019_0fbc => {
                let data = self.reads(self.sector, a);
                cpu.write(b, &data);
                1
            }
            // CdSearchFile
            0x8019_35cc => {
                let name = cpu.text(b);
                let name = name.trim_start_matches('\\').split(';').next().unwrap_or("").replace('\\', "/");
                match self.disc.find(&name) {
                    Some((sector, size)) => {
                        let [m, s, f] = place(sector);
                        cpu.set_u32(a, u32::from_le_bytes([m, s, f, 0]));
                        cpu.set_u32(a + 4, size);
                        a
                    }
                    None => 0,
                }
            }
            // SpuWrite
            0x8019_7fa0 => {
                let to = usize::from(cpu.u16(at::SOUND_TO)) * 8;
                self.spu.write(to, cpu.bytes(a, b as usize));
                b
            }
            // the opening movie
            0x8017_f6e8 => {
                let played = self.movie.map_or(0, |n| n + 1);
                // as the original: Start and Cross after 60 of its pictures, Start alone after 300
                let skip = |p: &u16| p & pad::START != 0 && (played > 1200 || played > 240 && p & pad::CROSS != 0);
                let skipped = std::mem::take(&mut self.skip);
                self.movie = (!skipped && played < self.movie_length && !self.pads.iter().any(skip)).then_some(played);
                if self.movie.is_some() {
                    return Ok(Then::Wait);
                }
                cpu.interrupt(self, at::PADS, [at::GLOBALS, b])?;
                0
            }
            0x8017_fef0 => {
                self.parts = Parts { sector: Self::at(cpu, a), left: d, buffers: [b, c] };
                0
            }
            // the next part (its place and size), 0: the last one
            0x8018_00ac => {
                let count = self.parts.left.min(6);
                let data = self.reads(self.parts.sector, count);
                cpu.write(self.parts.buffers[0], &data);
                cpu.set_u32(a, self.parts.buffers[0]);
                cpu.set_u32(b, count << 11);
                self.parts.buffers.swap(0, 1);
                self.parts.sector += count;
                self.parts.left -= count;
                self.parts.left
            }
            _ => 0,
        };
        Ok(Then::Return)
    }
}

pub struct Console {
    cpu: Cpu,
    machine: Machine,
}
impl Console {
    /// `movie`: how many beats (60 a second) the opening has.
    pub fn new(program: &[u8], disc: Box<dyn Disc>, movie: u32) -> Result<Self> {
        let mut cpu = Cpu::new(program)?;
        HOOKS.iter().for_each(|&h| cpu.set_u32(h, HOOK));
        page::install(&mut cpu);
        cpu.set_u32(at::SEED, 1);
        cpu.set_u32(at::GRAPH, 0x103);
        cpu.set_u32(at::GRAPH + 4, 512 << 16 | 1024);
        let machine = Machine {
            disc,
            gpu: Gpu::default(),
            spu: Spu::default(),
            beat: 0,
            synced: 0,
            sector: 0,
            channel: 0,
            read: 0,
            skip: false,
            tune: None,
            parts: Parts::default(),
            movie_length: movie,
            movie: None,
            pads: [0; 2],
        };
        Ok(Self { cpu, machine })
    }

    /// The program is loading: it reads a file every other beat.
    pub fn loads(&self) -> bool {
        self.machine.read > 0 && self.machine.beat - self.machine.read < 3
    }
    /// Leaves the opening movie out, or what is left of it.
    pub fn skip_movie(&mut self) {
        self.machine.skip = true;
    }

    /// One beat of the screen (1/60 s). `pads`: the held buttons ([`pad`]). `sound`: the frames to add this beat's to.
    pub fn beat(&mut self, pads: [u16; 2], sound: &mut [[f32; 2]]) -> Result<()> {
        let Self { cpu, machine: m } = self;
        for (at, held) in at::PAD_DATA.into_iter().zip(pads) {
            let [lo, hi] = (!held).to_le_bytes();
            cpu.set_u32(at, u32::from_le_bytes([0, 0x41, lo, hi]));
        }
        m.pads = pads;
        page::color(cpu);
        m.beat += 1;
        if m.beat > 1 {
            cpu.interrupt(m, at::INTERRUPTS, [0; 2]).context("the sound driver")?;
        }
        cpu.run(m)?;
        m.spu.keys(cpu);
        m.spu.mix(cpu, sound);
        Ok(())
    }
    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }
    /// Puts something into the program's memory, as a test needs it.
    #[cfg(test)]
    pub fn poke(&mut self, at: u32, v: u8) {
        self.cpu.set_u8(at, v);
    }
    pub fn gpu(&self) -> &Gpu {
        &self.machine.gpu
    }
    /// The beat of the opening movie that plays.
    pub fn movie(&self) -> Option<u32> {
        self.machine.movie
    }
    pub fn tune(&self) -> Option<(Tune, u32)> {
        self.machine.tune
    }
    /// How far the drive is in what it plays.
    pub fn tune_seconds(&self) -> f64 {
        self.machine.tune.map_or(0., |(_, since)| f64::from(self.machine.beat.wrapping_sub(since)) / 60.)
    }
    /// As if both codes for hidden fighters had been entered.
    pub fn unlock(&mut self) {
        self.cpu.set_u16(at::CODES, 2);
    }
    pub fn options(&self) -> Options {
        OPTIONS.map(|(at, ..)| self.cpu.u16(at))
    }
    /// As if they had been set on the options page. (Values that it does not have are left out.)
    pub fn set_options(&mut self, options: &Options) -> Result<()> {
        for ((at, least, most), &v) in OPTIONS.into_iter().zip(options) {
            if !(least..=most).contains(&v) || self.cpu.u16(at) == v {
                continue;
            }
            self.cpu.set_u16(at, v);
            if at == MONO {
                // the page tells the sound driver, too
                let (mix, driver) = (if v == 0 { at::STEREO } else { at::MONO }, at::SOUND_TYPE);
                self.cpu.interrupt(&mut self.machine, mix, [0; 2])?;
                self.cpu.interrupt(&mut self.machine, driver, [v.into(), 0])?;
            }
        }
        Ok(())
    }
    /// The title's chosen line, our own among them.
    pub fn line(&self) -> u8 {
        self.cpu.u8(page::CURSOR)
    }
    pub fn choose_line(&mut self, line: u8) {
        self.cpu.set_u8(page::CURSOR, line);
    }
    /// From the title to a fighter's ending, or to the credits.
    pub fn open_ending(&mut self, who: Option<u8>) {
        // (the winner is the first seat's)
        if let Some(who) = who {
            self.cpu.set_u8(at::GLOBALS + 0x177, who);
        }
        self.cpu.set_u16(at::GLOBALS + 0x2e, 0);
        self.cpu.set_u32(at::GLOBALS + 0x10, 0);
        self.cpu.set_u16(at::GLOBALS + 0xe, if who.is_some() { ending::LOADS } else { ending::CREDITS });
    }
    /// Whether that goes on. (Some endings lead to the credits, others to one more fight.)
    pub fn ending(&self, who: Option<u8>) -> bool {
        let now = self.cpu.u16(at::GLOBALS + 0xe);
        if who.is_some() { matches!(now, ending::LOADS | ending::PLAYS) } else { now == ending::CREDITS }
    }
    /// A page of ours in place of the options, or the options again.
    pub fn show(&mut self, page: Option<(&[page::Line], &[page::Box])>) {
        page::show(&mut self.cpu, page);
    }
    /// A sound of the menus.
    pub fn effect(&mut self, number: u32) -> Result<()> {
        self.cpu.interrupt(&mut self.machine, at::EFFECT, [number, 3])
    }
    /// Of what goes on: the same on two computers as long as their games are.
    pub fn hash(&self) -> u32 {
        let numbers = (at::GLOBALS..at::GLOBALS + 0x400).step_by(4).chain([at::SEED]);
        numbers.fold(self.machine.beat, |h, a| (h ^ self.cpu.u32(a)).wrapping_mul(16_777_619))
    }
    /// How loud the drive's sound is, 0 to 1.
    pub fn tune_volume(&self) -> f32 {
        // its own volume in the mix, and the mix's
        (f32::from(self.cpu.i16(0x1f80_1db0) as i16) / 32768. * spu::volume(&self.cpu, 0x180)).clamp(0., 1.)
    }
    /// The screen may have changed since the last question.
    pub fn changed(&mut self) -> bool {
        self.machine.gpu.changed()
    }
}
