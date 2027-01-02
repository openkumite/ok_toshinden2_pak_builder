//! A match of up to four from the choice of the fighters to its end. All of it follows from the pads and the setup.
use crate::{
    console::pad,
    hud::{self, Bar, Hud, MARKS},
    melee::{MOST, Melee, Phase},
    party::{Rule, Setup},
    read,
    ring::Ring,
};
use anyhow::{Context, Result, ensure};
use kumite_sdk::{self as sdk, Draw, MusicFile, SoundFile, scene};
use ok_toshinden2_fight::{Fighter, Manifest};
use std::sync::Arc;

const COLUMNS: usize = 5;
const COSTUMES: [u16; 4] = [pad::CROSS, pad::CIRCLE, pad::SQUARE, pad::TRIANGLE];
/// Ticks from the last choice to the fight.
const SHOW: u32 = 50;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Pick {
    pub who: usize,
    pub costume: usize,
    pub ready: bool,
}

/// The choice of the fighters.
#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    pub picks: Vec<Pick>,
    humans: usize,
    count: usize,
    seed: u32,
    last: [u16; MOST],
    /// Ticks since all have chosen.
    done: u32,
}
impl Choice {
    /// `count`: of fighters there are.
    pub fn new(setup: &Setup, count: usize) -> Self {
        let first = [0, 1, 2, 3].map(|who| Pick { who: who % count.max(1), ..Pick::default() });
        let picks = first[..usize::from(setup.fighters).min(MOST)].to_vec();
        Self { picks, humans: setup.humans.into(), count, seed: setup.seed | 1, last: [!0; MOST], done: 0 }
    }
    fn chance(&mut self, of: usize) -> usize {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 12) as usize % of.max(1)
    }
    /// True once it is over. `moved`, `chosen`: what is heard.
    pub fn tick(&mut self, pads: [u16; MOST]) -> (bool, bool, bool) {
        let (mut moved, mut chosen) = (false, false);
        for (i, pad) in pads.into_iter().enumerate().take(self.humans) {
            let pressed = pad & !std::mem::replace(&mut self.last[i], pad);
            let on = |b: u16| usize::from(pressed & b != 0);
            let count = self.count;
            let Some(p) = self.picks.get_mut(i).filter(|p| !p.ready) else { continue };
            let was = p.who;
            let rows = count.div_ceil(COLUMNS);
            let (column, row) = (p.who % COLUMNS, p.who / COLUMNS);
            let column = (column + on(pad::RIGHT) + (COLUMNS - 1) * on(pad::LEFT)) % COLUMNS;
            let row = (row + on(pad::DOWN) + (rows - 1) * on(pad::UP)) % rows;
            p.who = (row * COLUMNS + column).min(count - 1);
            moved |= p.who != was;
            if let Some(costume) = COSTUMES.iter().position(|b| pressed & b != 0) {
                (p.costume, p.ready) = (costume, true);
                chosen = true;
                self.apart(i);
            } else if pressed & pad::START != 0 {
                p.ready = true;
                chosen = true;
                self.apart(i);
            }
        }
        if self.done == 0 && self.picks.iter().take(self.humans).all(|p| p.ready) {
            for i in self.humans..self.picks.len() {
                // (somebody who is not there yet)
                let free: Vec<_> = (0..self.count).filter(|w| self.picks[..i].iter().all(|p| p.who != *w)).collect();
                let who = free.get(self.chance(free.len())).copied().unwrap_or(0);
                self.picks[i] = Pick { who, costume: self.chance(4), ready: true };
            }
            self.done = 1;
        }
        self.done += u32::from(self.done > 0);
        (self.done > SHOW, moved, chosen)
    }
    /// The same fighter wears something else.
    fn apart(&mut self, i: usize) {
        let taken = |p: Pick| {
            self.picks.iter().enumerate().any(|(j, o)| j != i && o.ready && (o.who, o.costume) == (p.who, p.costume))
        };
        let mut p = self.picks[i];
        for _ in 0..4 {
            if !taken(p) {
                break;
            }
            p.costume = (p.costume + 1) % 4;
        }
        self.picks[i] = p;
    }
    fn hash(&self) -> u32 {
        self.picks.iter().fold(self.seed ^ self.done, |h, p| {
            (h ^ (p.who * 8 + p.costume * 2 + usize::from(p.ready)) as u32).wrapping_mul(0x0100_0193)
        })
    }
}

enum Stage {
    Choice(Choice),
    Fight(Box<Melee>, Box<Ring>),
}

pub struct Brawl {
    data: Manifest,
    setup: Setup,
    /// Whose screen this is, when everybody has their own.
    seat: Option<usize>,
    stage: Stage,
    bars: [Bar; MOST],
    pub paused: bool,
    last: u16,
    ticks: u32,
    /// The arena's music, and whether it plays.
    song: Option<String>,
    loud: bool,
}

