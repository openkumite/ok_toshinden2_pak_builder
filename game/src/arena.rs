//! What lives in an arena: its lights, and the water, flames and lamps in its textures. The disc's program moves both with
//! a function for each arena, which run here as they are, on a processor of their own.
use crate::{
    cpu::{Cpu, Host, Then},
    gpu::{HEIGHT, WIDTH},
};
use anyhow::{Context, Result, bail, ensure};
use glam::Vec3;

mod at {
    /// The arena's lights from the table, by its number.
    pub const LOAD: u32 = 0x8017_2e90;
    /// Moves the lights: before the fighters (1), and before the arena (0).
    pub const LIGHTS: u32 = 0x8017_3978;
    /// Gives the vector unit the lights.
    pub const SET: u32 = 0x8017_2d30;
    /// Moves the textures, by the arena's number.
    pub const TEXTURES: u32 = 0x8017_50b4;
    /// Copies a part of the video memory: x, y, width, height, and to where.
    pub const COPY: u32 = 0x8016_a0c4;
    /// The system's `rand`.
    pub const RANDOM: u32 = 0x8018_ab1c;
    pub const ARENA: u32 = 0x1f80_003c;
    /// The bout, from 1.
    pub const BOUT: u32 = 0x1f80_003e;
    /// The program's ticks since the bout began.
    pub const TICKS: u32 = 0x1f80_0010;
    /// Three surroundings of 8 bytes: the arena's, and the fighters'.
    pub const AMBIENT: u32 = 0x1f80_0368;
    /// Towards the lights, a row each.
    pub const TOWARD: u32 = 0x1f80_0380;
}
/// The vector unit's colors of the lights, red first, a column each.
const COLORS: usize = 16;
/// How many of the program's ticks show all that an arena moves.
const TRIAL: usize = 1200;
/// What is left free around a tile, painted as its edge.
const PAD: usize = 2;
/// The width of the picture of the moving tiles, and if they fill it more than this far down.
const WIDE: usize = 1024;
const DEEP: usize = 2048;
/// Texels are as bright as they are at half the light: 128 of 255.
pub const BRIGHT: f32 = 255. / 128.;

/// The program halves its models' normals when it loads them, and so what falls on them.
const NORMAL: f32 = 0.5;

/// Three lights and their surroundings, 1 as the brightest.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lights {
    pub ambient: Vec3,
    /// Towards it, and its color.
    pub lights: [(Vec3, Vec3); 3],
}
impl Lights {
    fn read(cpu: &Cpu, which: u32) -> Self {
        let half = |a: u32| cpu.i16(a) as f32 / 4096.;
        let colors = cpu.gte_matrix(COLORS);
        Self {
            ambient: Vec3::from_array([0, 2, 4].map(|k| half(at::AMBIENT + 8 * which + k))),
            lights: std::array::from_fn(|i| {
                let [x, y, z] = [0, 2, 4].map(|k| half(at::TOWARD + 6 * i as u32 + k));
                // (the program's y goes down)
                (Vec3::new(x, -y, -z), Vec3::from_array(colors.map(|row| row[i] as f32 / 4096. * NORMAL)))
            }),
        }
    }
    /// What falls on a face.
    pub fn on(&self, normal: Vec3) -> Vec3 {
        let all = self.lights.iter().map(|(toward, color)| *color * normal.dot(*toward).max(0.)).sum::<Vec3>();
        (self.ambient + all).clamp(Vec3::ZERO, Vec3::ONE)
    }
}

/// An area of the arena's image and where it comes from: texture page, palette, semi-transparent, the area in the page's
/// texels (x, y, width, height), its place in the image.
pub type Tile = [usize; 9];

