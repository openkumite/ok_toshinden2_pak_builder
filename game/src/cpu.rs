//! Runs the disc's own program: a MIPS R3000 without its hardware, and the vector unit (GTE).
//! A load's result is there at once: the compiler of 1996 never read the old value.
#![allow(clippy::indexing_slicing)] // registers are masked to 5 bits, addresses to the size of the memory

use anyhow::{Result, bail, ensure};

/// Stands at the start of every function that the host runs instead (no instruction of the R3000).
pub const HOOK: u32 = 0xfc00_0000;
/// Where a call by the host returns to: a hook in the memory that was the system's.
const HOME: u32 = 0x8000_0040;

/// An array on the heap, made there.
pub fn zeros<T: Clone + Default, const N: usize>() -> Box<[T; N]> {
    match vec![T::default(); N].try_into() {
        Ok(a) => a,
        Err(_) => unreachable!("N of them"),
    }
}

/// The memories' sizes are known and a few bytes larger than their places: a masked place needs no check.
pub struct Cpu {
    ram: Box<[u8; 0x20_0004]>,
    scratch: Box<[u8; 0x404]>,
    /// The ports from 0x1f801000 on: what was written.
    ports: Box<[u8; 0x1004]>,
    pub r: [u32; 32],
    hi: u32,
    lo: u32,
    pc: u32,
    next: u32,
    gte: Gte,
    /// The sound chip's writes that matter when they are made: a port and its value.
    pub keyed: Vec<(u32, u16)>,
}

/// What a replaced function does.
pub enum Then {
    /// Its result is in register 2.
    Return,
    /// It is called again when the program goes on.
    Wait,
}

/// The functions replaced by the host.
pub trait Host {
    fn call(&mut self, cpu: &mut Cpu, pc: u32) -> Result<Then>;
}

macro_rules! access {
    ($get:ident, $set:ident, $t:ty) => {
        #[inline(always)]
        pub fn $get(&self, a: u32) -> $t {
            const N: usize = size_of::<$t>();
            let a = a & 0x1fff_ffff;
            let mut b = [0; N];
            if a < 0x80_0000 {
                let at = a as usize & 0x1f_ffff;
                b.copy_from_slice(&self.ram[at..at + N]);
            } else if a >> 12 == 0x1f800 {
                let at = a as usize & 0x3ff;
                b.copy_from_slice(&self.scratch[at..at + N]);
            } else if a >> 12 == 0x1f801 {
                let at = a as usize & 0xfff;
                b.copy_from_slice(&self.ports[at..at + N]);
            } // else the system's ROM: it is not there
            <$t>::from_le_bytes(b)
        }
        #[inline(always)]
        pub fn $set(&mut self, a: u32, v: $t) {
            const N: usize = size_of::<$t>();
            let a = a & 0x1fff_ffff;
            let b = v.to_le_bytes();
            if a < 0x80_0000 {
                let at = a as usize & 0x1f_ffff;
                self.ram[at..at + N].copy_from_slice(&b);
            } else if a >> 12 == 0x1f800 {
                let at = a as usize & 0x3ff;
                self.scratch[at..at + N].copy_from_slice(&b);
            } else if a >> 12 == 0x1f801 {
                if (0xd88..0xd90).contains(&(a & 0xfff)) {
                    self.keyed.push((a & 0xffe, v as u16));
                }
                let at = a as usize & 0xfff;
                self.ports[at..at + N].copy_from_slice(&b);
            }
        }
    };
}

