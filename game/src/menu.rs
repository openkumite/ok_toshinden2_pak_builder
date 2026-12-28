//! Local match selection, player cursors and session settings.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Arcade,
    Gauntlet,
    Versus,
    Cpu,
    Options,
    Practice,
    Gallery,
}
pub const MENU: [Choice; 7] =
    [Choice::Arcade, Choice::Gauntlet, Choice::Versus, Choice::Cpu, Choice::Options, Choice::Practice, Choice::Gallery];
impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Arcade => "ARCADE",
            Self::Gauntlet => "GAUNTLET",
            Self::Versus => "VS PLAYER",
            Self::Cpu => "VS CPU",
            Self::Options => "OPTIONS",
            Self::Practice => "PRACTICE",
            Self::Gallery => "MOTION GALLERY",
        }
    }
    pub fn pair(self) -> bool {
        matches!(self, Self::Cpu | Self::Versus | Self::Practice)
    }
    fn mode(self) -> Result<Mode> {
        Ok(match self {
            Self::Arcade | Self::Gauntlet => Mode::Arcade,
            Self::Cpu => Mode::Solo,
            Self::Versus => Mode::Versus,
            Self::Practice => Mode::Practice,
            _ => anyhow::bail!("No fight in {self:?}"),
        })
    }
}
const TIMES: [u16; 4] = [30, 60, 99, 0];
const LIFE: [u8; 5] = [50, 75, 100, 125, 150];
pub const SETTINGS: [&str; 9] =
    ["CPU LEVEL", "ROUND TIME", "WINS NEEDED", "P1 LIFE", "P2 LIFE", "CONTROLS", "ARENA", "RESET DEFAULTS", "RETURN"];
#[derive(Default)]
pub struct Options {
    pub rules: Rules,
    pub manual_stage: bool,
    pub row: usize,
}
impl Options {
    pub fn value(&self, index: usize) -> String {
        let r = self.rules;
        match index {
            0 => r.difficulty.to_string(),
            1 if r.seconds == 0 => "UNLIMITED".into(),
            1 => format!("{} SEC", r.seconds),
            2 => r.wins.to_string(),
            3 | 4 => format!("{}%", r.life[index - 3]),
            5 => if r.button_guard { "GUARD BUTTON" } else { "HOLD BACK" }.into(),
            6 => if self.manual_stage { "SELECT" } else { "AUTO" }.into(),
            _ => String::new(),
        }
    }
    fn change(&mut self, by: isize) {
        fn next<T: Copy + Eq>(values: &[T], v: T, by: isize) -> T {
            let i = values.iter().position(|x| *x == v).unwrap_or_default();
            values[cycle(i, by, values.len())]
        }
        let r = &mut self.rules;
        match self.row {
            0 => r.difficulty = 1 + cycle(usize::from(r.difficulty - 1), by, 7) as u8,
            1 => r.seconds = next(&TIMES, r.seconds, by),
            2 => r.wins = 1 + cycle(usize::from(r.wins - 1), by, 3) as u8,
            3 | 4 => {
                let life = &mut r.life[self.row - 3];
                *life = next(&LIFE, *life, by);
            }
            5 => r.button_guard = !r.button_guard,
            6 => self.manual_stage = !self.manual_stage,
            _ => {}
        }
    }
}

