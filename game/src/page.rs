//! What is ours in the program's own menus: two more lines on the title, and pages in place of its options. The program
//! draws them itself, with its letters, by a few instructions of ours in the memory the system leaves free.
use crate::cpu::Cpu;

/// A line of text: 8 dots a letter, on a screen of 512 by 240.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: [u16; 2],
    pub color: Color,
    pub text: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Chosen = 1,
    Dark = 3,
    Plain = 7,
}
/// A filled box: its place, its size and its color.
pub type Box = ([u16; 4], [u8; 3]);

/// The title's lines: the original's last, and ours after it.
pub const SETTINGS: u8 = 4;
pub const PARTY: u8 = 5;
pub const ENDINGS: u8 = 6;
/// The title's line that is chosen.
pub const CURSOR: u32 = 0x1f80_0017;

/// Ours: the instructions, whether a page is shown, its texts and boxes, and the letters.
const TITLE: u32 = 0x8000_a000;
const OPTIONS: u32 = 0x8000_a080;
const SHOWN: u32 = 0x8000_a200;
const COLOR: u32 = 0x8000_a204;
const NAMES: [u32; 2] = [0x8000_a210, 0x8000_a220];
const LINES: u32 = 0x8000_a300;
const BOXES: u32 = 0x8000_a700;
const LETTERS: u32 = 0x8000_a900;
const MOST: [usize; 2] = [60, 12];

/// The program's own: text (list, pool, letters, x, y, color) and a box (list, x, y, w, h, red, green, blue).
const WRITE: u32 = 0x8017_b070;
const FILL: u32 = 0x8018_3a1c;

const ZERO: u32 = 0;
const V0: u32 = 2;
const A0: u32 = 4;
const A1: u32 = 5;
const A2: u32 = 6;
const A3: u32 = 7;
const S0: u32 = 16;
const S1: u32 = 17;
const S2: u32 = 18;
const S3: u32 = 19;
const S6: u32 = 22;
const S7: u32 = 23;
const SP: u32 = 29;
const FP: u32 = 30;
const V1: u32 = 3;

const fn imm(op: u32, to: u32, from: u32, v: u32) -> u32 {
    op << 26 | from << 21 | to << 16 | v & 0xffff
}
const fn add(to: u32, from: u32, v: u32) -> u32 {
    imm(9, to, from, v)
}
const fn load(to: u32, at: u32, from: u32) -> u32 {
    imm(0x23, to, from, at)
}
const fn half(to: u32, at: u32, from: u32) -> u32 {
    imm(0x21, to, from, at)
}
const fn store(what: u32, at: u32, from: u32) -> u32 {
    imm(0x2b, what, from, at)
}
const fn high(to: u32, v: u32) -> u32 {
    imm(0xf, to, 0, (v + 0x8000) >> 16)
}
const fn jump(to: u32) -> u32 {
    2 << 26 | to >> 2 & 0x3ff_ffff
}
const fn call(to: u32) -> u32 {
    3 << 26 | to >> 2 & 0x3ff_ffff
}
/// If `a` is zero, so many instructions after the next one.
const fn skip_if_zero(a: u32, n: u32) -> u32 {
    imm(4, 0, a, n)
}