impl Cpu {
    /// Ready to run a program (a PS-X EXE).
    pub fn new(exe: &[u8]) -> Result<Self> {
        let word = |at: usize| exe.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let (Some(pc), Some(to), Some(stack), Some(body)) = (word(0x10), word(0x18), word(0x30), exe.get(0x800..))
        else {
            bail!("no program")
        };
        ensure!(exe.starts_with(b"PS-X EXE") && body.len() < 0x20_0000, "no program");
        // a few bytes more: an access never runs over the end
        let mut cpu = Self {
            ram: zeros(),
            scratch: zeros(),
            ports: zeros(),
            r: [0; 32],
            hi: 0,
            lo: 0,
            pc,
            next: pc.wrapping_add(4),
            gte: Gte::default(),
            keyed: vec![],
        };
        cpu.write(to, body);
        cpu.r[29] = stack;
        cpu.r[30] = stack;
        cpu.set_u32(HOME, HOOK);
        Ok(cpu)
    }
    pub fn write(&mut self, to: u32, data: &[u8]) {
        let at = to as usize & 0x1f_ffff;
        let end = (at + data.len()).min(0x20_0000);
        self.ram[at..end].copy_from_slice(&data[..end - at]);
    }
    pub fn bytes(&self, from: u32, len: usize) -> &[u8] {
        let at = from as usize & 0x1f_ffff;
        &self.ram[at..(at + len).min(0x20_0000)]
    }
    access!(u8, set_u8, u8);
    access!(u16, set_u16, u16);
    access!(u32, set_u32, u32);
    pub fn i16(&self, a: u32) -> i32 {
        self.u16(a) as i16 as i32
    }
    pub fn text(&self, at: u32) -> String {
        (at..).map(|a| self.u8(a)).take_while(|&b| b != 0).take(256).map(char::from).collect()
    }
    /// The vector unit's control registers.
    pub fn set_gte(&mut self, i: usize, v: u32) {
        self.gte.set_control(i, v);
    }

    /// One of the vector unit's three matrices, by its first register.
    pub fn gte_matrix(&self, at: usize) -> [[i64; 3]; 3] {
        self.gte.matrix(at)
    }
    /// The host runs this function instead.
    pub fn hook(&mut self, function: u32) {
        self.set_u32(function, HOOK);
    }

    /// An interrupt: calls a function between two instructions of the program.
    pub fn interrupt(&mut self, host: &mut impl Host, pc: u32, args: [u32; 2]) -> Result<()> {
        let (r, hi, lo, at, next) = (self.r, self.hi, self.lo, self.pc, self.next);
        self.r[31] = HOME;
        self.r[4..6].copy_from_slice(&args);
        self.r[29] = self.r[29].wrapping_sub(0x100);
        (self.pc, self.next) = (pc, pc.wrapping_add(4));
        self.run(host)?;
        ensure!(self.pc == HOME, "the interrupt waits");
        (self.r, self.hi, self.lo, self.pc, self.next) = (r, hi, lo, at, next);
        Ok(())
    }

