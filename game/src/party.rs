//! Matches with others: on this device or in a room. Only the setup is one's own; what follows is played from the pads
//! that every computer has got, so all of them see the same.
use crate::{
    console::{LAYOUT, Options, pad},
    page::{Box, Color, Line},
};
use kumite_sdk::{self as sdk, Input, Key, Room};
use serde::{Deserialize, Serialize};

pub const CONFIRM: u16 = pad::START | pad::CROSS | pad::SQUARE;
const SAVE: &str = "multiplayer";
/// Ticks in which a second press of Back leaves a room.
const LEAVE: u8 = 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rule {
    /// Everybody for themselves.
    Free,
    Teams,
    /// The original's VS HUMAN.
    Duel,
}
impl Rule {
    const ALL: [Self; 3] = [Self::Free, Self::Teams, Self::Duel];
    fn label(self) -> &'static str {
        ["FREE FOR ALL", "2 VS 2", "1 VS 1"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Here,
    Host,
    Join,
}
impl Way {
    const ALL: [Self; 3] = [Self::Here, Self::Host, Self::Join];
    fn label(self) -> &'static str {
        ["THIS DEVICE", "HOST A ROOM", "JOIN A ROOM"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Way,
    Rule,
    Fighters,
    Players,
    Arena,
    Code,
    Server,
    Play,
    Back,
}
impl Row {
    fn label(self) -> &'static str {
        ["CONNECTION", "RULES", "FIGHTERS", "PLAYERS", "ARENA", "ROOM CODE", "SERVER", "START", "EXIT"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Setup,
    Waiting,
    Match,
}

/// What the host sends to the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    pub rule: Rule,
    pub fighters: u8,
    /// The rest are the computer's.
    pub humans: u8,
    /// Whose, from 1; 0: any.
    pub arena: u8,
    pub seed: u32,
    /// All fighters can be chosen. (Another name than before 0.5.3, which knows of no options: the two do not meet.)
    #[serde(rename = "everybody")]
    pub all: bool,
    /// What the host set on the program's own page, if anything.
    pub options: Option<Options>,
}
impl Setup {
    pub fn valid(&self) -> bool {
        let fighters = match self.rule {
            Rule::Free => 3..=4,
            Rule::Teams => 4..=4,
            Rule::Duel => 2..=2,
        };
        let least = if self.rule == Rule::Duel { 2 } else { 1 };
        fighters.contains(&self.fighters)
            && (least..=self.fighters).contains(&self.humans)
            && usize::from(self.arena) < ARENAS.len()
    }
}

/// By whose they are.
pub const ARENAS: [&str; 16] = [
    "ANY",
    "EIJI",
    "KAYIN",
    "SOFIA",
    "RUNGO",
    "FO",
    "MONDO",
    "DUKE",
    "ELLIS",
    "GAIA",
    "TRACY",
    "CHAOS",
    "URANUS",
    "MASTER",
    "VERMILION",
    "SHO",
];

#[derive(Serialize, Deserialize)]
struct Saved {
    code: [u8; 5],
    server: [u8; 17],
    url: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum News {
    None,
    /// The room is full: the match begins.
    Begin,
    /// Back to the title.
    Leave,
}

pub struct Party {
    pub phase: Phase,
    row: usize,
    way: Way,
    /// This pak has what fights of more than two need.
    more: bool,
    pub setup: Setup,
    code: [u8; 5],
    /// The server's address and its port, a digit each, unless a name was typed.
    server: [u8; 17],
    url: String,
    /// The digit being changed.
    digit: Option<usize>,
    connected: u8,
    pub seat: usize,
    note: String,
    last: u16,
    /// Ticks without the others' pads, and those left for a second press of Back.
    pub stalled: u16,
    leaving: u8,
}

pub fn cycle(i: usize, by: isize, count: usize) -> usize {
    (i as isize + by).rem_euclid(count as isize) as usize
}

/// A room carries 11 bits of a pad, and this game has 13 buttons: a stick's two axes of three places each, and one
/// shoulder button at a time.
pub fn pack(held: u16) -> u16 {
    let first = |all: &[u16]| all.iter().position(|b| held & b != 0).map_or(0, |i| i as u16 + 1);
    let attacks = [pad::SQUARE, pad::CROSS, pad::CIRCLE, pad::TRIANGLE, pad::START];
    let bits = (0..).zip(attacks).filter(|(_, b)| held & b != 0).fold(0, |all, (i, _)| all | 1 << i);
    let shoulder = first(&[pad::L1, pad::R1, pad::L2, pad::R2]);
    ((shoulder * 3 + first(&[pad::UP, pad::DOWN])) * 3 + first(&[pad::LEFT, pad::RIGHT])) << 5 | bits
}
pub fn unpack(sent: u16) -> u16 {
    let attacks = [pad::SQUARE, pad::CROSS, pad::CIRCLE, pad::TRIANGLE, pad::START];
    let bits = (0..).zip(attacks).filter(|(i, _)| sent >> i & 1 != 0).fold(0, |all, (_, b)| all | b);
    let n = usize::from(sent >> 5);
    let of = |all: &[u16], i: usize| all.get(i).copied().unwrap_or(0);
    bits | of(&[0, pad::LEFT, pad::RIGHT], n % 3)
        | of(&[0, pad::UP, pad::DOWN], n / 3 % 3)
        | of(&[0, pad::L1, pad::R1, pad::L2, pad::R2], n / 9)
}

/// Ticks in which both tell what their shoulder buttons do.
pub const GREETING: usize = LAYOUT / 2;
/// Two of them in the 11 bits that a room carries.
pub fn greet(layout: &[u16], tick: usize) -> u16 {
    layout.chunks(2).nth(tick).map_or(0, |two| two.iter().fold(0, |all, v| all << 5 | v & 31))
}
pub fn greeted(sent: u16) -> [u16; 2] {
    [sent >> 5 & 31, sent & 31]
}

impl Party {
    pub fn new(all: bool, more: bool) -> Self {
        let mut p = Self {
            phase: Phase::Setup,
            row: 0,
            way: Way::Here,
            more,
            setup: if more {
                Setup { rule: Rule::Free, fighters: 4, humans: 1, arena: 0, seed: 0, all, options: None }
            } else {
                Setup { rule: Rule::Duel, fighters: 2, humans: 2, arena: 0, seed: 0, all, options: None }
            },
            code: [0; 5],
            server: [1, 2, 7, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 3, 5, 3, 6],
            url: sdk::preferences().server,
            digit: None,
            connected: 0,
            seat: 0,
            note: String::new(),
            last: !0,
            stalled: 0,
            leaving: 0,
        };
        if let Some(s) = sdk::saved(SAVE).and_then(|s| serde_json::from_slice::<Saved>(&s).ok())
            && s.code.iter().chain(&s.server).all(|d| *d < 10)
        {
            (p.code, p.server, p.url) = (s.code, s.server, s.url);
        }
        p.draw_code();
        p
    }
    /// A host's room has a new code each time.
    fn draw_code(&mut self) {
        let mut n = sdk::random();
        for d in &mut self.code {
            (*d, n) = ((n % 10) as u8, n / 10);
        }
    }
    fn rows(&self) -> &'static [Row] {
        match self.way {
            Way::Here => &[Row::Way, Row::Rule, Row::Fighters, Row::Players, Row::Arena, Row::Play, Row::Back],
            Way::Host => &[
                Row::Way,
                Row::Rule,
                Row::Fighters,
                Row::Players,
                Row::Arena,
                Row::Code,
                Row::Server,
                Row::Play,
                Row::Back,
            ],
            // the rest is the host's to say
            Way::Join => &[Row::Way, Row::Code, Row::Server, Row::Play, Row::Back],
        }
    }
    fn code(&self) -> String {
        self.code.iter().map(|d| char::from(b'0' + d)).collect()
    }
    fn server(&self) -> String {
        if !self.url.is_empty() {
            return self.url.clone();
        }
        let digits: String = self.server.iter().map(|d| char::from(b'0' + d)).collect();
        format!("{}.{}.{}.{}:{}", &digits[..3], &digits[3..6], &digits[6..9], &digits[9..12], &digits[12..])
    }
    fn address(&self) -> Option<String> {
        if !self.url.is_empty() {
            let named = self.url.contains("://");
            return Some(if named { self.url.clone() } else { format!("ws://{}", self.url) });
        }
        let number = |d: &[u8]| d.iter().fold(0u32, |n, d| n * 10 + u32::from(*d));
        let (host, port) = self.server.split_at(12);
        let host: Vec<_> = host.chunks(3).map(number).collect();
        let port = number(port);
        let good = host.iter().all(|&n| n < 256) && (1..65536).contains(&port);
        good.then(|| format!("ws://{}.{}.{}.{}:{port}", host[0], host[1], host[2], host[3]))
    }
    /// Back to the setup, out of a room.
    pub fn close(&mut self, note: &str) {
        if self.online() && self.phase != Phase::Setup {
            sdk::room_leave();
        }
        (self.phase, self.note) = (Phase::Setup, note.into());
        self.edit(None);
        // (nothing that is held now counts as a press)
        (self.last, self.stalled, self.leaving) = (!0, 0, 0);
    }
    fn edit(&mut self, digit: Option<usize>) {
        self.digit = digit;
        sdk::typing(digit.is_some() && self.rows()[self.row] == Row::Server);
    }
    fn change(&mut self, by: isize) {
        let row = self.rows()[self.row];
        let s = &mut self.setup;
        match row {
            Row::Way => {
                self.way = Way::ALL[cycle(self.way as usize, by, Way::ALL.len())];
                if self.way == Way::Host {
                    self.draw_code();
                }
            }
            Row::Rule if !self.more => self.note = "THIS PAK WAS MADE WITHOUT FIGHTS OF MORE THAN TWO".into(),
            Row::Rule => {
                s.rule = Rule::ALL[cycle(s.rule as usize, by, Rule::ALL.len())];
                s.fighters = if s.rule == Rule::Duel { 2 } else { 4 };
            }
            Row::Fighters if s.rule == Rule::Free => s.fighters = 7 - s.fighters,
            Row::Players => {
                let (least, most) = self.seats();
                let s = &mut self.setup;
                s.humans = least + cycle((s.humans - least).into(), by, (most - least + 1).into()) as u8;
            }
            Row::Arena if s.rule != Rule::Duel => s.arena = cycle(s.arena.into(), by, ARENAS.len()) as u8,
            _ => {}
        }
        let (least, most) = self.seats();
        self.setup.humans = self.setup.humans.clamp(least, most);
    }
    /// The fewest and the most people.
    fn seats(&self) -> (u8, u8) {
        let all = self.setup.fighters;
        (if self.way == Way::Here && self.setup.rule != Rule::Duel { 1 } else { 2 }, all)
    }
    /// As in a room's match of two.
    #[cfg(test)]
    pub fn meet(&mut self) {
        (self.way, self.phase, self.setup.rule, self.setup.humans) = (Way::Host, Phase::Match, Rule::Duel, 2);
    }
    pub fn online(&self) -> bool {
        self.way != Way::Here
    }
    fn setting(&mut self, pressed: u16, input: &Input) -> News {
        let row = self.rows()[self.row];
        let on = |b: u16| isize::from(pressed & b != 0);
        let (across, down) = (on(pad::RIGHT) - on(pad::LEFT), on(pad::DOWN) - on(pad::UP));
        let back = pressed & pad::CIRCLE != 0 || input.keys.iter().any(|k| k.1 == Key::Back);
        if let Some(n) = self.digit {
            for c in input.text.chars().filter(|_| row == Row::Server) {
                if c == '\u{8}' {
                    self.url.pop();
                } else if c.is_ascii_graphic() && self.url.len() < 100 {
                    self.url.push(c);
                }
            }
            let digits = if row == Row::Code { &mut self.code[..] } else { &mut self.server[..] };
            if down != 0 {
                // Up counts up. A digit takes the place of a typed name.
                digits[n] = cycle(digits[n].into(), -down, 10) as u8;
                if row == Row::Server {
                    self.url.clear();
                }
            }
            let next = cycle(n, across, digits.len());
            // (letters are buttons of a keyboard, too: only Start and Back end the typing of a name)
            let done = if row == Row::Server { pad::START } else { CONFIRM };
            self.edit((!back && pressed & done == 0).then_some(next));
            return News::None;
        }
        if back {
            return News::Leave;
        }
        if down != 0 {
            self.row = cycle(self.row, down, self.rows().len());
        } else if across != 0 {
            self.change(across);
        } else if pressed & CONFIRM != 0 {
            match row {
                Row::Code | Row::Server => self.edit(Some(0)),
                Row::Play => return self.play(),
                Row::Back => return News::Leave,
                _ => self.change(1),
            }
        }
        News::None
    }
    fn play(&mut self) -> News {
        self.note.clear();
        self.setup.seed = sdk::random() as u32;
        self.seat = 0;
        if !self.online() {
            self.phase = Phase::Match;
            return News::Begin;
        }
        let Some(address) = self.address() else {
            self.note = "THIS IS NO SERVER ADDRESS".into();
            return News::None;
        };
        let saved = Saved { code: self.code, server: self.server, url: self.url.clone() };
        if let Ok(data) = serde_json::to_vec(&saved) {
            sdk::save(SAVE, &data);
        }
        let setup = serde_json::to_string(&self.setup).unwrap_or_default();
        let host = self.way == Way::Host;
        if sdk::room_open(host, &self.code(), Some(&address), self.setup.humans, &setup) {
            (self.connected, self.phase) = (0, Phase::Waiting);
        } else {
            self.note = "THE ROOM CANNOT BE OPENED".into();
        }
        News::None
    }
    /// A tick of the setup page. `held`: the first pad.
    pub fn tick(&mut self, held: u16, input: &Input) -> News {
        let pressed = held & !std::mem::replace(&mut self.last, held);
        if self.phase == Phase::Setup {
            return self.setting(pressed, input);
        }
        if pressed & pad::CIRCLE != 0 || input.keys.iter().any(|k| k.1 == Key::Back) {
            self.close("");
            return News::None;
        }
        match sdk::room() {
            Room::Failed(why) => self.close(&why.to_ascii_uppercase()),
            Room::Waiting { connected } => self.connected = connected,
            Room::Playing { seat, setup } => match serde_json::from_str::<Setup>(&setup) {
                Ok(s) if s.rule != Rule::Duel && !self.more => self.close("THIS PAK HAS NO FIGHTS OF MORE THAN TWO"),
                Ok(s) if s.valid() && seat < s.humans => {
                    (self.setup, self.seat, self.phase) = (s, seat.into(), Phase::Match);
                    (self.stalled, self.leaving) = (0, 0);
                    return News::Begin;
                }
                _ => self.close("THE HOST'S MATCH IS NOT VALID"),
            },
        }
        News::None
    }
    /// A tick of a match in a room: everybody's pads, none while they are on their way. Back twice leaves, after which
    /// this is the setup again. `hash`: of the state that all must have alike.
    pub fn shared(&mut self, held: u16, hash: u32, back: bool) -> Option<[u16; 4]> {
        self.exchange(pack(held), hash, back).map(|p| p.map(unpack))
    }
    /// The same with any 11 bits.
    pub fn exchange(&mut self, mine: u16, hash: u32, back: bool) -> Option<[u16; 4]> {
        self.leaving = self.leaving.saturating_sub(1);
        if back {
            if self.leaving > 0 {
                self.close("");
                return None;
            }
            self.leaving = LEAVE;
        }
        if let Room::Failed(why) = sdk::room() {
            self.close(&why.to_ascii_uppercase());
            return None;
        }
        let pads = sdk::room_advance(mine, hash);
        self.stalled = if pads.is_some() { 0 } else { self.stalled.saturating_add(1) };
        pads
    }
    /// What to tell the players during a match.
    pub fn banner(&self) -> Option<&'static str> {
        if self.leaving > 0 {
            Some("Press Back again to leave the match")
        } else if self.stalled > 30 {
            Some("Waiting for the other players…")
        } else {
            None
        }
    }

