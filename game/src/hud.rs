//! The pictures of the disc's own display, and the display of a fight of up to four made of them: bars, names, clock
//! and signs are where the program puts them for two, and the next two's are a row further in.
use crate::{
    melee::{End, MOST, Melee, Phase, SECONDS},
    read,
};
use anyhow::{Context, Result, ensure};
use kumite_sdk::{self as sdk, Draw};

const SHEET: u64 = 2;
/// The sheet is 4 by 3 squares of this size.
const SIDE: usize = 256;
const SIZE: [usize; 2] = [4 * SIDE, 3 * SIDE];
/// The program's picture.
pub const PAGE: [f32; 2] = [512., 240.];
const WHITE: [u8; 3] = [255; 3];

/// A picture of the disc: colors by number, or colors.
pub struct Tim {
    pub palettes: Vec<Vec<u16>>,
    pub size: [usize; 2],
    pub texels: Vec<u16>,
}
impl Tim {
    pub fn read(name: &str) -> Result<Self> {
        Self::parse(&read(&format!("disc/TIM/{name}"))?).with_context(|| name.to_owned())
    }
    pub fn parse(data: &[u8]) -> Result<Self> {
        let half = |at: usize| {
            let b = data.get(at..at + 2).context("The picture is cut short")?;
            Ok::<_, anyhow::Error>(u16::from_le_bytes([b[0], b[1]]))
        };
        // its length, and then its width in halves and its height
        let block = |at: usize| {
            let size = [half(at + 8)?, half(at + 10)?].map(usize::from);
            let list = (0..size[0] * size[1]).map(|i| half(at + 12 + 2 * i)).collect::<Result<Vec<_>>>()?;
            Ok::<_, anyhow::Error>((size, list))
        };
        let kind = half(4)?;
        let mut at = 8;
        let mut palettes = vec![];
        if kind & 8 != 0 {
            let ([wide, _], list) = block(at)?;
            ensure!(wide > 0, "An empty palette");
            palettes = list.chunks(wide).map(<[u16]>::to_vec).collect();
            at += usize::from(half(at)?) + (usize::from(half(at + 2)?) << 16);
        }
        let ([wide, high], list) = block(at)?;
        let (each, bits) = match kind & 7 {
            0 => (4, 4),
            1 => (2, 8),
            _ => (1, 16),
        };
        let texels =
            list.iter().flat_map(|v| (0..each).map(move |k| (u32::from(*v) >> (k * bits) & ((1 << bits) - 1)) as u16));
        Ok(Self { palettes, size: [wide * each, high], texels: texels.collect() })
    }
    /// RGBA by one of the palettes.
    pub fn rgba(&self, palette: Option<&[u16]>) -> Vec<u8> {
        let color = |t: &u16| {
            let c = palette.map_or(*t, |p| p.get(usize::from(*t)).copied().unwrap_or(0));
            let of = |shift: u16| {
                let v = (c >> shift & 31) as u8;
                v << 3 | v >> 2
            };
            [of(0), of(5), of(10), if c == 0 { 0 } else { 255 }]
        };
        self.texels.iter().flat_map(color).collect()
    }
}

/// Puts a picture of this width into another.
pub fn paste(to: &mut [u8], wide: usize, [x, y]: [usize; 2], from: &[u8], width: usize) {
    for (k, row) in from.chunks_exact(4 * width).enumerate() {
        let at = 4 * ((y + k) * wide + x);
        if let Some(to) = to.get_mut(at..at + row.len()) {
            to.copy_from_slice(row);
        }
    }
}

/// The squares of the sheet: the letters and frames in some of their colors, and the signs.
const LETTERS: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (3, 3), (5, 4), (8, 5)];
const SIGNS: [usize; 3] = [6, 7, 8];
const TALL: usize = 9;
const MAP: usize = 10;
fn letters(palette: usize) -> usize {
    LETTERS.iter().find(|l| l.0 == palette).map_or(0, |l| l.1)
}