    /// Runs until the host waits, or to the end of an interrupt.
    #[allow(clippy::too_many_lines)] // one arm an instruction
    pub fn run(&mut self, host: &mut impl Host) -> Result<()> {
        let (mut pc, mut next) = (self.pc, self.next);
        for _ in 0..200_000_000u32 {
            let w = self.u32(pc);
            let here = pc;
            pc = next;
            next = next.wrapping_add(4);
            let (s, t, d) = ((w >> 21 & 31) as usize, (w >> 16 & 31) as usize, (w >> 11 & 31) as usize);
            let (rs, rt) = (self.r[s], self.r[t]);
            let imm = w as u16 as i16 as i32 as u32;
            let at = rs.wrapping_add(imm);
            let branch = here.wrapping_add(4).wrapping_add(imm << 2);
            match w >> 26 {
                0 => {
                    let sh = w >> 6 & 31;
                    let v = match w & 63 {
                        0 => rt << sh,
                        2 => rt >> sh,
                        3 => ((rt as i32) >> sh) as u32,
                        4 => rt << (rs & 31),
                        6 => rt >> (rs & 31),
                        7 => ((rt as i32) >> (rs & 31)) as u32,
                        8 => {
                            next = rs;
                            self.r[d]
                        }
                        9 => {
                            next = rs;
                            here.wrapping_add(8)
                        }
                        // interrupts off and on
                        0xc => 1,
                        // the compiler's checks of a division
                        0xd => bail!("break at {here:08x}"),
                        0x10 => self.hi,
                        0x11 => {
                            self.hi = rs;
                            self.r[d]
                        }
                        0x12 => self.lo,
                        0x13 => {
                            self.lo = rs;
                            self.r[d]
                        }
                        0x18 => {
                            let v = i64::from(rs as i32) * i64::from(rt as i32);
                            (self.hi, self.lo) = ((v >> 32) as u32, v as u32);
                            self.r[d]
                        }
                        0x19 => {
                            let v = u64::from(rs) * u64::from(rt);
                            (self.hi, self.lo) = ((v >> 32) as u32, v as u32);
                            self.r[d]
                        }
                        0x1a => {
                            let (a, b) = (rs as i32, rt as i32);
                            (self.lo, self.hi) = if b == 0 {
                                (if a < 0 { 1 } else { u32::MAX }, rs)
                            } else {
                                (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u32)
                            };
                            self.r[d]
                        }
                        0x1b => {
                            (self.lo, self.hi) =
                                (rs.checked_div(rt).unwrap_or(u32::MAX), rs.checked_rem(rt).unwrap_or(rs));
                            self.r[d]
                        }
                        0x20 | 0x21 => rs.wrapping_add(rt),
                        0x22 | 0x23 => rs.wrapping_sub(rt),
                        0x24 => rs & rt,
                        0x25 => rs | rt,
                        0x26 => rs ^ rt,
                        0x27 => !(rs | rt),
                        0x2a => u32::from((rs as i32) < rt as i32),
                        0x2b => u32::from(rs < rt),
                        _ => bail!("instruction {w:08x} at {here:08x}"),
                    };
                    self.r[if w & 63 == 0xc { 2 } else { d }] = v;
                }
                1 => {
                    if (rs as i32) < 0 && t & 1 == 0 || (rs as i32) >= 0 && t & 1 == 1 {
                        next = branch;
                    }
                    if t & 0x1e == 0x10 {
                        self.r[31] = here.wrapping_add(8);
                    }
                }
                op @ (2 | 3) => {
                    next = here & 0xf000_0000 | (w & 0x3ff_ffff) << 2;
                    if op == 3 {
                        self.r[31] = here.wrapping_add(8);
                    }
                }
                4 if rs == rt => next = branch,
                5 if rs != rt => next = branch,
                6 if rs as i32 <= 0 => next = branch,
                7 if rs as i32 > 0 => next = branch,
                4..=7 => {}
                8 | 9 => self.r[t] = at,
                0xa => self.r[t] = u32::from((rs as i32) < imm as i32),
                0xb => self.r[t] = u32::from(rs < imm),
                0xc => self.r[t] = rs & w & 0xffff,
                0xd => self.r[t] = rs | w & 0xffff,
                0xe => self.r[t] = rs ^ w & 0xffff,
                0xf => self.r[t] = w << 16,
                0x10 => {} // the system's: interrupts
                0x12 => match s {
                    0 => self.r[t] = self.gte.data(d),
                    2 => self.r[t] = self.gte.c[d],
                    4 => self.gte.set_data(d, rt),
                    6 => self.gte.set_control(d, rt),
                    _ if s & 16 != 0 => self.gte.run(w),
                    _ => bail!("vector instruction {w:08x} at {here:08x}"),
                },
                0x20 => self.r[t] = self.u8(at) as i8 as i32 as u32,
                0x21 => self.r[t] = self.i16(at) as u32,
                0x22 => {
                    let k = (at & 3) * 8;
                    self.r[t] = self.u32(at & !3) << (24 - k) | rt & (0x00ff_ffffu32 >> k);
                }
                0x23 => self.r[t] = self.u32(at),
                0x24 => self.r[t] = self.u8(at).into(),
                0x25 => self.r[t] = self.u16(at).into(),
                0x26 => {
                    let k = (at & 3) * 8;
                    self.r[t] = self.u32(at & !3) >> k | rt & !(u32::MAX >> k);
                }
                0x28 => self.set_u8(at, rt as u8),
                0x29 => self.set_u16(at, rt as u16),
                0x2a => {
                    let k = (at & 3) * 8;
                    let old = self.u32(at & !3);
                    self.set_u32(at & !3, rt >> (24 - k) | old & (0xffff_ff00u32 << k));
                }
                0x2b => self.set_u32(at, rt),
                0x2e => {
                    let k = (at & 3) * 8;
                    let old = self.u32(at & !3);
                    self.set_u32(at & !3, rt << k | old & !(u32::MAX << k));
                }
                0x32 => {
                    let v = self.u32(at);
                    self.gte.set_data(t, v);
                }
                0x3a => {
                    let v = self.gte.data(t);
                    self.set_u32(at, v);
                }
                0x3f => {
                    (self.pc, self.next) = (here, pc);
                    if here == HOME {
                        return Ok(());
                    }
                    match host.call(self, here)? {
                        Then::Wait => return Ok(()),
                        Then::Return => {
                            pc = self.r[31];
                            next = pc.wrapping_add(4);
                        }
                    }
                }
                _ => bail!("instruction {w:08x} at {here:08x}"),
            }
            self.r[0] = 0;
        }
        bail!("the program hangs at {pc:08x}")
    }
}