    /// The page as the program's options show it.
    pub fn page(&self) -> (Vec<Line>, Vec<Box>) {
        let line = |x: usize, y: usize, color, text: &str| Line { at: [x as u16, y as u16], color, text: text.into() };
        let mut lines = vec![line(212, 20, Color::Chosen, "MULTIPLAYER")];
        let mut boxes = vec![];
        if self.phase == Phase::Setup {
            for (i, row) in self.rows().iter().enumerate() {
                let y = 44 + 16 * i;
                let chosen = i == self.row;
                let color = if chosen { Color::Chosen } else { Color::Plain };
                let value = match row {
                    Row::Way => self.way.label().into(),
                    Row::Rule => self.setup.rule.label().into(),
                    Row::Fighters => self.setup.fighters.to_string(),
                    Row::Players if self.setup.humans == self.setup.fighters => self.setup.humans.to_string(),
                    Row::Players => {
                        let (people, rest) = (self.setup.humans, self.setup.fighters - self.setup.humans);
                        format!("{people} AND {rest} OF THE COMPUTER")
                    }
                    Row::Arena if self.setup.rule == Rule::Duel => "CHOSEN BY THE PLAYERS".into(),
                    Row::Arena => ARENAS[usize::from(self.setup.arena)].into(),
                    Row::Code => self.code(),
                    Row::Server => self.server().to_ascii_uppercase(),
                    Row::Play | Row::Back => String::new(),
                };
                // (the end of a long name is what one types)
                let value: String = value.chars().skip(value.chars().count().saturating_sub(36)).collect();
                lines.push(line(48, y, color, row.label()));
                lines.push(line(184, y, color, &value));
                if let (true, Some(n)) = (chosen, self.digit) {
                    let at = if *row == Row::Code { Some(n) } else { self.url.is_empty().then(|| n + (n / 3).min(4)) };
                    if let Some(at) = at {
                        lines.push(line(184 + 8 * at, y + 8, color, "-"));
                    }
                }
                if chosen {
                    let (x, w, h) = (40, 432, if self.digit.is_some() { 18 } else { 12 });
                    boxes.push(([x, y as u16 - 2, w, h], [0x20, 0x20, 0x30]));
                    boxes.push(([x - 1, y as u16 - 3, w + 2, h + 2], [0xff, 0xc8, 0]));
                }
            }
        } else {
            let (have, want) = (self.connected.max(1), self.setup.humans);
            let who = if want > 2 { "WAITING FOR THE OTHER PLAYERS" } else { "WAITING FOR THE OTHER PLAYER" };
            lines.push(line(136, 84, Color::Plain, who));
            lines.push(line(184, 108, Color::Chosen, &format!("ROOM CODE  {}", self.code())));
            if self.way == Way::Host {
                lines.push(line(208, 132, Color::Plain, &format!("{have} OF {want} HERE")));
            }
            lines.push(line(200, 168, Color::Plain, "CIRCLE  BACK"));
        }
        let note: String = self.note.chars().take(56).collect();
        lines.push(line(256 - note.chars().count() * 4, 204, Color::Dark, &note));
        (lines, boxes)
    }
}
