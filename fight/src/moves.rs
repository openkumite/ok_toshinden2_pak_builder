//! Which command leads to which special move. The disc has the moves in pairs, a light one and a heavy one, but its
//! commands are in its program: these are ours, dealt out by what a move does.
use crate::{
    Launch,
    model::{AFTER, Model},
};
use std::collections::VecDeque;

/// Commands are remembered so long, in ticks.
pub const MEMORY: usize = 48;
/// The least of their health at which the moves of the desperate begin, and what a full gauge is.
pub const DESPERATE: i32 = 2500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Special,
    /// Takes the whole gauge.
    Super,
    /// Only for who has little health left.
    Desperate,
}

#[derive(Clone, Debug)]
pub struct Move {
    /// Light and heavy.
    pub clips: [usize; 2],
    pub way: &'static [u8],
    pub kick: bool,
    pub class: Class,
    pub air: bool,
}

pub struct Book {
    pub moves: Vec<Move>,
    /// The motion of each of the disc's slots: four buttons, near and far, and so for each stance.
    slots: Vec<Option<usize>>,
}

const BALL: &[u8] = &[2, 3, 6];
const RISE: &[u8] = &[6, 2, 3];
const TWICE: &[u8] = &[2, 3, 6, 2, 3, 6];
const TWICE_BACK: &[u8] = &[2, 1, 4, 2, 1, 4];
const REST: [(&[u8], bool); 6] = [
    (&[2, 1, 4], false),
    (BALL, true),
    (RISE, true),
    (&[2, 1, 4], true),
    (&[6, 3, 2, 1, 4], false),
    (&[6, 3, 2, 1, 4], true),
];
/// Whose pairs do not begin at slot 45: there is a single one before them, or none.
const FIRST: [(usize, usize); 5] = [(7, 46), (8, 46), (9, 46), (13, 44), (14, 46)];

impl Book {
    pub fn new(fighter: usize, commands: &[Option<usize>], model: &Model, shots: &[Launch]) -> Self {
        let first = FIRST.iter().find(|f| f.0 == fighter).map_or(45, |f| f.1);
        // (below 200 are the plain blows again)
        let own =
            |slot: usize| commands.get(slot).copied().flatten().filter(|c| *c >= 200 && model.clips.contains_key(c));
        let mut moves: Vec<Move> = vec![];
        let great = [
            (42, TWICE_BACK, false, Class::Desperate),
            (43, TWICE, false, Class::Super),
            (44, TWICE, true, Class::Super),
        ];
        for (slot, way, kick, class) in great {
            if let Some(clip) = own(slot).filter(|_| slot < first) {
                moves.push(Move { clips: [clip; 2], way, kick, class, air: false });
            }
        }
        let known = |moves: &[Move], clip: usize| moves.iter().any(|m| m.clips.contains(&clip));
        let last = commands.len();
        let single = (45..first).map(|s| [s, s]);
        let pairs = |from: usize, to: usize| (from..to).step_by(2).map(|s| [s, s + 1]);
        // on the ground, and in the air
        let split = 74 + usize::from(first % 2 == 1);
        let ground: Vec<_> = single.chain(pairs(first, split)).collect();
        for (slots, air) in [(ground, false), (pairs(split, last).collect(), true)] {
            for pair in slots {
                let [light, heavy] = pair.map(own);
                let Some(light) = light.or(heavy) else { continue };
                let clips = [light, heavy.unwrap_or(light)];
                // (one only hurts who does it)
                if clips.iter().all(|c| known(&moves, *c)) || !model.clips[&light].harm.is_empty() {
                    continue;
                }
                let taken = |moves: &[Move], way: &[u8], kick: bool| {
                    moves.iter().any(|m| m.air == air && m.way == way && m.kick == kick)
                };
                let clip = &model.clips[&light];
                let ball = clip.shots.iter().filter_map(|s| shots.get(usize::try_from(s.2).ok()?));
                let ball = ball.into_iter().any(|s| s.hurts() && s.flies() && s.speed > 0.);
                let high = (0..clip.frames).map(|f| model.places(Some((clip, f)))[model.names["bone_00"]].0.y);
                let rises = !clip.strikes.is_empty() && high.fold(0., f32::max) >= 1.;
                let wish = [(BALL, false, ball), (RISE, false, rises)].into_iter().filter(|w| w.2).map(|w| (w.0, w.1));
                // (what is left when all are dealt out)
                let rest = REST.into_iter().chain([(BALL, false), (RISE, false)]);
                let Some((way, kick)) = wish.chain(rest).find(|w| !taken(&moves, w.0, w.1)) else { continue };
                moves.push(Move { clips, way, kick, class: Class::Special, air });
            }
        }
        // the longest command first, and of those as long, what ends nearer to where it begins
        moves.sort_by_key(|m| (std::cmp::Reverse(m.way.len()), m.way != RISE));
        let slots = commands.iter().map(|c| c.filter(|c| model.clips.contains_key(c))).collect();
        Self { moves, slots }
    }
    /// The plain blow of a slot.
    pub fn blow(&self, slot: usize) -> Option<usize> {
        *self.slots.get(slot)?
    }
    pub fn is_special(&self, clip: usize) -> Option<&Move> {
        self.moves.iter().find(|m| m.clips.contains(&(clip % AFTER)))
    }
    /// The motion the last directions (the newest first) and a button lead to.
    pub fn told(
        &self,
        dirs: &VecDeque<u8>,
        kick: bool,
        strong: bool,
        full: bool,
        health: i32,
        air: bool,
    ) -> Option<usize> {
        let may = |m: &&Move| {
            m.kick == kick
                && m.air == air
                && match m.class {
                    Class::Special => true,
                    Class::Super => full,
                    Class::Desperate => health <= DESPERATE,
                }
        };
        let m = self.moves.iter().filter(may).find(|m| said(dirs, m.way))?;
        Some(m.clips[usize::from(strong)])
    }
}

