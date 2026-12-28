//! The sound chip: 24 voices of 4-bit samples with their envelopes, from its registers and memory.
use crate::cpu::Cpu;

const RAM: usize = 0x8_0000;
const PORTS: u32 = 0x1f80_1c00;

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}
#[derive(Clone, Default)]
struct Voice {
    phase: Phase,
    level: i32,
    /// Samples until the envelope's next step.
    wait: u32,
    /// The next block, and where a loop goes back to.
    next: usize,
    back: usize,
    /// The last block's end: the voice stops after it.
    ends: bool,
    /// The block's samples after the last three of the one before.
    samples: [i16; 31],
    /// In 4096ths of a sample.
    at: u32,
}
pub struct Spu {
    ram: Vec<u8>,
    voices: [Voice; 24],
}

/// The envelope's step of a rate (0 to 127) and how many samples it takes.
fn rate(rate: u32, down: bool) -> (i32, u32) {
    let step = if down { !(7 - (rate & 3) as i32) } else { 7 - (rate & 3) as i32 };
    let shift = rate >> 2;
    (step << 11u32.saturating_sub(shift), 1 << shift.saturating_sub(11))
}

/// A volume's register, 1 the loudest.
pub fn volume(cpu: &Cpu, port: u32) -> f32 {
    f32::from((cpu.u16(PORTS + port) << 1) as i16) / 32768.
}

impl Voice {
    fn start(&mut self, at: usize) {
        *self = Self { phase: Phase::Attack, next: at, back: at, at: 28 << 12, ..Default::default() };
    }
    fn block(&mut self, ram: &[u8]) {
        if self.ends {
            (self.phase, self.level) = (Phase::Off, 0);
            return;
        }
        self.samples.copy_within(28.., 0);
        let Some(b) = ram.get(self.next..self.next + 16) else {
            self.phase = Phase::Off;
            return;
        };
        let (shift, filter) = (u32::from(b[0] & 15), usize::from(b[0] >> 4).min(4));
        let shift = if shift > 12 { 9 } else { shift };
        let (f0, f1) = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)][filter];
        for i in 0..28 {
            let nibble = b[2 + i / 2] >> (4 * (i % 2)) & 15;
            let v = i32::from((u16::from(nibble) << 12) as i16) >> shift;
            let (a, b) = (i32::from(self.samples[i + 2]), i32::from(self.samples[i + 1]));
            self.samples[i + 3] = (v + ((a * f0 + b * f1 + 32) >> 6)).clamp(-0x8000, 0x7fff) as i16;
        }
        if b[1] & 4 != 0 {
            self.back = self.next;
        }
        self.next += 16;
        if b[1] & 1 != 0 {
            self.next = self.back;
            self.ends = b[1] & 2 == 0;
        }
    }
    fn envelope(&mut self, lo: u32, hi: u32) {
        if self.wait > 1 {
            self.wait -= 1;
            return;
        }
        let top = ((lo & 15) as i32 + 1) << 11;
        let (r, exponential, down) = match self.phase {
            Phase::Off => return,
            Phase::Attack => (lo >> 8 & 0x7f, lo >> 15 != 0, false),
            Phase::Decay => ((lo >> 4 & 15) << 2, true, true),
            Phase::Sustain => (hi >> 6 & 0x7f, hi >> 15 != 0, hi >> 14 & 1 != 0),
            Phase::Release => ((hi & 31) << 2, hi >> 5 & 1 != 0, true),
        };
        let (mut step, mut wait) = rate(r, down);
        if exponential {
            if down {
                step = (step * self.level) >> 15;
            } else if self.level > 0x6000 {
                wait *= 4;
            }
        }
        self.wait = wait;
        self.level = (self.level + step).clamp(0, 0x7fff);
        self.phase = match self.phase {
            Phase::Attack if self.level == 0x7fff => Phase::Decay,
            Phase::Decay if self.level <= top => Phase::Sustain,
            Phase::Release if self.level == 0 => Phase::Off,
            p => p,
        };
    }
}

impl Default for Spu {
    fn default() -> Self {
        Self { ram: vec![0; RAM], voices: Default::default() }
    }
}
impl Spu {
    pub fn write(&mut self, at: usize, data: &[u8]) {
        let at = at.min(RAM);
        let end = (at + data.len()).min(RAM);
        self.ram[at..end].copy_from_slice(&data[..end - at]);
    }

    /// Starts and stops the voices as the program asked since the last call.
    pub fn keys(&mut self, cpu: &mut Cpu) {
        for (port, bits) in std::mem::take(&mut cpu.keyed) {
            for i in 0..16usize {
                let v = i + if port & 2 != 0 { 16 } else { 0 };
                if bits >> i & 1 == 0 || v >= 24 {
                    continue;
                }
                if port & 0xc == 0x8 {
                    self.voices[v].start(usize::from(cpu.u16(PORTS + v as u32 * 16 + 6)) * 8);
                } else if self.voices[v].phase != Phase::Off {
                    (self.voices[v].phase, self.voices[v].wait) = (Phase::Release, 0);
                }
            }
        }
    }

    /// Adds the next frames (44100 a second) to the mix.
    /// shortcut: no reverb (the game leaves it off) and no swept volumes, linear instead of Gaussian interpolation.
    pub fn mix(&mut self, cpu: &Cpu, out: &mut [[f32; 2]]) {
        let volume = |a| volume(cpu, a);
        let master = [volume(0x180), volume(0x182)];
        for (i, v) in self.voices.iter_mut().enumerate() {
            let at = i as u32 * 16;
            let gain = [volume(at) * master[0], volume(at + 2) * master[1]];
            let pitch = u32::from(cpu.u16(PORTS + at + 4)).min(0x4000);
            let (lo, hi) = (cpu.u16(PORTS + at + 8).into(), cpu.u16(PORTS + at + 10).into());
            for frame in &mut *out {
                if v.phase == Phase::Off {
                    break;
                }
                while v.at >= 28 << 12 {
                    v.at -= 28 << 12;
                    v.block(&self.ram);
                }
                let k = (v.at >> 12) as usize;
                let (a, b) = (f32::from(v.samples[k + 2]), f32::from(v.samples[k + 3]));
                let s = (a + (b - a) * (v.at & 0xfff) as f32 / 4096.) / 32768. * v.level as f32 / 32768.;
                frame[0] += s * gain[0];
                frame[1] += s * gain[1];
                v.envelope(lo, hi);
                v.at += pitch;
            }
        }
    }
}