/// The video memory, and what the program copies in it.
struct Memory {
    halves: Vec<u16>,
    /// From, and the left top of where to.
    copied: Vec<([usize; 4], [usize; 2])>,
    seed: u32,
}
impl Memory {
    fn get(&self, x: usize, y: usize) -> u16 {
        self.halves[y % HEIGHT * WIDTH + x % WIDTH]
    }
    /// The pictures and palettes of a file.
    fn load(&mut self, data: &[u8]) -> Result<()> {
        let word = |at: usize| {
            let b = data.get(at..at + 4).context("The textures are cut short")?;
            Ok::<_, anyhow::Error>(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        let mut at = 0;
        while at + 8 <= data.len() && data[at] != 0 {
            let blocks = match (word(at)?, word(at + 4)? & 8) {
                (0x10, 8) => 2,
                (0x10..=0x12, _) => 1,
                _ => bail!("No textures"),
            };
            at += 8;
            for _ in 0..blocks {
                let (size, place, area) = (word(at)?, word(at + 4)?, word(at + 8)?);
                let [x, y, w, h] = [place & 0xffff, place >> 16, area & 0xffff, area >> 16];
                ensure!(w <= WIDTH && h <= HEIGHT && size >= 12, "A texture too large");
                let list = data.get(at + 12..at + 12 + 2 * w * h).context("The textures are cut short")?;
                for (i, c) in list.as_chunks::<2>().0.iter().enumerate() {
                    self.halves[(y + i / w) % HEIGHT * WIDTH + (x + i % w) % WIDTH] = u16::from_le_bytes(*c);
                }
                at += size;
            }
        }
        Ok(())
    }
    /// A number for how a tile looks.
    fn sum(&self, t: &Tile) -> u64 {
        let all = sources(t).into_iter().flat_map(|[x, y, w, h]| (0..w * h).map(move |i| (x + i % w, y + i / w)));
        all.fold(0xcbf2_9ce4_8422_2325, |sum, (x, y)| (sum ^ u64::from(self.get(x, y))).wrapping_mul(0x0100_0000_01b3))
    }
    /// A tile with its edges around it.
    fn draw(&self, t: &Tile) -> image::RgbaImage {
        let [page, clut, semi, x, y, w, h, ..] = *t;
        let (px, py) = ((page & 15) * 64, (page >> 4 & 1) * 256);
        let (cx, cy) = ((clut & 63) * 16, clut >> 6 & 511);
        image::RgbaImage::from_fn((w + 2 * PAD) as u32, (h + 2 * PAD) as u32, |column, row| {
            let u = (x + column as usize).saturating_sub(PAD).clamp(x, x + w - 1);
            let v = py + (y + row as usize).saturating_sub(PAD).clamp(y, y + h - 1);
            let c = match page >> 7 & 3 {
                0 => self.get(cx + usize::from(self.get(px + u / 4, v) >> (u % 4 * 4) & 15), cy),
                1 => self.get(cx + usize::from(self.get(px + u / 2, v) >> (u % 2 * 8) & 255), cy),
                _ => self.get(px + u, v),
            };
            let of = |shift: u16| {
                let v = (c >> shift & 31) as u8;
                v << 3 | v >> 2
            };
            let half = semi != 0 && c & 0x8000 != 0 && page >> 5 & 3 == 0;
            let alpha = if c == 0 {
                0
            } else if half {
                128
            } else {
                255
            };
            image::Rgba([of(0), of(5), of(10), alpha])
        })
    }
    fn copy(&mut self, [x, y, w, h]: [usize; 4], to: [usize; 2]) {
        let all: Vec<_> = (0..w * h).map(|i| self.get(x + i % w, y + i / w)).collect();
        for (i, c) in all.into_iter().enumerate() {
            self.halves[(to[1] + i / w) % HEIGHT * WIDTH + (to[0] + i % w) % WIDTH] = c;
        }
    }
}
impl Host for Memory {
    fn call(&mut self, cpu: &mut Cpu, pc: u32) -> Result<Then> {
        if pc == at::RANDOM {
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            cpu.r[2] = self.seed >> 16 & 0x7fff;
            return Ok(Then::Return);
        }
        ensure!(pc == at::COPY, "An arena calls {pc:#x}");
        let from = [cpu.r[4], cpu.r[5], cpu.r[6], cpu.r[7]].map(|v| v as usize);
        let to = [0x10, 0x14].map(|k| cpu.u32(cpu.r[29].wrapping_add(k)) as usize);
        ensure!(from[2] <= WIDTH && from[3] <= HEIGHT, "An arena copies too much");
        self.copy(from, to);
        self.copied.push((from, to));
        Ok(Then::Return)
    }
}

pub struct Arena {
    cpu: Cpu,
    memory: Memory,
    number: u32,
    /// The bout, and the program's ticks since it began.
    bout: u32,
    ticks: u32,
    /// The lights as they are for the fighters, and for the arena.
    pub fighters: Lights,
    pub walls: Lights,
    tiles: Vec<Moving>,
    /// Every look of every tile that moves, drawn once.
    picture: image::RgbaImage,
}

/// A tile that moves, its looks by their sources' sums with their places in the picture, and which it has now.
struct Moving {
    tile: Tile,
    looks: Vec<(u64, [usize; 2])>,
    now: usize,
}

/// The halves that a tile is read from: its texels, and its palette.
fn sources(t: &Tile) -> [[usize; 4]; 2] {
    let [page, clut, _, x, y, w, h, ..] = *t;
    let (each, colors) = match page >> 7 & 3 {
        0 => (4, 16),
        1 => (2, 256),
        _ => (1, 0),
    };
    let left = x / each;
    let texels = [(page & 15) * 64 + left, (page >> 4 & 1) * 256 + y, (x + w - 1) / each - left + 1, h];
    [texels, [(clut & 63) * 16, clut >> 6 & 511, colors, 1]]
}
fn touched(t: &Tile, copied: &[([usize; 4], [usize; 2])]) -> bool {
    sources(t).iter().any(|s| copied.iter().any(|(from, to)| meet(*s, [to[0], to[1], from[2], from[3]])))
}
fn meet(a: [usize; 4], b: [usize; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

impl Arena {
    /// `textures`: the arena's files of them.
    pub fn new(program: &[u8], number: usize, textures: &[Vec<u8>], tiles: &[Tile]) -> Result<Self> {
        let start = || {
            let mut cpu = Cpu::new(program)?;
            [at::COPY, at::RANDOM].into_iter().for_each(|f| cpu.hook(f));
            let mut memory = Memory { halves: vec![0; WIDTH * HEIGHT], copied: vec![], seed: 1 };
            textures.iter().try_for_each(|t| memory.load(t))?;
            let number = number as u32;
            cpu.set_u16(at::ARENA, number as u16);
            cpu.interrupt(&mut memory, at::LOAD, [number, 0])?;
            let (fighters, walls) = Default::default();
            let (tiles, picture) = Default::default();
            Ok::<_, anyhow::Error>(Self { cpu, memory, number, bout: 1, ticks: 0, fighters, walls, tiles, picture })
        };
        // what moves shows when it does, and how it then looks (the third bout has colors of its own)
        let mut trial = start()?;
        let fits = |t: &&Tile| t[5] > 0 && t[6] > 0 && t[3] + t[5] <= 256 && t[4] + t[6] <= 256;
        let tiles: Vec<_> = tiles.iter().filter(fits).collect();
        let first: Vec<_> = tiles.iter().map(|t| (trial.memory.sum(t), trial.memory.draw(t))).collect();
        let mut looks: Vec<_> = first.into_iter().map(|l| vec![l]).collect();
        for bout in [1, 3] {
            for _ in 0..TRIAL {
                trial.run(bout)?;
                let copied = std::mem::take(&mut trial.memory.copied);
                for (t, looks) in tiles.iter().zip(&mut looks).filter(|(t, _)| touched(t, &copied)) {
                    let sum = trial.memory.sum(t);
                    if looks.iter().all(|l| l.0 != sum) {
                        looks.push((sum, trial.memory.draw(t)));
                    }
                }
            }
        }
        let mut own = start()?;
        let mut moving: Vec<_> = tiles.into_iter().zip(looks).filter(|(_, l)| l.len() > 1).collect();
        moving.sort_by_key(|(t, _)| std::cmp::Reverse(t[6]));
        // in rows, as wide as it takes
        let place = |wide: usize| {
            let (mut x, mut y, mut row) = (0, 0, 0);
            let mut all = vec![];
            for (_, looks) in &moving {
                for (_, p) in looks {
                    let [w, h] = [p.width() as usize, p.height() as usize];
                    if x + w > wide {
                        (x, y, row) = (0, y + row, 0);
                    }
                    all.push([x, y]);
                    x += w;
                    row = row.max(h);
                }
            }
            (all, [wide, y + row])
        };
        let (mut places, mut size) = place(WIDE);
        if size[1] > DEEP {
            (places, size) = place(2 * WIDE);
        }
        own.picture = image::RgbaImage::new(size[0] as u32, size[1] as u32);
        let mut places = places.into_iter();
        for (t, looks) in &moving {
            let mut own_looks = vec![];
            for ((sum, p), [x, y]) in looks.iter().zip(places.by_ref()) {
                image::imageops::replace(&mut own.picture, p, x as i64, y as i64);
                own_looks.push((*sum, [x + PAD, y + PAD]));
            }
            own.tiles.push(Moving { tile: **t, looks: own_looks, now: 0 });
        }
        own.tick(1)?;
        Ok(own)
    }
    fn run(&mut self, bout: u32) -> Result<()> {
        if self.bout != bout {
            (self.bout, self.ticks) = (bout, 0);
        }
        let Self { cpu, memory, number, .. } = self;
        cpu.set_u16(at::BOUT, bout as u16);
        cpu.set_u16(at::TICKS, self.ticks.min(0x7fff) as u16);
        cpu.interrupt(memory, at::LIGHTS, [*number, 1])?;
        cpu.interrupt(memory, at::SET, [0; 2])?;
        self.fighters = Lights::read(cpu, 1);
        cpu.interrupt(memory, at::LIGHTS, [*number, 0])?;
        self.walls = Lights::read(cpu, 0);
        cpu.interrupt(memory, at::TEXTURES, [*number, 0])?;
        self.ticks += 1;
        Ok(())
    }
    /// One of the program's ticks, which are two of the screen's. Whether a tile looks different now.
    pub fn tick(&mut self, bout: u32) -> Result<bool> {
        self.run(bout)?;
        let copied = std::mem::take(&mut self.memory.copied);
        let mut changed = false;
        for t in self.tiles.iter_mut().filter(|t| touched(&t.tile, &copied)) {
            let sum = self.memory.sum(&t.tile);
            // (one that the trial did not meet stays as it was)
            let now = t.looks.iter().position(|l| l.0 == sum).unwrap_or(t.now);
            changed |= now != t.now;
            t.now = now;
        }
        Ok(changed)
    }
    /// All looks of the moving tiles, if there are any.
    pub fn picture(&self) -> Option<&image::RgbaImage> {
        (!self.tiles.is_empty()).then_some(&self.picture)
    }
    /// The moving tile that a face is on, and where its corners are on it, from their places in the arena's image.
    pub fn moved(&self, uv: [[f32; 2]; 3], size: [u32; 2]) -> Option<(usize, [[f32; 2]; 3])> {
        let at = uv.map(|[u, v]| [u * size[0] as f32, v * size[1] as f32]);
        let inside =
            |p: &[f32; 2], from: usize, long: usize, k: usize| (from as f32..(from + long) as f32).contains(&p[k]);
        let on = |t: &Tile| at.iter().all(|p| inside(p, t[7], t[5], 0) && inside(p, t[8], t[6], 1));
        let n = self.tiles.iter().position(|t| on(&t.tile))?;
        let t = self.tiles[n].tile;
        Some((n, at.map(|[u, v]| [u - t[7] as f32, v - t[8] as f32])))
    }
    /// Where a place on a moving tile is in the picture now.
    pub fn now(&self, tile: usize, at: [f32; 2]) -> [f32; 2] {
        self.at(self.tiles[tile].looks[self.tiles[tile].now].1, at)
    }
    /// The places of a face on a moving tile in the picture, in each of its looks.
    pub fn looks(&self, tile: usize, face: [[f32; 2]; 3]) -> impl Iterator<Item = [[f32; 2]; 3]> + '_ {
        self.tiles[tile].looks.iter().map(move |l| face.map(|at| self.at(l.1, at)))
    }
    fn at(&self, at: [usize; 2], [x, y]: [f32; 2]) -> [f32; 2] {
        [(at[0] as f32 + x) / self.picture.width() as f32, (at[1] as f32 + y) / self.picture.height() as f32]
    }
}