fn play(path: &str, volume: f32, voice: Option<u8>) {
    let path = format!("assets/{path}");
    sdk::sound_file(SoundFile { path: &path, volume, speed: 1., voice, loop_at: None });
}

impl Brawl {
    pub fn open(setup: Setup, seat: Option<usize>) -> Result<Self> {
        let data: Manifest = serde_json::from_slice(&read("manifest.json")?)?;
        ensure!(!data.fighters.is_empty(), "This pak has no fighters for it: please build it again");
        hud::load()?;
        scene::show(None);
        let choice = Choice::new(&setup, data.fighters.len());
        Ok(Self {
            data,
            setup,
            seat,
            stage: Stage::Choice(choice),
            bars: Default::default(),
            paused: false,
            last: !0,
            ticks: 0,
            song: None,
            loud: false,
        })
    }
    /// Nobody looks at it: a fight waits.
    pub fn stop(&mut self) {
        if let Stage::Fight(m, _) = &self.stage
            && matches!(m.phase, Phase::Fight(_))
        {
            self.paused = true;
            self.music();
        }
    }
    /// As the original's: from a round's first blow to its last, and silent while the fight is stopped.
    fn music(&mut self) {
        let Stage::Fight(m, _) = &self.stage else { return };
        let since = if let Phase::Fight(t) = m.phase { (!self.paused).then_some(t) } else { None };
        if since.is_some() == std::mem::replace(&mut self.loud, since.is_some()) {
            return;
        }
        sdk::music_file(self.song.as_ref().zip(since).map(|(path, t)| MusicFile {
            path,
            gain: 0.5,
            looped: true,
            start: f64::from(t) / 60.,
            loop_at: 0.,
        }));
    }
    pub fn hash(&self) -> u32 {
        match &self.stage {
            Stage::Choice(c) => c.hash(),
            Stage::Fight(m, _) => m.hash(),
        }
    }
    #[cfg(test)]
    pub fn melee(&self) -> Option<&Melee> {
        if let Stage::Fight(m, _) = &self.stage { Some(m) } else { None }
    }
    fn fight(&self, picks: &[Pick]) -> Result<(Melee, Ring, usize)> {
        let mut fighters: Vec<(usize, Arc<Fighter>)> = vec![];
        for p in picks {
            if !fighters.iter().any(|f| f.0 == p.who) {
                let file = &self.data.fighters.get(p.who).context("no such fighter")?.file;
                fighters.push((p.who, Arc::new(Fighter::read(&self.data, p.who, &read(file)?)?)));
            }
        }
        let of = |p: &Pick| fighters.iter().find(|f| f.0 == p.who).map(|f| f.1.clone());
        let all: Vec<_> = picks.iter().filter_map(of).collect();
        let arena = match usize::from(self.setup.arena) {
            0 => (self.setup.seed >> 7) as usize % self.data.fighters.len(),
            n => n - 1,
        };
        let seats: Vec<_> = all.iter().zip(picks).map(|(f, p)| (&**f, p.costume)).collect();
        let ring = Ring::load(&self.data, arena, &seats)?;
        Ok((Melee::new(&all, self.setup.humans.into(), self.setup.rule == Rule::Teams), ring, arena))
    }
    /// The fighters are still being chosen: the program goes on behind it.
    pub fn choosing(&self) -> bool {
        matches!(self.stage, Stage::Choice(_))
    }
    /// A tick. `sound`: of the program's menus. False: the match is over.
    pub fn tick(&mut self, pads: [u16; MOST], sound: &mut Option<u32>) -> Result<bool> {
        // any player can stop it, and go on
        let held = pads.iter().take(self.setup.humans.into()).fold(0, |all, p| all | p);
        let start = held & !std::mem::replace(&mut self.last, held) & pad::START != 0;
        // (in a room nobody can stop it)
        if let Stage::Fight(m, _) = &self.stage
            && self.seat.is_none()
            && start
            && (self.paused || matches!(m.phase, Phase::Fight(_)))
        {
            self.paused ^= true;
            self.music();
        }
        if self.paused {
            return Ok(true);
        }
        self.ticks += 1;
        match &mut self.stage {
            Stage::Choice(c) => {
                let (over, moved, chosen) = c.tick(pads);
                *sound = chosen.then_some(crate::CHOICE).or(moved.then_some(crate::MOVE));
                if over {
                    let picks = c.picks.clone();
                    let (melee, ring, arena) = self.fight(&picks)?;
                    self.song = self.data.music.get(arena).map(|t| format!("assets/{}", t.file));
                    self.stage = Stage::Fight(Box::new(melee), Box::new(ring));
                }
            }
            Stage::Fight(m, _) => {
                let fresh = m.round;
                m.tick(pads);
                if m.round == 1 && m.ticks == 1 || m.round != fresh {
                    self.bars = Default::default();
                }
                for (bar, s) in self.bars.iter_mut().zip(&m.seats) {
                    bar.tick(s.health(&m.seats) as f32 / 10000.);
                    for (file, volume) in s.guest.calls() {
                        play(file, *volume, None);
                    }
                }
                let first = (m.ticks == 1).then_some(11);
                for word in m.said.iter().copied().chain(first) {
                    play(&format!("sounds/referee/{word:03}.wav"), 0.8, Some(3));
                }
                if m.phase == Phase::Over {
                    return Ok(false);
                }
            }
        }
        self.music();
        Ok(true)
    }
    pub fn draw(&mut self, size: [f32; 2]) -> Result<Vec<Draw>> {
        let mut hud = Hud::new(size);
        match &mut self.stage {
            Stage::Choice(c) => {
                let back = Draw::Rect { at: [0., 0., size[0], size[1]], round: 0., color: [0, 0, 0, 255] };
                let names: Vec<_> = self.data.fighters.iter().map(|f| f.name.as_str()).collect();
                choice(&mut hud, c, &names, self.setup.rule == Rule::Teams, self.ticks);
                Ok(vec![back, hud.draw()])
            }
            Stage::Fight(m, ring) => {
                ring.draw(m, size)?;
                let humans = self.setup.humans.into();
                // (who shares a screen with others sees their own mark only)
                let me = self.seat.or((humans == 1).then_some(0));
                ring.marks(&mut hud, m, humans, me);
                hud::fight(&mut hud, m, &self.bars, humans);
                if self.paused {
                    hud.plain([0., 0., hud::PAGE[0], hud::PAGE[1]], [0; 3], 0.5);
                    hud.text([216., 112.], [16.; 2], 1, "PAUSE");
                }
                Ok(vec![hud.draw()])
            }
        }
    }
}