impl Toshinden {
    pub fn choice(&self) -> Choice {
        MENU[self.cursor]
    }
    pub fn preview_pick(&self, i: usize) -> Pick {
        let p = self.picks[i];
        if p.id == COUNT { Pick { id: (self.clock as usize / 6 + 7 * i) % COUNT, ..p } } else { p }
    }
    pub fn course_len(&self) -> usize {
        if self.choice() == Choice::Arcade { 8 } else { COUNT - 1 }
    }
    fn choose(&mut self, seat: usize, key: Key, side: usize) -> Result<()> {
        let choice = self.choice();
        let dual = choice == Choice::Versus;
        let i = if dual { seat.min(1) } else { side };
        if key == Key::Back {
            if dual && self.ready.iter().any(|v| *v) {
                self.ready = [false; 2];
            } else if side == 1 {
                self.go(Page::Select(0));
            } else {
                self.go(Page::Title)
            }
            return Ok(());
        }
        if dual && self.ready[i] {
            return Ok(());
        }
        let p = &mut self.picks[i];
        match key {
            Key::Up => p.id = cycle(p.id, -4, COUNT + 1),
            Key::Down => p.id = cycle(p.id, 4, COUNT + 1),
            Key::Left => p.id = cycle(p.id, -1, COUNT + 1),
            Key::Right => p.id = cycle(p.id, 1, COUNT + 1),
            Key::Button(_) | Key::Start => {
                if let Key::Button(n) = key {
                    p.costume = usize::from(n) % 4;
                }
                if p.id == COUNT {
                    p.id = (self.clock as usize / 6 + 7 * i) % COUNT;
                }
                self.ready[i] = true;
                if choice == Choice::Gallery {
                    self.clip = 0;
                    self.paused = false;
                    self.yaw = 0.45;
                    self.zoom = 4.25;
                    self.arena = p.id;
                    self.go(Page::Gallery);
                } else if !choice.pair() {
                    self.bout = 0;
                    self.course = (0..COUNT).filter(|id| *id != self.picks[0].id).collect();
                    let mut seed = self.clock ^ 517;
                    for j in (1..self.course.len()).rev() {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        self.course.swap(j, (seed >> 16) as usize % (j + 1));
                    }
                    self.start(Mode::Arcade)?;
                } else if dual && !self.ready.iter().all(|v| *v) {
                    return Ok(());
                } else if !dual && side == 0 {
                    self.go(Page::Select(1))
                } else {
                    self.arena = self.picks[1].id;
                    if self.options.manual_stage {
                        self.go(Page::Arena);
                    } else {
                        self.start(choice.mode()?)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub fn menu(&mut self, seat: usize, key: Key) -> Result<()> {
        let by = if matches!(key, Key::Left | Key::Up | Key::Button(0)) { -1 } else { 1 };
        let confirm = matches!(key, Key::Start | Key::Button(_));
        play(if confirm { "sounds/comse/001.wav" } else { "sounds/comse/003.wav" }, 0.33);
        match self.page {
            Page::Title => {
                self.clock = 0;
                match key {
                    Key::Up | Key::Down | Key::Left | Key::Right => self.cursor = cycle(self.cursor, by, MENU.len()),
                    Key::Button(2) => self.quick(Mode::Demo)?,
                    Key::Button(3) => self.quick(Mode::Solo)?,
                    Key::Back => sdk::exit(""),
                    _ if confirm => {
                        if self.choice() == Choice::Options {
                            self.options.row = 0;
                            self.go(Page::Options);
                        } else {
                            self.bout = 0;
                            self.picks = DEFAULTS;
                            self.go(Page::Select(0))
                        }
                    }
                    _ => {}
                }
            }
            Page::Options => match key {
                Key::Up | Key::Down => self.options.row = cycle(self.options.row, by, SETTINGS.len()),
                Key::Back => self.go(Page::Title),
                _ if confirm && self.options.row == 8 => self.go(Page::Title),
                _ if confirm && self.options.row == 7 => self.options = Options::default(),
                Key::Left | Key::Right => self.options.change(by),
                _ if confirm => self.options.change(1),
                _ => {}
            },
            Page::Select(side) => self.choose(seat, key, side)?,
            Page::Arena => match key {
                Key::Up | Key::Down | Key::Left | Key::Right => {
                    self.arena = cycle(self.arena, by, self.data.arenas.len())
                }
                Key::Back => self.go(Page::Select(usize::from(self.choice() != Choice::Versus))),
                _ if confirm => self.start(self.choice().mode()?)?,
                _ => {}
            },
            Page::Gallery => match key {
                Key::Button(0 | 1) => {
                    self.clip = cycle(self.clip, by, self.data.fighters[self.picks[0].id].clips.len());
                    self.clock = 0;
                }
                Key::Button(2) => self.paused = !self.paused,
                Key::Button(3) => self.arena = cycle(self.arena, 1, self.data.arenas.len()),
                Key::Back | Key::Start => self.go(Page::Select(0)),
                _ => {}
            },
            Page::Ending => {
                if confirm || key == Key::Back {
                    self.go(Page::Title)
                }
            }
            Page::Battle => {}
        }
        Ok(())
    }
}
