//! The GPU: draws the program's lists into its video memory, pixel for pixel as the console does.
use crate::cpu::Cpu;

pub const WIDTH: usize = 1024;
pub const HEIGHT: usize = 512;
const PIXELS: usize = WIDTH * HEIGHT;

/// A corner: its place, texel and color.
#[derive(Clone, Copy, Default)]
struct Corner {
    x: i32,
    y: i32,
    /// u, v, red, green, blue
    is: [i32; 5],
}

/// How a shape's pixels are made.
#[derive(Clone, Copy, Default)]
struct Paint {
    clut: u16,
    textured: bool,
    /// The color changes the texels.
    tinted: bool,
    semi: bool,
    dither: bool,
}

pub struct Gpu {
    /// (its size is known and a power of two: a masked place needs no check)
    vram: Box<[u16; PIXELS]>,
    /// The part that the screen shows (x, y, width, height), if it is on.
    shown: [usize; 4],
    on: bool,
    /// What the screen shows may have changed.
    fresh: bool,
    /// What is drawn on (left, top, right, bottom; the last pixels are inside).
    limit: [i32; 4],
    offset: [i32; 2],
    /// Texture page, blending, depth and dithering (the command 0xe1).
    page: u16,
    /// The bits of a texel's place that are replaced, and with what.
    window: [[u8; 2]; 2],
    /// Pixels get the highest bit; pixels that have it stay.
    mask: [bool; 2],
}
impl Default for Gpu {
    fn default() -> Self {
        Self {
            vram: crate::cpu::zeros(),
            shown: [0, 0, 512, 240],
            on: true,
            fresh: true,
            limit: [0, 0, 511, 239],
            offset: [0; 2],
            page: 0,
            window: [[0; 2]; 2],
            mask: [false; 2],
        }
    }
}

fn color(w: u32) -> [i32; 3] {
    [0, 8, 16].map(|k| (w >> k & 0xff) as i32)
}
fn five([r, g, b]: [i32; 3]) -> u16 {
    (r >> 3 | g >> 3 << 5 | b >> 3 << 10) as u16
}
/// 11 bits with a sign.
fn signed(v: u32) -> i32 {
    ((v << 21) as i32) >> 21
}
/// What is added to a pixel's color before it is cut to 5 bits.
const DITHER: [[i32; 4]; 4] = [[-4, 0, -3, 1], [2, -2, 3, -1], [-3, 1, -4, 0], [3, -1, 2, -2]];
/// Fractions in 12 bits.
const ONE: i32 = 1 << 12;

/// Where a shape's texels are.
#[derive(Clone, Copy)]
struct Texels {
    keep: [u8; 2],
    or: [u8; 2],
    /// The first pixel of the page, and of the palette.
    page: [usize; 2],
    clut: [usize; 2],
}
/// How a row's texels are kept: not at all, as 4 or 8 bits of a palette, or as colors.
const PLAIN: u8 = 0;
const FOUR: u8 = 1;
const EIGHT: u8 = 2;
const WHOLE: u8 = 3;