/// Whether the directions end with this command, each soon after the one before.
fn said(dirs: &VecDeque<u8>, way: &[u8]) -> bool {
    let mut now = 0;
    // (one that ends with a slant is over once the stick is let go or goes on)
    let mut within = if way == RISE { 5 } else { 10 };
    for want in way.iter().rev() {
        match dirs.iter().skip(now).take(within).position(|d| d == want) {
            Some(k) => now += k + 1,
            None => return false,
        }
        within = 12;
    }
    true
}

/// Whether a direction was tapped twice just now.
pub fn tapped(dirs: &VecDeque<u8>, dir: u8) -> bool {
    let mut runs = dirs.iter().take(16).copied().collect::<Vec<_>>();
    runs.dedup();
    dirs.front() == Some(&dir) && dirs.get(1).is_some_and(|d| *d != dir) && runs.starts_with(&[dir, 5, dir])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_told_apart() {
        let dirs = |s: &[(u8, usize)]| s.iter().rev().flat_map(|(d, n)| vec![*d; *n]).collect::<VecDeque<u8>>();
        let ball = dirs(&[(5, 20), (2, 4), (3, 3), (6, 3)]);
        assert!(said(&ball, BALL) && !said(&ball, RISE) && !said(&ball, TWICE));
        let rise = dirs(&[(5, 20), (6, 4), (5, 2), (2, 3), (3, 3)]);
        assert!(said(&rise, RISE) && !said(&rise, BALL));
        assert!(said(&dirs(&[(2, 4), (3, 3), (6, 3), (2, 4), (3, 3), (6, 3)]), TWICE));
        assert!(!said(&dirs(&[(2, 4), (3, 3), (6, 30)]), BALL));
        assert!(tapped(&dirs(&[(5, 9), (6, 4), (5, 3), (6, 1)]), 6));
        assert!(!tapped(&dirs(&[(5, 9), (6, 4), (5, 3), (6, 2)]), 6) && !tapped(&dirs(&[(6, 4), (3, 3), (6, 1)]), 6));
    }
}