pub fn load() -> Result<()> {
    let mut all = vec![0; 4 * SIZE[0] * SIZE[1]];
    let mut put = |square: usize, [x, y]: [usize; 2], tim: &Tim, palette: Option<&[u16]>| {
        paste(&mut all, SIZE[0], [square % 4 * SIDE + x, square / 4 * SIDE + y], &tim.rgba(palette), tim.size[0]);
    };
    let font = Tim::read("FONT0.TIM")?;
    for (palette, square) in LETTERS {
        put(square, [0; 2], &font, Some(font.palettes.get(palette).context("a color is missing")?));
    }
    // (the signs' colors are in a file of their own)
    let colors = Tim::read("JADGE.CLT")?;
    let row = |n: usize| colors.texels.get(n * 256..(n + 1) * 256).context("a sign's colors are missing");
    let sign = Tim::read("JADGE00.TIM")?;
    for (n, square) in SIGNS.into_iter().enumerate() {
        put(square, [0; 2], &sign, Some(row(n)?));
    }
    put(TALL, [0; 2], &Tim::read("JADGE03.TIM")?, Some(row(3)?));
    put(TALL, [56, 0], &Tim::read("JADGE04.TIM")?, Some(row(4)?));
    put(TALL, [120, 0], &Tim::read("PSELECT.TIM")?, None);
    let map = Tim::read("T2SELECT.TIM")?;
    put(MAP, [0; 2], &map, map.palettes.first().map(Vec::as_slice));
    // (the last square is plain)
    let plain = vec![255; 4 * SIDE * SIDE];
    paste(&mut all, SIZE[0], [3 * SIDE, 2 * SIDE], &plain, SIDE);
    let look = sdk::SheetLook { smooth: [false, true], wrap: sdk::Wrap::Clamp };
    let size = SIZE.map(|v| v as u32);
    ensure!(
        sdk::call(&sdk::Call::Sheet { id: SHEET, at: None, size, look, rgba: &all }).is_some(),
        "Cannot show the display"
    );
    Ok(())
}

/// Triangles in the program's picture, the later ones over the earlier.
pub struct Hud {
    vertices: Vec<u8>,
    indices: Vec<u8>,
    count: u32,
    /// Where the picture is on the screen.
    at: [f32; 4],
}
impl Hud {
    pub fn new(size: [f32; 2]) -> Self {
        let (w, h) = (size[0].min(size[1] * 4. / 3.), size[1].min(size[0] * 0.75));
        Self { vertices: vec![], indices: vec![], count: 0, at: [(size[0] - w) / 2., (size[1] - h) / 2., w, h] }
    }
    pub fn draw(self) -> Draw {
        Draw::Mesh { sheet: SHEET, vertices: self.vertices, indices: self.indices }
    }
    /// A point of the screen in the program's picture.
    pub fn place(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [(x - self.at[0]) / self.at[2] * PAGE[0], (y - self.at[1]) / self.at[3] * PAGE[1]]
    }
    /// Left top, right top, left bottom, right bottom: where, where from and which color.
    fn four(&mut self, square: usize, points: [([f32; 2], [f32; 2], [u8; 3]); 4], alpha: f32) {
        for (to, from, color) in points {
            let uv = [0, 1].map(|k| (([square % 4, square / 4][k] * SIDE) as f32 + from[k]) / SIZE[k] as f32);
            let place = [0, 1].map(|k| self.at[k] + to[k] / PAGE[k] * self.at[2 + k]);
            self.vertices.extend(place.into_iter().chain(uv).flat_map(f32::to_le_bytes));
            self.vertices.extend(color.map(|c| (f32::from(c) * alpha) as u8));
            self.vertices.push((255. * alpha) as u8);
        }
        self.indices.extend([0, 1, 2, 2, 1, 3].iter().flat_map(|k| (self.count + k).to_le_bytes()));
        self.count += 4;
    }
    /// A piece of a square. `to`, `from`: the left top corner and the size; a width below 0 mirrors it.
    fn piece(&mut self, square: usize, to: [f32; 4], from: [f32; 4], color: [u8; 3]) {
        let point = |a: f32, b: f32| {
            ([to[0] + to[2] * a, to[1] + to[3] * b], [from[0] + from[2] * a, from[1] + from[3] * b], color)
        };
        self.four(square, [point(0., 0.), point(1., 0.), point(0., 1.), point(1., 1.)], 1.);
    }
    /// Plain, from the left to the right color, `dark` at the end given.
    fn fill(&mut self, [x, y, w, h]: [f32; 4], top: [[u8; 3]; 2], bottom: [[u8; 3]; 2], alpha: f32) {
        let from = [128.; 2];
        let point = |a: f32, b: f32, c: [u8; 3]| ([x + w * a, y + h * b], from, c);
        self.four(
            11,
            [point(0., 0., top[0]), point(1., 0., top[1]), point(0., 1., bottom[0]), point(1., 1., bottom[1])],
            alpha,
        );
    }
    pub fn plain(&mut self, at: [f32; 4], color: [u8; 3], alpha: f32) {
        self.fill(at, [color; 2], [color; 2], alpha);
    }
    /// A line of the small letters, each as large as given.
    pub fn text(&mut self, [x, y]: [f32; 2], [w, h]: [f32; 2], palette: usize, text: &str) {
        for (i, c) in text.bytes().enumerate() {
            let c = usize::from(c.to_ascii_uppercase().clamp(32, 95) - 32);
            let from = [64 + c % 8 * 8, c / 8 * 8].map(|v| v as f32);
            self.piece(letters(palette), [x + w * i as f32, y, w, h], [from[0], from[1], 8., 8.], WHITE);
        }
    }
    /// A fighter's face.
    pub fn face(&mut self, to: [f32; 4], who: usize, color: [u8; 3]) {
        self.piece(TALL, to, [120. + (who % 2 * 64) as f32, (who / 2 * 32) as f32, 64., 32.], color);
    }
    pub fn map(&mut self, color: [u8; 3]) {
        self.piece(MAP, [0., 0., PAGE[0], PAGE[1]], [0., 0., 256., 120.], color);
    }
    /// A piece of the judge's sheet, its middle at a place.
    fn sign(&mut self, colors: usize, [x, y]: [f32; 2], from: [f32; 4], [w, h]: [f32; 2]) {
        self.piece(SIGNS[colors], [x - w / 2., y - h / 2., w, h], from, WHITE);
    }
    /// The signs that lie on their side in the disc's picture.
    fn lying(&mut self, [x, y]: [f32; 2], from: [f32; 4], [w, h]: [f32; 2]) {
        let point = |a: f32, b: f32| {
            ([x + w * (a - 0.5), y + h * (b - 0.5)], [from[0] + from[2] * (1. - b), from[1] + from[3] * a], WHITE)
        };
        self.four(TALL, [point(0., 0.), point(1., 0.), point(0., 1.), point(1., 1.)], 1.);
    }
    /// An arrow down.
    pub fn arrow(&mut self, [x, y]: [f32; 2], palette: usize) {
        self.piece(letters(palette), [x - 8., y - 14., 16., 14.], [0., 241., 16., 14.], WHITE);
    }
}

