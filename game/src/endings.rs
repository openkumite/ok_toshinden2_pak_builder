//! The page of all fighters' endings and the credits, which the program itself only shows who wins.
use crate::{
    console::pad,
    page::{Box, Color, Line},
    party::{ARENAS, CONFIRM, cycle},
};

/// The fighters, the credits and the way back.
const FIGHTERS: usize = ARENAS.len() - 1;
const ROWS: usize = FIGHTERS + 2;

#[derive(Debug, PartialEq, Eq)]
pub enum Pick {
    None,
    Moved,
    /// Whose, or the credits.
    Play(Option<u8>),
    Leave,
}

pub struct Endings {
    row: usize,
    last: u16,
    /// What is shown, as [`Pick::Play`].
    pub plays: Option<Option<u8>>,
}
impl Endings {
    pub fn new() -> Self {
        Self { row: 0, last: !0, plays: None }
    }
    /// What the first pad's buttons do. While an ending is shown, any that confirms or goes back ends it.
    pub fn tick(&mut self, held: u16, back: bool) -> Pick {
        let pressed = held & !std::mem::replace(&mut self.last, held);
        let back = back || pressed & pad::CIRCLE != 0;
        let chosen = pressed & CONFIRM != 0;
        let on = |b: u16| isize::from(pressed & b != 0);
        let down = on(pad::DOWN) - on(pad::UP);
        if self.plays.is_some() {
            return if back || chosen { Pick::Leave } else { Pick::None };
        }
        if back || chosen && self.row == ROWS - 1 {
            return Pick::Leave;
        }
        if chosen {
            return Pick::Play((self.row < FIGHTERS).then_some(self.row as u8));
        }
        if down == 0 {
            return Pick::None;
        }
        self.row = cycle(self.row, down, ROWS);
        Pick::Moved
    }
    /// Back to the page. (Nothing that is held now counts as a press.)
    pub fn stop(&mut self) {
        (self.plays, self.last) = (None, !0);
    }
    pub fn page(&self) -> (Vec<Line>, Vec<Box>) {
        let line = |x: u16, y: u16, color, text: &str| Line { at: [x, y], color, text: text.into() };
        let mut lines = vec![line(228, 14, Color::Chosen, "ENDINGS")];
        let names = ARENAS[1..].iter().chain(&["CREDITS", "EXIT"]);
        for ((i, name), y) in names.enumerate().zip((32..).step_by(11)) {
            let color = if i == self.row { Color::Chosen } else { Color::Plain };
            lines.push(line(256 - name.len() as u16 * 4, y, color, name));
        }
        let y = 30 + 11 * self.row as u16;
        (lines, vec![([196, y, 120, 12], [0x20, 0x20, 0x30]), ([195, y - 1, 122, 14], [0xff, 0xc8, 0])])
    }
}