/// The vector unit's registers.
#[derive(Clone, Default)]
struct Gte {
    v: [[i32; 3]; 3],
    ir: [i32; 4],
    mac: [i32; 4],
    sxy: [u32; 3],
    sz: [u32; 4],
    other: [u32; 32],
    c: [u32; 32],
}
const ERRORS: u32 = 0x7f87_e000;
impl Gte {
    fn data(&self, i: usize) -> u32 {
        match i {
            0 | 2 | 4 => (self.v[i / 2][0] as u32 & 0xffff) | (self.v[i / 2][1] as u32) << 16,
            1 | 3 | 5 => self.v[i / 2][2] as u32,
            8..=11 => self.ir[i - 8] as u32,
            12..=14 => self.sxy[i - 12],
            15 => self.sxy[2],
            16..=19 => self.sz[i - 16],
            24..=27 => self.mac[i - 24] as u32,
            28 | 29 => (1..4).map(|k| ((self.ir[k] >> 7).clamp(0, 31) as u32) << (5 * (k - 1))).sum(),
            31 => {
                let v = self.other[30];
                if v as i32 >= 0 { v.leading_zeros() } else { v.leading_ones() }
            }
            _ => self.other[i],
        }
    }
    fn set_data(&mut self, i: usize, v: u32) {
        let low = v as i16 as i32;
        match i {
            0 | 2 | 4 => (self.v[i / 2][0], self.v[i / 2][1]) = (low, v as i32 >> 16),
            1 | 3 | 5 => self.v[i / 2][2] = low,
            8..=11 => self.ir[i - 8] = low,
            12..=14 => self.sxy[i - 12] = v,
            15 => self.sxy = [self.sxy[1], self.sxy[2], v],
            16..=19 => self.sz[i - 16] = v & 0xffff,
            24..=27 => self.mac[i - 24] = v as i32,
            28 => (1..4).for_each(|k| self.ir[k] = ((v >> (5 * (k - 1)) & 31) << 7) as i32),
            _ => self.other[i] = v,
        }
    }
    fn set_control(&mut self, i: usize, v: u32) {
        self.c[i] = match i {
            4 | 12 | 20 | 26 | 27 | 29 | 30 => v as i16 as i32 as u32,
            31 => v & 0x7fff_f000 | u32::from(v & ERRORS != 0) << 31,
            _ => v,
        };
    }
    fn matrix(&self, at: usize) -> [[i64; 3]; 3] {
        let half = |i: usize| i64::from((self.c[at + i / 2] >> (16 * (i % 2))) as i16);
        std::array::from_fn(|r| std::array::from_fn(|c| half(r * 3 + c)))
    }
    fn flag(&mut self, bit: u32) {
        self.c[31] |= 1 << bit;
    }
    /// `t` + `m` * `v`, to MAC and IR.
    fn mul(&mut self, m: [[i64; 3]; 3], v: [i64; 3], t: [i64; 3], sf: u32, lm: bool) -> [i64; 3] {
        let mut full = [0; 3];
        // (a product is 2^30 at most: with a near `t` nothing below leaves the 44 bits)
        let near = t.iter().all(|t| t.abs() < 1 << 30);
        for i in 0..3 {
            let mut a = t[i] << 12;
            if near {
                full[i] = a + m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2];
                self.mac[i + 1] = (full[i] >> sf) as i32;
                self.ir[i + 1] = self.limit(self.mac[i + 1], lm, 24 - i as u32);
                continue;
            }
            for k in 0..3 {
                a += m[i][k] * v[k];
                if a > 0x7ff_ffff_ffff {
                    self.flag(30 - i as u32);
                } else if a < -0x800_0000_0000 {
                    self.flag(27 - i as u32);
                }
                // 44 bits
                a = a << 20 >> 20;
            }
            full[i] = a;
            self.mac[i + 1] = (a >> sf) as i32;
            self.ir[i + 1] = self.limit(self.mac[i + 1], lm, 24 - i as u32);
        }
        full
    }
    fn limit(&mut self, v: i32, lm: bool, bit: u32) -> i32 {
        let c = v.clamp(if lm { 0 } else { -0x8000 }, 0x7fff);
        if c != v {
            self.flag(bit);
        }
        c
    }
    fn project(&mut self, v: usize, sf: u32, lm: bool, last: bool) {
        let t = [5, 6, 7].map(|i| i64::from(self.c[i] as i32));
        let full = self.mul(self.matrix(0), self.v[v].map(i64::from), t, sf, lm);
        let z = full[2] >> 12;
        let depth = z.clamp(0, 0xffff);
        if z != depth {
            self.flag(18);
        }
        self.sz = [self.sz[1], self.sz[2], self.sz[3], depth as u32];
        let h = self.c[26] & 0xffff;
        let n = i64::from(self.divide(h, depth as u32));
        let mut at = [0; 2];
        for k in 0..2 {
            let mac = n * i64::from(self.ir[k + 1]) + i64::from(self.c[24 + k] as i32);
            self.mac[0] = mac as i32;
            let s = mac >> 16;
            at[k] = s.clamp(-0x400, 0x3ff);
            if at[k] != s {
                self.flag(14 - k as u32);
            }
        }
        self.sxy = [self.sxy[1], self.sxy[2], at[0] as u32 & 0xffff | (at[1] as u32) << 16];
        if last {
            let mac = n * i64::from(self.c[27] as i32) + i64::from(self.c[28] as i32);
            self.mac[0] = mac as i32;
            let p = mac >> 12;
            self.ir[0] = p.clamp(0, 0x1000) as i32;
            if i64::from(self.ir[0]) != p {
                self.flag(12);
            }
        }
    }
    /// The unit's own division: Newton's, from a table.
    fn divide(&mut self, h: u32, z: u32) -> u32 {
        if h >= z * 2 {
            self.flag(17);
            return 0x1_ffff;
        }
        let shift = (z as u16).leading_zeros();
        let (n, d) = (u64::from(h) << shift, z << shift);
        let i = (d - 0x7fc0) >> 7;
        let table = (0x40000 / (i + 0x100)).div_ceil(2).saturating_sub(0x101);
        let u = table as i64 + 0x101;
        let d = (0x200_0080 - i64::from(d) * u) >> 8;
        let d = (0x80 + d * u) >> 8;
        ((n * d as u64 + 0x8000) >> 16).min(0x1_ffff) as u32
    }
    /// The lights' color on a normal, to IR.
    fn light(&mut self, v: usize, sf: u32, lm: bool) {
        self.mul(self.matrix(8), self.v[v].map(i64::from), [0; 3], sf, lm);
        self.ambient(sf, lm);
    }
    fn ambient(&mut self, sf: u32, lm: bool) {
        let ir = [1, 2, 3].map(|i| i64::from(self.ir[i]));
        let back = [13, 14, 15].map(|i| i64::from(self.c[i] as i32));
        self.mul(self.matrix(16), ir, back, sf, lm);
    }
    /// The own color in the light of IR; `far`: and on its way to the far color.
    fn tint(&mut self, sf: u32, lm: bool, far: bool) {
        let own = self.other[6].to_le_bytes();
        let lit = [0, 1, 2].map(|i| i64::from(i32::from(own[i]) * self.ir[i + 1]) << 4);
        self.blend(lit, sf, lm, far);
    }
    fn blend(&mut self, mut color: [i64; 3], sf: u32, lm: bool, far: bool) {
        if far {
            for i in 0..3 {
                let way = ((i64::from(self.c[21 + i] as i32) << 12) - color[i]) >> sf;
                color[i] += i64::from(self.limit(way as i32, false, 24 - i as u32) * self.ir[0]);
            }
        }
        for i in 0..3 {
            self.mac[i + 1] = (color[i] >> sf) as i32;
            self.ir[i + 1] = self.limit(self.mac[i + 1], lm, 24 - i as u32);
        }
    }
    /// MAC as the next color to draw with.
    fn push(&mut self) {
        let mut out = self.other[6].to_le_bytes();
        for i in 0..3 {
            let c = self.mac[i + 1] >> 4;
            out[i] = c.clamp(0, 255) as u8;
            if i32::from(out[i]) != c {
                self.flag(21 - i as u32);
            }
        }
        self.other.copy_within(21..23, 20);
        self.other[22] = u32::from_le_bytes(out);
    }
    fn run(&mut self, w: u32) {
        self.c[31] = 0;
        let (sf, lm) = (if w >> 19 & 1 == 1 { 12 } else { 0 }, w >> 10 & 1 == 1);
        match w & 63 {
            1 => self.project(0, sf, lm, true),
            0x30 => (0..3).for_each(|i| self.project(i, sf, lm, i == 2)),
            0x12 => {
                let m = self.matrix([0, 8, 16, 0][(w >> 17 & 3) as usize]);
                let v = match w >> 15 & 3 {
                    3 => [self.ir[1], self.ir[2], self.ir[3]],
                    i => self.v[i as usize],
                };
                let t = [Some(5), Some(13), Some(21), None][(w >> 13 & 3) as usize];
                let t = t.map_or([0; 3], |t| [0, 1, 2].map(|i| i64::from(self.c[t + i] as i32)));
                self.mul(m, v.map(i64::from), t, sf, lm);
            }
            6 => {
                let [a, b, c] = self.sxy.map(|v| (i64::from(v as i16), i64::from(v as i32 >> 16)));
                self.mac[0] = (a.0 * (b.1 - c.1) + b.0 * (c.1 - a.1) + c.0 * (a.1 - b.1)) as i32;
            }
            op @ (0x2d | 0x2e) => {
                let (from, k) = if op == 0x2d { (1, 29) } else { (0, 30) };
                let sum: i64 = self.sz[from..].iter().map(|&z| i64::from(z)).sum();
                let mac = sum * i64::from(self.c[k] as i32);
                self.mac[0] = mac as i32;
                self.other[7] = (mac >> 12).clamp(0, 0xffff) as u32;
            }
            // lit normals: alone, in the own color, and in the distance; one or three
            op @ (0x1e | 0x20 | 0x1b | 0x3f | 0x13 | 0x16) => {
                for i in 0..if matches!(op, 0x20 | 0x3f | 0x16) { 3 } else { 1 } {
                    self.light(i, sf, lm);
                    if !matches!(op, 0x1e | 0x20) {
                        self.tint(sf, lm, matches!(op, 0x13 | 0x16));
                    }
                    self.push();
                }
            }
            op @ (0x1c | 0x14 | 0x29) => {
                if op != 0x29 {
                    self.ambient(sf, lm);
                }
                self.tint(sf, lm, op != 0x1c);
                self.push();
            }
            op @ (0x10 | 0x2a) => {
                for _ in 0..if op == 0x2a { 3 } else { 1 } {
                    let own = self.other[if op == 0x2a { 20 } else { 6 }].to_le_bytes();
                    self.blend([0, 1, 2].map(|i| i64::from(own[i]) << 16), sf, lm, true);
                    self.push();
                }
            }
            0x11 => {
                self.blend([1, 2, 3].map(|i| i64::from(self.ir[i]) << 12), sf, lm, true);
                self.push();
            }
            // squares, and the cross product with the turn's diagonal
            0x28 => self.blend([1, 2, 3].map(|i| i64::from(self.ir[i]).pow(2)), sf, lm, false),
            0xc => {
                let (m, ir) = (self.matrix(0), self.ir.map(i64::from));
                let d = [m[0][0], m[1][1], m[2][2]];
                let cross = [ir[3] * d[1] - ir[2] * d[2], ir[1] * d[2] - ir[3] * d[0], ir[2] * d[0] - ir[1] * d[1]];
                self.blend(cross, sf, lm, false);
            }
            _ => {}
        }
        if self.c[31] & ERRORS != 0 {
            self.flag(31);
        }
    }
}