/// The faces over the map of the original's own choice, and under them who plays whom.
fn choice(hud: &mut Hud, c: &Choice, names: &[&str], teams: bool, ticks: u32) {
    hud.map([0x90; 3]);
    hud.text([128., 14.], [16.; 2], 1, "PLAYER SELECT");
    let at = |who: usize| [46. + (who % COLUMNS * 86) as f32, 38. + (who / COLUMNS * 46) as f32];
    for who in 0..names.len() {
        let [x, y] = at(who);
        hud.plain([x - 1., y - 1., 78., 40.], [0xc0, 0xc0, 0xd0], 1.);
        hud.face([x, y, 76., 38.], who, [255; 3]);
    }
    const COLORS: [[u8; 3]; MOST] = [[0xff, 0xc8, 0], [0x40, 0xe0, 0x40], [0x40, 0x80, 0xff], [0xff, 0x40, 0x30]];
    let chosen = c.picks.iter().take(c.humans).all(|p| p.ready);
    for (i, p) in c.picks.iter().enumerate() {
        let human = i < c.humans;
        let tag = if human { format!("{}P", i + 1) } else { "COM".into() };
        if (human || chosen) && (p.ready || ticks / 6 % 4 != 0) {
            // (each a little further in, as two may be on one face)
            let ([x, y], k) = (at(p.who), i as f32 * 2.);
            for side in [[0., 0., 76., 2.], [0., 36., 76., 2.], [0., 0., 2., 38.], [74., 0., 2., 38.]] {
                let [a, b, w, h] = side;
                let (far, low) = (if a > 0. { -k } else { k }, if b > 0. { -k } else { k });
                let (w, h) = (if w > 2. { w - 2. * k } else { w }, if h > 2. { h - 2. * k } else { h });
                hud.plain([x + a + far, y + b + low, w, h], COLORS[i], 1.);
            }
            hud.text([x + 4. + 18. * i as f32, y + 28.], [8.; 2], MARKS[i], &tag);
        }
        let x = 12. + 124. * i as f32;
        hud.plain([x, 184., 116., 44.], COLORS[if teams { i % 2 } else { i }], 1.);
        hud.plain([x + 2., 186., 112., 40.], [0x10, 0x10, 0x30], 1.);
        hud.text([x + 6., 190.], [8.; 2], MARKS[i], &tag);
        if human || chosen {
            let name = names.get(p.who).and_then(|n| n.split(' ').next()).unwrap_or_default();
            hud.text([x + 6., 202.], [11., 8.], 0, name);
        }
        let state = if p.ready && (human || chosen) { "OK" } else { "" };
        hud.text([x + 90., 190.], [8.; 2], 1, state);
        if teams {
            hud.text([x + 6., 214.], [8.; 2], 0, ["TEAM A", "TEAM B"][i % 2]);
        }
    }
}