/// How each player's things are marked: the letters' colors.
pub const MARKS: [usize; MOST] = [1, 3, 2, 5];

/// What the bars show of a fighter, which takes a while to go down.
#[derive(Clone, Copy, Default)]
pub struct Bar {
    shown: f32,
}
impl Bar {
    /// A tick. `life`: to 1.
    pub fn tick(&mut self, life: f32) {
        self.shown = if life > self.shown { life } else { (self.shown - 1. / 181.).max(life) };
    }
}

pub fn fight(hud: &mut Hud, m: &Melee, bars: &[Bar; MOST], humans: usize) {
    const WIDE: f32 = 181.;
    let small = letters(2);
    let blink = m.ticks / 8 % 2 == 0;
    for (i, s) in m.seats.iter().enumerate() {
        let (right, down) = (i % 2 == 1, (i / 2) as f32 * 32.);
        // (the inner ends stay, and grow outwards)
        let bar = |from: f32, wide: f32| if right { [291. + from, wide] } else { [222. - from - wide, wide] };
        let sides = |inner: [u8; 3], outer: [u8; 3]| if right { [inner, outer] } else { [outer, inner] };
        let life = (s.health(&m.seats) as f32 / 10000.).clamp(0., 1.);
        let lost = if m.ticks / 4 % 2 == 0 { [0x90, 0x10, 0xb0] } else { [0x50, 0, 0x60] };
        let [x, w] = bar(0., WIDE * bars[i].shown.max(life));
        hud.plain([x, 26. + down, w, 12.], lost, 1.);
        let (inner, outer) = match life {
            l if l > 0.5 => ([0xe0, 0xe0, 0x20], [0x20, 0xe0, 0x20]),
            l if l > 0.2 => ([0xe0, 0x20, 0x20], [0xe0, 0xe0, 0x20]),
            _ if blink => ([0xd0, 0x20, 0x20], [0xd0, 0x20, 0x20]),
            _ => ([0x40, 0x04, 0x04], [0x40, 0x04, 0x04]),
        };
        let dark = |c: [u8; 3]| c.map(|c| (f32::from(c) * 0.28) as u8);
        let [x, w] = bar(0., WIDE * life);
        hud.fill([x, 26. + down, w, 6.], sides(dark(inner), dark(outer)), sides(inner, outer), 1.);
        hud.fill([x, 32. + down, w, 6.], sides(inner, outer), sides(dark(inner), dark(outer)), 1.);
        let frame = if right { [288., 20. + down, 208., 24.] } else { [224., 20. + down, -208., 24.] };
        hud.piece(small, frame, [64., 104., 63., 24.], WHITE);

        // who plays: over the first bars' outer end, in the others, which have no room there
        let tag = if i < humans { format!("{}P", i + 1) } else { "COM".into() };
        let wide = 8. * tag.len() as f32;
        let (edge, high) = if i < 2 { (36., 15.) } else { (44., 28.) };
        hud.text([if right { PAGE[0] - edge - wide } else { edge }, high + down], [8.; 2], MARKS[i], &tag);
        let name = &s.guest.fighter().person.name;
        let name = name.split(' ').next().unwrap_or_default();
        let wide = 16. * name.len() as f32;
        hud.text([if right { 496. - wide } else { 16. }, 44. + down], [16., 8.], 0, name);

        // the wins, those to come empty
        if i == s.team {
            for n in 0..crate::melee::GOAL {
                let won = m.wins[s.team] > n;
                let x = f32::from(n) * 24.;
                let x = if right { 312. - x } else { 176. + x };
                hud.piece(letters(5), [x, 44. + down, 24., 16.], [if won { 0. } else { 24. }, 48., 24., 16.], WHITE);
            }
        }

        // the gauge for the great moves, shorter than for two: all are in one row
        const ROOM: f32 = 84.;
        let step = (i / 2) as f32 * 122.;
        let x = |from: f32, wide: f32| if right { PAGE[0] - from - step - wide } else { from + step };
        let w = ROOM * s.guest.power();
        let (pale, deep) = ([0x20, 0xc0, 0xc0], [0x40, 0x40, 0xe0]);
        let ends = if right { [deep, pale] } else { [pale, deep] };
        hud.fill([x(16., w), 220., w, 6.], ends, ends, 1.);
        let (gauge, long) = (letters(8), ROOM + 12. - 80. + 20.);
        let (label, bar) = if right { ([0., 152.], [224. - long, 128.]) } else { ([0., 128.], [224. - long, 128.]) };
        // (the bar's end is at the right of its picture)
        if right {
            hud.piece(gauge, [x(92., long), 212., long, 16.], [bar[0] + long, bar[1], -long, 16.], WHITE);
        } else {
            hud.piece(gauge, [x(92., long), 212., long, 16.], [bar[0], bar[1], long, 16.], WHITE);
        }
        hud.piece(gauge, [x(12., 80.), 204., 80., 24.], [label[0], label[1], 80., 24.], WHITE);
    }

    hud.piece(small, [224., 8., 64., 40.], [64., 64., 64., 40.], WHITE);
    let clock = m.clock.min(SECONDS * 60) as usize;
    let (seconds, parts) = (clock / 60, clock % 60 * 100 / 60);
    let yellow = letters(1);
    for (k, d) in [seconds / 10, seconds % 10].into_iter().enumerate() {
        let from = [(d % 4 * 16) as f32, [0., 24., 64.][d / 4], 16., 24.];
        hud.piece(yellow, [240. + 16. * k as f32, 14., 16., 24.], from, WHITE);
    }
    hud.piece(yellow, [232., 38., 16., 8.], [48., 80., 8., 8.], WHITE);
    for (k, d) in [parts / 10, parts % 10].into_iter().enumerate() {
        let from = [(32 + d % 4 * 8) as f32, (64 + d / 4 * 8) as f32, 7., 7.];
        hud.piece(yellow, [248. + 16. * k as f32, 38., 15., 8.], from, WHITE);
    }

    signs(hud, m);
}