/// Puts our instructions into the program.
pub fn install(cpu: &mut Cpu) {
    // after the title's last line: ours, as that one (x in fp, y from s3)
    let line = |name: u32, color: u32, n: u8| {
        [
            load(A0, 8, S1),
            load(A1, 0, S1),
            high(A2, name),
            add(A2, A2, name),
            add(A3, FP, 0),
            add(V0, S3, u32::from(n) * 11),
            store(V0, 0x10, SP),
            high(V0, color),
            load(V0, color, V0),
            call(WRITE),
            store(V0, 0x14, SP),
        ]
    };
    let ours = [line(NAMES[0], COLOR, PARTY), line(NAMES[1], COLOR + 4, ENDINGS)].concat();
    let title = [&ours[..], &[imm(0x24, V1, S1, 0x17), jump(0x8015_8890), 0]].concat();
    // in place of the options' texts: a page, if one is shown
    let options = [
        high(V0, SHOWN),
        load(V0, SHOWN, V0),
        skip_if_zero(V0, 42),
        high(S0, LINES),
        add(S0, S0, LINES),
        // texts
        load(A2, 0, S0),
        skip_if_zero(A2, 12),
        add(A0, S7, 0),
        high(A1, 0x1f80_0000),
        load(A1, 0, A1),
        half(A3, 4, S0),
        half(V0, 6, S0),
        store(V0, 0x10, SP),
        load(V0, 8, S0),
        store(V0, 0x14, SP),
        call(WRITE),
        0,
        add(S0, S0, 12),
        skip_if_zero(ZERO, 0xffff - 13),
        0,
        // boxes, which come under what was there before
        high(S0, BOXES),
        add(S0, S0, BOXES),
        load(A3, 8, S0),
        skip_if_zero(A3, 19),
        add(A0, S7, 0),
        load(A1, 0, S0),
        load(A2, 4, S0),
        load(V0, 12, S0),
        store(V0, 0x10, SP),
        load(V0, 16, S0),
        store(V0, 0x14, SP),
        load(V0, 20, S0),
        store(V0, 0x18, SP),
        load(V0, 24, S0),
        store(V0, 0x1c, SP),
        call(FILL),
        0,
        add(S0, S0, 28),
        skip_if_zero(ZERO, 0xffff - 16),
        0,
        0,
        0,
        0,
        // (to the function's end)
        jump(0x8017_a418),
        0,
        // none: what stood where we came from
        add(S6, ZERO, 0),
        jump(0x8017_9da0),
        add(S2, ZERO, 9),
    ];
    for (at, code) in [(TITLE, &title[..]), (OPTIONS, &options)] {
        (at..).step_by(4).zip(code).for_each(|(at, w)| cpu.set_u32(at, *w));
    }
    for (at, to) in [(0x8015_8888, TITLE), (0x8017_9d98, OPTIONS)] {
        cpu.set_u32(at, jump(to));
        cpu.set_u32(at + 4, 0);
    }
    // the title's last line is ours: from it to the first, from the first to it, and the frame around it
    cpu.set_u32(0x8015_a284, imm(0xd, V0, ZERO, ENDINGS.into()));
    cpu.set_u32(0x8015_a30c, imm(0xd, V0, ZERO, ENDINGS.into()));
    cpu.set_u32(0x8015_8890, imm(0xb, V0, V1, u32::from(ENDINGS) + 1));
    // (the lines about rights make room for them)
    cpu.set_u16(0x8019_a09a, 192 + 18);
    for (at, name) in NAMES.into_iter().zip(["MULTIPLAYER", "  ENDINGS"]) {
        text(cpu, at, name);
    }
    color(cpu);
}

fn text(cpu: &mut Cpu, at: u32, text: &str) -> u32 {
    let end = (at..).zip(text.bytes()).map(|(at, b)| (cpu.set_u8(at, b), at + 1).1).last().unwrap_or(at);
    cpu.set_u8(end, 0);
    end + 1
}

/// Our lines of the title have the chosen one's color when they are that.
pub fn color(cpu: &mut Cpu) {
    for (at, line) in [(COLOR, PARTY), (COLOR + 4, ENDINGS)] {
        let chosen = cpu.u8(CURSOR) == line;
        cpu.set_u32(at, if chosen { Color::Chosen } else { Color::Plain } as u32);
    }
}

/// The options show this page from now on, or themselves again.
pub fn show(cpu: &mut Cpu, page: Option<(&[Line], &[Box])>) {
    cpu.set_u32(SHOWN, page.is_some().into());
    let (lines, boxes) = page.unwrap_or_default();
    let (mut at, mut letters) = (LINES, LETTERS);
    for l in lines.iter().take(MOST[0]) {
        cpu.set_u32(at, letters);
        cpu.set_u16(at + 4, l.at[0]);
        cpu.set_u16(at + 6, l.at[1]);
        cpu.set_u32(at + 8, l.color as u32);
        letters = text(cpu, letters, &l.text);
        at += 12;
    }
    cpu.set_u32(at, 0);
    at = BOXES;
    for ([x, y, w, h], [r, g, b]) in boxes.iter().take(MOST[1]) {
        let all = [*x, *y, *w, *h, (*r).into(), (*g).into(), (*b).into()];
        (at..).step_by(4).zip(all).for_each(|(at, v)| cpu.set_u32(at, v.into()));
        at += 28;
    }
    cpu.set_u32(at + 8, 0);
}
