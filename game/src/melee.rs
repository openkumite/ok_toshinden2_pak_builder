//! Three or four fighters at once, or fewer: each for themselves, or two against two. The disc's program knows of two
//! only, so these fights are the fighters' own motions and blows ([`ok_toshinden2_fight`]) by rules in Rust. Nothing
//! here looks at the clock or draws: every computer in a room plays the same.
use glam::Vec3;
use ok_pak_common::{
    input::Pad,
    versus::{self, Contact, View, body_overlap, contacts},
};
use ok_toshinden2_fight::{Fighter, guest::Guest};
use std::sync::Arc;

use crate::console::pad;

pub const MOST: usize = 4;
/// Metres from the middle to each side of the ring.
pub const EDGE: f32 = 7.76;
/// Metres there are at least between the places two stand on.
const ROOM: f32 = 0.35;
/// Rounds to win, and those after which it is over in any case.
pub const GOAL: u8 = 2;
const LAST: u32 = 9;
/// Ticks of a round, of what is before it, and of what follows it.
pub const SECONDS: u32 = 60;
const READY: u32 = 150;
const KO: u32 = 130;
const RESULT: u32 = 240;
/// Ticks after a blow in which it can still take one out of the ring.
const SHAKEN: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Ko,
    RingOut,
    Time,
}

/// Each with the ticks since it began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Ready(u32),
    Fight(u32),
    Down(u32, End),
    Result(u32, End),
    Over,
}

pub struct Seat {
    pub guest: Guest,
    pub team: usize,
    pub target: usize,
    /// Who has them in the hands.
    pub held: Option<usize>,
    pub holds: Option<usize>,
    /// How long they have been falling beside the ring.
    pub out: Option<u32>,
    shaken: u32,
    human: bool,
    last: u16,
}
impl Seat {
    /// Takes part in the round still.
    pub fn alive(&self) -> bool {
        self.out.is_none() && self.guest.health() > 0
    }
    fn view(&self) -> View {
        let mut v = self.guest.view();
        // (the two of a throw are for themselves)
        v.invulnerable |= self.held.is_some() || self.holds.is_some() || self.out.is_some();
        v
    }
    /// Of 10000.
    pub fn health(&self, all: &[Self]) -> i32 {
        match self.held.and_then(|by| all.get(by)) {
            Some(by) => by.guest.victim().health,
            None if self.out.is_some() => 0,
            None => self.guest.health(),
        }
    }
}

pub struct Melee {
    pub seats: Vec<Seat>,
    pub wins: [u8; MOST],
    won: Option<usize>,
    /// From 1.
    pub round: u32,
    pub phase: Phase,
    /// Ticks left of the round.
    pub clock: u32,
    pub ticks: u32,
    /// To the right of the picture.
    pub axis: Vec3,
    /// The referee's words of this tick.
    pub said: Vec<u32>,
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0., v.z)
}