fn signs(hud: &mut Hud, m: &Melee) {
    let middle = PAGE[0] / 2.;
    // (they open like a door)
    let open = |t: u32| (t as f32 / 12.).min(1.);
    match m.phase {
        Phase::Ready(t) if t < 90 => {
            let n = m.round.min(9) as usize;
            let [x, y] = if n < 4 { [128 + 32 * n, 96] } else { [32 * (n - 4), 128] };
            let high = 36. * open(t);
            hud.sign(1, [middle - 18., 96.], [0., 96., 112., 32.], [128., high]);
            hud.sign(1, [middle + 72., 96.], [x as f32, y as f32, 32., 32.], [36., high]);
        }
        Phase::Ready(t) => hud.lying([middle, 96.], [0., 0., 56., 192.], [192., 40. * open(t - 90)]),
        Phase::Fight(_) | Phase::Over => {}
        Phase::Down(t, End::Ko) => hud.lying([middle, 96.], [56., 0., 64., 160.], [160., 40. * open(t)]),
        Phase::Down(t, End::RingOut) => hud.sign(0, [middle, 96.], [0., 64., 248., 32.], [248., 40. * open(t)]),
        Phase::Down(t, End::Time) => hud.sign(2, [middle, 96.], [0., 224., 128., 32.], [144., 40. * open(t)]),
        Phase::Result(t, _) => {
            let winner = m.winning();
            let high = 40. * open(t);
            match winner {
                None => hud.sign(2, [middle, 96.], [124., 224., 124., 32.], [144., high]),
                Some(team) => {
                    hud.sign(0, [middle, 88.], [0., 0., 120., 32.], [128., high]);
                    let names: Vec<_> = (0..m.seats.len()).filter(|i| m.seats[*i].team == team).collect();
                    let name =
                        |i: &usize| m.seats[*i].guest.fighter().person.name.split(' ').next().unwrap_or_default();
                    let text = names.iter().map(name).collect::<Vec<_>>().join(" & ");
                    hud.text([middle - text.len() as f32 * 8., 112.], [16., 12.], MARKS[team], &text);
                }
            }
        }
    }
}