impl Gpu {
    pub fn size(&self) -> [usize; 2] {
        [self.shown[2], self.shown[3]]
    }
    /// The screen's pixels (red, green, blue, 255), each this many times across: smoothing then only softens its edges.
    pub fn picture(&self, across: usize) -> Vec<u8> {
        let [x, y, w, h] = self.shown;
        let mut out = vec![0; w * across * h * 4];
        for (i, row) in out.chunks_exact_mut((w * across * 4).max(1)).enumerate() {
            let from = (y + i) % HEIGHT * WIDTH;
            for (k, to) in row.chunks_exact_mut(across * 4).enumerate() {
                let c = if self.on { u32::from(self.vram[(from + (x + k) % WIDTH) % PIXELS]) } else { 0 };
                // five bits to eight: the highest ones again below
                let c = (c & 31) | (c & 0x3e0) << 3 | (c & 0x7c00) << 6;
                let c = (c << 3 | c >> 2 & 0x07_0707 | 0xff00_0000).to_le_bytes();
                to.as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = c);
            }
        }
        out
    }
    /// The screen may have changed since the last question.
    pub fn changed(&mut self) -> bool {
        std::mem::take(&mut self.fresh)
    }
    /// This part of the memory changes. (One that goes past its edge comes in on the other side.)
    fn touch(&mut self, [x, y, w, h]: [usize; 4]) {
        let [sx, sy, sw, sh] = self.shown;
        let apart = x + w <= sx || sx + sw <= x || y + h <= sy || sy + sh <= y;
        self.fresh |= !apart || x + w > WIDTH || y + h > HEIGHT || sx + sw > WIDTH || sy + sh > HEIGHT;
    }
    /// The lists draw inside the limit.
    fn touch_limit(&mut self) {
        let [left, top, right, bottom] = self.limit.map(|v| v as usize);
        self.touch([left, top, (right + 1).saturating_sub(left), (bottom + 1).saturating_sub(top)]);
    }
    /// `SetDispMask`
    pub fn turn(&mut self, on: bool) {
        self.fresh |= on != self.on;
        self.on = on;
    }
    /// `PutDispEnv`
    pub fn show(&mut self, cpu: &Cpu, env: u32) {
        let [x, y, w, h] = [0, 2, 4, 6].map(|i| usize::from(cpu.u16(env + i)));
        if (1..=WIDTH).contains(&w) && (1..=HEIGHT).contains(&h) {
            self.fresh |= self.shown != [x, y, w, h];
            self.shown = [x, y, w, h];
        }
    }
    /// A picture from memory into the video memory.
    pub fn load(&mut self, cpu: &Cpu, rect: [usize; 4], from: u32) {
        let [x, y, w, h] = rect;
        self.touch(rect);
        for i in 0..w * h {
            let at = (y + i / w) % HEIGHT * WIDTH + (x + i % w) % WIDTH;
            self.vram[at] = cpu.u16(from + 2 * i as u32);
        }
    }
    pub fn fill(&mut self, [x, y, w, h]: [usize; 4], color: u16) {
        self.touch([x, y, w, h]);
        for i in 0..w * h {
            self.vram[(y + i / w) % HEIGHT * WIDTH + (x + i % w) % WIDTH] = color;
        }
    }
    fn copy(&mut self, [x, y, w, h]: [usize; 4], [tx, ty]: [usize; 2]) {
        self.touch([tx, ty, w, h]);
        for i in 0..w * h {
            let word = self.vram[(y + i / w) % HEIGHT * WIDTH + (x + i % w) % WIDTH];
            self.vram[(ty + i / w) % HEIGHT * WIDTH + (tx + i % w) % WIDTH] = word;
        }
    }

    /// `PutDrawEnv`: where and how the next lists draw; it may clear that place.
    pub fn target(&mut self, cpu: &Cpu, env: u32) {
        let v = |i: u32| cpu.i16(env + 2 * i);
        let [x, y, w, h] = [v(0), v(1), v(2), v(3)];
        self.limit = [x, y, x + w - 1, y + h - 1].map(|v| v.max(0));
        self.limit[2] = self.limit[2].min(WIDTH as i32 - 1);
        self.limit[3] = self.limit[3].min(HEIGHT as i32 - 1);
        self.offset = [v(4), v(5)];
        let part = |at: u32, size: u32| [(-v(size)) as u8 & 0xf8, v(at) as u8 & 0xf8];
        let [across, down] = [part(6, 8), part(7, 9)];
        self.window = [[across[0], down[0]], [across[1], down[1]]];
        self.page = cpu.u16(env + 20) & 0x1ff | u16::from(cpu.u8(env + 22) != 0) << 9;
        self.mask = [false; 2];
        if cpu.u8(env + 24) != 0 && w > 0 && h > 0 {
            let rgb = [25, 26, 27].map(|i| i32::from(cpu.u8(env + i)));
            self.fill([x, y, w, h].map(|v| v.max(0) as usize), five(rgb));
        }
    }

    /// `DrawOTag`.
    pub fn list(&mut self, cpu: &Cpu, mut at: u32) {
        self.touch_limit();
        let mut words = [0; 255];
        // (a broken list may be a ring)
        for _ in 0..0x2_0000 {
            let tag = cpu.u32(at);
            let size = (tag >> 24) as usize;
            (1..).zip(&mut words[..size]).for_each(|(i, w)| *w = cpu.u32(at + 4 * i));
            let mut rest = &words[..size];
            while !rest.is_empty() {
                let used = self.primitive(rest).clamp(1, rest.len());
                rest = &rest[used..];
            }
            if tag & 0x80_0000 != 0 {
                break;
            }
            at = tag & 0xff_ffff;
        }
    }

    fn corner(&self, w: u32, rgb: [i32; 3]) -> Corner {
        let [r, g, b] = rgb;
        Corner { x: signed(w) + self.offset[0], y: signed(w >> 16) + self.offset[1], is: [0, 0, r, g, b] }
    }

    fn texels(&self, clut: u16) -> Texels {
        let [[k0, k1], [s0, s1]] = self.window;
        let page = usize::from(self.page);
        Texels {
            keep: [!k0, !k1],
            or: [s0 & k0, s1 & k1],
            page: [(page & 15) * 64, (page >> 4 & 1) * 256],
            clut: [usize::from(clut & 63) * 16, usize::from(clut >> 6 & 511) * WIDTH],
        }
    }
    /// The word of the texture at a texel, 0: nothing to draw.
    #[inline(always)]
    fn texel<const KIND: u8>(&self, t: &Texels, u: i32, v: i32) -> u16 {
        let (u, v) = (usize::from(u as u8 & t.keep[0] | t.or[0]), usize::from(v as u8 & t.keep[1] | t.or[1]));
        let row = (t.page[1] + v) * WIDTH;
        let at = |row: usize, x: usize| self.vram[(row + x % WIDTH) % PIXELS];
        let index = match KIND {
            FOUR => at(row, t.page[0] + u / 4) >> (u % 4 * 4) & 15,
            EIGHT => at(row, t.page[0] + u / 2) >> (u % 2 * 8) & 255,
            _ => return at(row, t.page[0] + u),
        };
        at(t.clut[1], t.clut[0] + usize::from(index))
    }

    /// Pixels of a row, all inside the limit: `is` at the first one and how it changes to the next (with [`ONE`]).
    fn row(&mut self, p: Paint, y: i32, xs: [i32; 2], is: [i32; 5], step: [i32; 5]) {
        if xs[0] >= xs[1] {
            return;
        }
        let kind = match (p.textured, self.page >> 7 & 3) {
            (false, _) => PLAIN,
            (_, 0) => FOUR,
            (_, 1) => EIGHT,
            _ => WHOLE,
        };
        macro_rules! pick {
            ($kind:expr) => {
                match (p.tinted, p.semi) {
                    (false, false) => self.pixels::<{ $kind }, false, false>(p, y, xs, is, step),
                    (false, true) => self.pixels::<{ $kind }, false, true>(p, y, xs, is, step),
                    (true, false) => self.pixels::<{ $kind }, true, false>(p, y, xs, is, step),
                    (true, true) => self.pixels::<{ $kind }, true, true>(p, y, xs, is, step),
                }
            };
        }
        match kind {
            PLAIN => pick!(PLAIN),
            FOUR => pick!(FOUR),
            EIGHT => pick!(EIGHT),
            _ => pick!(WHOLE),
        }
    }
    fn pixels<const KIND: u8, const TINTED: bool, const SEMI: bool>(
        &mut self,
        p: Paint,
        y: i32,
        [start, end]: [i32; 2],
        mut is: [i32; 5],
        step: [i32; 5],
    ) {
        let texels = self.texels(p.clut);
        let dither = if p.dither { DITHER[(y & 3) as usize] } else { [0; 4] };
        let way = self.page >> 5 & 3;
        let [set, kept] = self.mask;
        let set = u16::from(set) << 15;
        for x in start..end {
            let [u, v, r, g, b] = is.map(|v| v >> 12);
            (0..5).for_each(|k| is[k] = is[k].wrapping_add(step[k]));
            let at = (y as usize * WIDTH + x as usize) % PIXELS;
            let below = self.vram[at];
            if kept && below & 0x8000 != 0 {
                continue;
            }
            let more = dither[(x & 3) as usize];
            let cut = |c: i32| ((c + more) >> 3).clamp(0, 31) as u16;
            let mut c = if KIND == PLAIN {
                cut(r) | cut(g) << 5 | cut(b) << 10
            } else {
                let t = self.texel::<KIND>(&texels, u, v);
                if t == 0 {
                    continue;
                }
                if TINTED {
                    let part = |k: u16, c: i32| cut((i32::from(t >> k & 31) * c) >> 4) << k;
                    t & 0x8000 | part(0, r) | part(5, g) | part(10, b)
                } else {
                    t
                }
            };
            if SEMI && (KIND == PLAIN || c & 0x8000 != 0) {
                let mix = |k: u16| {
                    let (b, f) = (below >> k & 31, c >> k & 31);
                    match way {
                        0 => (b + f) / 2,
                        1 => (b + f).min(31),
                        2 => b.saturating_sub(f),
                        _ => (b + f / 4).min(31),
                    }
                };
                c = c & 0x8000 | mix(0) | mix(5) << 5 | mix(10) << 10;
            }
            self.vram[at] = c | set;
        }
    }

    fn triangle(&mut self, p: Paint, t: [Corner; 3]) {
        let [a, b, c] = t;
        // (the GPU leaves out what is this large)
        let size = |v: [i32; 3]| v.into_iter().max().unwrap_or(0) - v.into_iter().min().unwrap_or(0);
        if size(t.map(|c| c.x)) >= 1024 || size(t.map(|c| c.y)) >= 512 {
            return;
        }
        // (sides under 1024 and 512, values under 256: everything here fits 32 bits)
        let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
        if area == 0 {
            return;
        }
        // how much each value changes over a pixel to the right and one down
        let step: [[i32; 2]; 5] = std::array::from_fn(|k| {
            let (ab, ac) = (b.is[k] - a.is[k], c.is[k] - a.is[k]);
            let right = ab * (c.y - a.y) - ac * (b.y - a.y);
            let down = ac * (b.x - a.x) - ab * (c.x - a.x);
            [right * ONE / area, down * ONE / area]
        });
        let from = t.into_iter().min_by_key(|c| c.x).unwrap_or(a);
        let [left, top, right, bottom] = self.limit;
        let first = a.y.min(b.y).min(c.y).max(top);
        let last = a.y.max(b.y).max(c.y).min(bottom + 1);
        for y in first..last {
            // where the row meets the sides; the pixels on the left one are inside, those on the right one are not
            let mut ends = [i32::MAX, i32::MIN];
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let (p, q) = if p.y < q.y { (p, q) } else { (q, p) };
                if (p.y..q.y).contains(&y) {
                    let (over, high) = ((q.x - p.x) * (y - p.y), q.y - p.y);
                    let x = p.x - (-over).div_euclid(high);
                    ends = [ends[0].min(x), ends[1].max(x)];
                }
            }
            let (start, end) = (ends[0].max(left), ends[1].min(right + 1));
            // (far outside the triangle a value may not fit; inside, where the pixels are, it does)
            let is = std::array::from_fn(|k| {
                let go =
                    i64::from(step[k][0]) * i64::from(start - from.x) + i64::from(step[k][1]) * i64::from(y - from.y);
                (i64::from(from.is[k]) * i64::from(ONE) + i64::from(ONE / 2) + go) as i32
            });
            self.row(p, y, [start, end], is, step.map(|s| s[0]));
        }
    }

    fn line(&mut self, p: Paint, a: Corner, b: Corner) {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let long = dx.abs().max(dy.abs());
        if dx.abs() >= 1024 || dy.abs() >= 512 {
            return;
        }
        let [left, top, right, bottom] = self.limit;
        for i in 0..=long {
            let part = |from: i32, to: i32| {
                let half = (i64::from(from) * 2 + 1) * i64::from(long.max(1)) + 2 * i64::from(to - from) * i64::from(i);
                half.div_euclid(2 * i64::from(long.max(1))) as i32
            };
            let (x, y) = (part(a.x, b.x), part(a.y, b.y));
            if (left..=right).contains(&x) && (top..=bottom).contains(&y) {
                self.row(p, y, [x, x + 1], std::array::from_fn(|k| part(a.is[k], b.is[k]) * ONE), [0; 5]);
            }
        }
    }

    /// Draws the first of these commands; how many words it has.
    fn primitive(&mut self, w: &[u32]) -> usize {
        let at = |i: usize| w.get(i).copied().unwrap_or(0);
        let op = at(0) >> 24;
        let bit = |b: u32| op >> b & 1 != 0;
        let place = |v: u32| [(v & 0x3ff) as usize, (v >> 16 & 0x1ff) as usize];
        let rgb = color(at(0));
        let mut p = Paint { semi: bit(1), textured: bit(2), tinted: !bit(0), ..Paint::default() };
        match op {
            2 => {
                let ([x, y], [w, h]) = (place(at(1)), place(at(2)));
                self.fill([x & !15, y, (w + 15) & !15, h], five(rgb));
                3
            }
            0x20..=0x3f => {
                let (shaded, corners) = (bit(4), if bit(3) { 4 } else { 3 });
                let mut c = [Corner::default(); 4];
                let mut i = 1;
                for (k, c) in c.iter_mut().enumerate().take(corners) {
                    let own = if shaded && k > 0 {
                        i += 1;
                        color(at(i - 1))
                    } else {
                        rgb
                    };
                    *c = self.corner(at(i), own);
                    i += 1;
                    if p.textured {
                        let word = at(i);
                        (c.is[0], c.is[1]) = ((word & 0xff) as i32, (word >> 8 & 0xff) as i32);
                        match k {
                            0 => p.clut = (word >> 16) as u16 & 0x7fff,
                            1 => self.page = self.page & !0x1ff | (word >> 16) as u16 & 0x1ff,
                            _ => {}
                        }
                        i += 1;
                    }
                }
                p.dither = self.page & 0x200 != 0 && (shaded || p.textured && p.tinted);
                self.triangle(p, [c[0], c[1], c[2]]);
                if corners == 4 {
                    self.triangle(p, [c[1], c[2], c[3]]);
                }
                i
            }
            0x40..=0x5f => {
                let (shaded, chain) = (bit(4), bit(3));
                p.textured = false;
                p.dither = shaded && self.page & 0x200 != 0;
                let (mut from, mut c, mut i) = (self.corner(at(1), rgb), rgb, 2);
                loop {
                    if shaded {
                        c = color(at(i));
                        i += 1;
                    }
                    let to = self.corner(at(i), c);
                    i += 1;
                    self.line(p, from, to);
                    from = to;
                    if !chain || i >= w.len() || at(i) & 0xf000_f000 == 0x5000_5000 {
                        return i + usize::from(chain);
                    }
                }
            }
            0x60..=0x7f => {
                let from = self.corner(at(1), rgb);
                let (mut i, mut uv) = (2, 0);
                if p.textured {
                    (uv, p.clut) = (at(2), (at(2) >> 16) as u16 & 0x7fff);
                    i += 1;
                }
                let size = match op >> 3 & 3 {
                    0 => {
                        i += 1;
                        place(at(i - 1)).map(|v| v as i32)
                    }
                    1 => [1; 2],
                    2 => [8; 2],
                    _ => [16; 2],
                };
                let [left, top, right, bottom] = self.limit;
                let [r, g, b] = rgb;
                let xs = [from.x.max(left), (from.x + size[0]).min(right + 1)];
                for y in from.y.max(top)..(from.y + size[1]).min(bottom + 1) {
                    let (u, v) = ((uv & 0xff) as i32 + xs[0] - from.x, (uv >> 8 & 0xff) as i32 + y - from.y);
                    self.row(p, y, xs, [u, v, r, g, b].map(|v| v * ONE), [ONE, 0, 0, 0, 0]);
                }
                i
            }
            0x80 => {
                let [from, to, size] = [1, 2, 3].map(|i| place(at(i)));
                self.copy([from[0], from[1], size[0], size[1]], to);
                4
            }
            0xa0 => {
                let ([x, y], [wide, high]) = (place(at(1)), place(at(2)));
                self.touch([x, y, wide, high]);
                for i in 0..wide * high {
                    let word = (at(3 + i / 2) >> (i % 2 * 16)) as u16;
                    self.vram[(y + i / wide) % HEIGHT * WIDTH + (x + i % wide) % WIDTH] = word;
                }
                3 + (wide * high).div_ceil(2)
            }
            0xe1 => {
                self.page = at(0) as u16 & 0x3ff;
                1
            }
            0xe2 => {
                let part = |k: u32| (at(0) >> k & 31) as u8 * 8;
                self.window = [[part(0), part(5)], [part(10), part(15)]];
                1
            }
            0xe3 | 0xe4 => {
                let k = if op == 0xe3 { 0 } else { 2 };
                self.limit[k] = (at(0) & 0x3ff) as i32;
                self.limit[k + 1] = (at(0) >> 10 & 0x1ff) as i32;
                self.touch_limit();
                1
            }
            0xe5 => {
                self.offset = [signed(at(0)), signed(at(0) >> 11)];
                1
            }
            0xe6 => {
                self.mask = [at(0) & 1 != 0, at(0) & 2 != 0];
                1
            }
            _ => 1,
        }
    }
}