impl Melee {
    /// `humans`: how many of them, from the first, are played by people.
    pub fn new(fighters: &[Arc<Fighter>], humans: usize, teams: bool) -> Self {
        let seats = fighters.iter().enumerate().take(MOST).map(|(i, f)| Seat {
            guest: Guest::load(f.clone()),
            team: if teams { i % 2 } else { i },
            target: 0,
            held: None,
            holds: None,
            out: None,
            shaken: 0,
            human: i < humans,
            last: !0,
        });
        let mut m = Self {
            seats: seats.collect(),
            wins: [0; MOST],
            won: None,
            round: 0,
            phase: Phase::Over,
            clock: 0,
            ticks: 0,
            axis: Vec3::X,
            said: vec![],
        };
        m.start();
        m
    }
    fn start(&mut self) {
        // (who fight together stand on one side)
        let places: &[[f32; 2]] = match self.seats.len() {
            0..=2 => &[[-1.2, 0.], [1.2, 0.]],
            3 => &[[-1.8, 0.9], [1.8, 0.9], [0., -1.9]],
            _ => &[[-1.8, 1.2], [1.8, 1.2], [-1.9, -1.2], [1.9, -1.2]],
        };
        let at = |i: usize| places.get(i).map_or(Vec3::ZERO, |p| Vec3::new(p[0], 0., p[1]));
        self.axis = Vec3::X;
        let count = self.seats.len();
        for (i, s) in self.seats.iter_mut().enumerate() {
            s.target = if i ^ 1 < count { i ^ 1 } else { 0 };
            s.guest.set_floor(0.);
            s.guest.reset(at(i), at(s.target));
            (s.held, s.holds, s.out, s.shaken) = (None, None, None, 0);
            // (how they think comes from where they stand)
            s.guest.set_cpu(false);
            s.guest.set_cpu(!s.human);
        }
        self.round += 1;
        self.clock = SECONDS * 60;
        self.phase = Phase::Ready(0);
        self.said.push(10 + self.round.min(10));
    }
    pub fn foes(&self, a: usize, b: usize) -> bool {
        self.seats[a].team != self.seats[b].team
    }
    /// The teams that are still in the round.
    fn left(&self) -> Vec<usize> {
        let mut all: Vec<_> = self.seats.iter().filter(|s| s.alive() || s.held.is_some()).map(|s| s.team).collect();
        all.sort_unstable();
        all.dedup();
        all
    }
    /// Who won the round that has just ended.
    fn winner(&self, end: End) -> Option<usize> {
        if end != End::Time {
            return self.left().first().copied();
        }
        let sum =
            |team: usize| self.seats.iter().filter(|s| s.team == team).map(|s| s.health(&self.seats)).sum::<i32>();
        let all: Vec<_> = self.left().into_iter().map(|t| (sum(t), t)).collect();
        let best = all.iter().max()?;
        (all.iter().filter(|a| a.0 == best.0).count() == 1).then_some(best.1)
    }
    /// The team that won the last round.
    pub fn winning(&self) -> Option<usize> {
        self.won
    }
    /// The nearest foe, or with `after` the next one after that.
    fn aim(&self, i: usize, after: Option<usize>) -> Option<usize> {
        let count = self.seats.len();
        let fit = |j: &usize| self.foes(i, *j) && self.seats[*j].alive();
        if let Some(j) = after {
            return (1..=count).map(|k| (j + k) % count).find(fit);
        }
        let at = self.seats[i].guest.position();
        let far = |j: &usize| self.seats[*j].guest.position().distance_squared(at);
        (0..count).filter(fit).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// A tick. `pads`: as the console's.
    pub fn tick(&mut self, pads: [u16; MOST]) {
        self.ticks += 1;
        self.said.clear();
        let start = self.seats.iter().zip(pads).any(|(s, p)| s.human && p & !s.last & pad::START != 0);
        match self.phase {
            Phase::Ready(t) if t >= READY => {
                self.phase = Phase::Fight(0);
            }
            Phase::Ready(t) => self.phase = Phase::Ready(t + 1),
            Phase::Fight(t) => {
                self.phase = Phase::Fight(t + 1);
                self.clock = self.clock.saturating_sub(1);
            }
            Phase::Down(t, end) if t >= KO => self.result(end),
            Phase::Down(t, end) => self.phase = Phase::Down(t + 1, end),
            Phase::Result(t, _) if t >= RESULT || start && t > 60 => {
                if self.round >= LAST || self.wins.iter().any(|w| *w >= GOAL) {
                    self.phase = Phase::Over;
                } else {
                    self.start();
                }
            }
            Phase::Result(t, end) => self.phase = Phase::Result(t + 1, end),
            Phase::Over => return,
        }
        self.step(pads);
        if let Phase::Fight(_) = self.phase {
            let left = self.left();
            let end = if left.len() < 2 {
                let out = self.seats.iter().any(|s| s.out.is_some_and(|t| t < 2));
                Some(if out { End::RingOut } else { End::Ko })
            } else {
                (self.clock == 0).then_some(End::Time)
            };
            if let Some(end) = end {
                self.phase = Phase::Down(0, end);
                self.said.push(match end {
                    End::Ko => 5,
                    End::RingOut => 3,
                    End::Time => 9,
                });
            }
        }
    }
    fn result(&mut self, end: End) {
        let winner = self.winner(end);
        self.won = winner;
        if let Some(team) = winner {
            self.wins[team] += 1;
        }
        self.phase = Phase::Result(0, end);
        for s in &mut self.seats {
            if Some(s.team) == winner && s.alive() && s.held.is_none() && s.holds.is_none() && s.guest.free() {
                let (at, front) = (s.guest.position(), self.axis.cross(Vec3::Y));
                s.guest.win(at, front);
            }
        }
    }

    fn step(&mut self, pads: [u16; MOST]) {
        let fights = matches!(self.phase, Phase::Fight(_));
        let phase = match self.phase {
            Phase::Ready(_) => versus::Phase::Ready,
            Phase::Fight(_) => versus::Phase::Fight,
            Phase::Down(..) => versus::Phase::Ko,
            Phase::Result(..) | Phase::Over => versus::Phase::Result,
        };
        let count = self.seats.len();
        for i in 0..count {
            let (pad, was) = (pads[i], std::mem::replace(&mut self.seats[i].last, pads[i]));
            let gone = !self.seats[self.seats[i].target].alive();
            let next = if self.seats[i].human {
                let wish = fights && pad & !was & (pad::R1 | pad::R2) != 0;
                if gone {
                    self.aim(i, None)
                } else if wish {
                    self.aim(i, Some(self.seats[i].target))
                } else {
                    None
                }
            } else {
                // (the computer's do not all look up at once)
                let due = (self.ticks + 71 * i as u32).is_multiple_of(240);
                if gone || due { self.aim(i, None) } else { None }
            };
            if let Some(j) = next {
                self.seats[i].target = j;
            }
        }
        let views: Vec<_> = self.seats.iter().map(Seat::view).collect();
        for i in 0..count {
            let pad = pads[i];
            let s = &mut self.seats[i];
            s.shaken = s.shaken.saturating_sub(1);
            if let Some(t) = &mut s.out {
                *t += 1;
                s.guest.hush();
                if *t < 90 {
                    s.guest.shift(Vec3::Y * -0.0035 * *t as f32);
                }
                continue;
            }
            if s.held.is_some() {
                s.guest.hush();
                continue;
            }
            if let Some(victim) = s.holds {
                let both = pad::SQUARE | pad::TRIANGLE;
                let escape = self.seats[victim].human && pads[victim] & both != 0;
                let s = &mut self.seats[i];
                if s.guest.step_grab(escape) {
                    let v = s.guest.victim();
                    s.holds = None;
                    let other = &mut self.seats[victim];
                    other.held = None;
                    other.guest.release(&v);
                    other.shaken = SHAKEN;
                }
                continue;
            }
            let side = if pad & pad::L1 != 0 { 1. } else { -f32::from(pad & pad::L2 != 0) };
            if fights && s.human && side != 0. {
                // (to the front or to the back of the picture, whichever way they look)
                let front = self.axis.cross(Vec3::Y) * side;
                let left = Vec3::Y.cross(views[i].forward);
                s.guest.sidestep(left.dot(front) > 0.);
            }
            let on = |b: u16| pad & b != 0;
            let button = |b: u16, n: u8| u8::from(on(b)) << n;
            let held = Pad {
                up: on(pad::UP),
                down: on(pad::DOWN),
                left: on(pad::LEFT),
                right: on(pad::RIGHT),
                buttons: button(pad::SQUARE, 0)
                    | button(pad::TRIANGLE, 1)
                    | button(pad::CROSS, 2)
                    | button(pad::CIRCLE, 3),
                start: false,
            };
            s.guest.step(held, &views[s.target], self.axis, phase);
        }
        if fights {
            self.blows();
            self.throws();
        }
        self.apart();
        self.edge();
        self.look();
    }
    fn blows(&mut self) {
        let views: Vec<_> = self.seats.iter().map(Seat::view).collect();
        let mut hits: Vec<(usize, usize, Contact)> = vec![];
        for (i, me) in views.iter().enumerate().filter(|v| v.1.attack.is_some() && !v.1.invulnerable) {
            // (a blow meets everybody it goes through, but friends)
            for (j, other) in views.iter().enumerate().filter(|(j, _)| *j != i && self.foes(i, *j)) {
                hits.extend(contacts([me, other]).into_iter().filter(|c| c.attacker == 0).map(|c| (i, j, c)));
            }
        }
        let mut done = [false; MOST];
        for (i, j, c) in hits {
            if !std::mem::replace(&mut done[i], true) {
                self.seats[i].guest.connected(&c);
            }
            self.seats[j].guest.hit(&c, &views[i]);
            self.seats[j].shaken = SHAKEN;
        }
    }
    fn throws(&mut self) {
        for i in 0..self.seats.len() {
            let j = self.seats[i].target;
            let busy = |s: &Seat| s.held.is_some() || s.holds.is_some() || !s.alive();
            if busy(&self.seats[i]) || busy(&self.seats[j]) || !self.foes(i, j) {
                continue;
            }
            let other = self.seats[j].view();
            if self.seats[i].guest.grab(&other).is_some_and(|g| g.touches(&other)) {
                self.seats[i].guest.begin_grab(&other);
                self.seats[i].holds = Some(j);
                self.seats[j].held = Some(i);
            }
        }
    }
    /// Nobody stands in another.
    fn apart(&mut self) {
        let solid = |s: &Seat| s.alive() && s.held.is_none() && s.holds.is_none() && !s.guest.lies();
        for i in 0..self.seats.len() {
            for j in i + 1..self.seats.len() {
                if !solid(&self.seats[i]) || !solid(&self.seats[j]) {
                    continue;
                }
                let way = flat(self.seats[j].guest.position() - self.seats[i].guest.position());
                let way = way.normalize_or(Vec3::X);
                let (a, b) = (&self.seats[i].guest, &self.seats[j].guest);
                // (who leans forward in a walk would else come to where the other stands, and past them)
                let off = b.position() - a.position();
                let root = if off.y.abs() < 1. { ROOM - flat(off).length() } else { 0. };
                let deep = body_overlap(&a.body(), &b.body(), way).max(root).min(0.12);
                if deep > 0. {
                    self.seats[i].guest.shift(way * deep * -0.5);
                    self.seats[j].guest.shift(way * deep * 0.5);
                }
            }
        }
    }
    /// Who walks stops at the ring's edge; who is struck there falls.
    fn edge(&mut self) {
        let fights = matches!(self.phase, Phase::Fight(_) | Phase::Down(..));
        for s in &mut self.seats {
            if s.out.is_some() || s.held.is_some() {
                continue;
            }
            let at = s.guest.position();
            let back = flat(at.clamp(Vec3::splat(-EDGE), Vec3::splat(EDGE)) - at);
            if back == Vec3::ZERO {
                continue;
            }
            if fights && s.holds.is_none() && s.shaken > 0 && s.guest.loose() {
                let forward = s.guest.view().forward;
                s.guest.release(&View { position: at, forward, health: 0, down: true, ..View::default() });
                s.out = Some(0);
            } else {
                s.guest.shift(back);
            }
        }
    }
    /// The picture turns to show the last two side by side.
    fn look(&mut self) {
        let left: Vec<_> = self.seats.iter().filter(|s| s.alive()).map(|s| s.guest.position()).collect();
        let [a, b] = left[..] else { return };
        let way = flat(b - a).normalize_or(self.axis);
        let way = if way.dot(self.axis) < 0. { -way } else { way };
        self.axis = (self.axis + (way - self.axis) * 0.03).normalize_or(Vec3::X);
    }
    pub fn hash(&self) -> u32 {
        let own = [self.clock, self.round, self.wins.iter().fold(0, |h, w| h * 16 + u32::from(*w))];
        let all = self.seats.iter().map(|s| {
            let sum = s.guest.checksum();
            (sum ^ sum >> 32) as u32 ^ (s.target as u32) << 8 ^ s.out.unwrap_or(999)
        });
        own.into_iter().chain(all).fold(0x811c_9dc5, |h, v| (h ^ v).wrapping_mul(0x0100_0193))
    }
}
