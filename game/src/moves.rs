//! Select a playable subset by the converter's action groups. A motion's
//! horizontal path, duration and reach all come from that fighter's GLB.
use crate::{Clip, fight::Action, model::Model};
use anyhow::{Context, Result};
use glam::Vec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attack {
    Strike,
    Kick,
    Power,
    Sweep,
    Special,
    Dash,
}

#[derive(Clone)]
pub struct Move {
    pub clip: usize,
    pub startup: u16,
    pub reach: f32,
    pub damage: u8,
    pub path: Vec<Vec2>,
}
impl Move {
    pub fn delta(&self, tick: u16) -> Vec2 {
        let i = usize::from(tick);
        match (self.path.get(i.saturating_sub(1)), self.path.get(i)) {
            (Some(a), Some(b)) => (*b - *a).clamp_length_max(0.14),
            _ => Vec2::ZERO,
        }
    }
}

#[derive(Clone, Default)]
pub struct Style {
    pub idle: usize,
    guard: [usize; 2],
    hit: usize,
    down: usize,
    steps: [usize; 4],
    pub attacks: Vec<Move>,
}
impl Style {
    pub fn load(model: &Model, clips: &[Clip]) -> Result<Self> {
        let find = |group: &str, n: usize| {
            clips
                .iter()
                .enumerate()
                .filter(|(_, c)| c.group == group)
                .nth(n)
                .map(|(i, _)| i)
                .with_context(|| format!("Missing {group} motion {n} in {}", model.file))
        };
        let mut attacks = vec![];
        for (group, slot, damage) in [
            ("Attack", 0, 9),
            ("Attack", 4, 14),
            ("Attack", 2, 24),
            ("Attack", 14, 16),
            ("Special", 2, 26),
            ("Dash attack", 0, 18),
        ] {
            let clip = find(group, slot)?;
            let (path, startup, reach) = model.measure(clip);
            attacks.push(Move { clip, path, startup, reach, damage });
        }
        Ok(Self {
            idle: find("Stand", 0)?,
            guard: [find("Guard", 2)?, find("Guard", 3)?],
            hit: find("Hit standing", 0)?,
            down: find("Hit on ground", 0)?,
            steps: [find("Walk forward", 0)?, find("Walk back", 0)?, find("Sidestep", 0)?, find("Sidestep", 1)?],
            attacks,
        })
    }
    pub fn attack(&self, kind: Attack) -> &Move {
        &self.attacks[kind as usize]
    }
    pub fn motion(&self, action: Action) -> (usize, bool) {
        match action {
            Action::Idle => (self.idle, true),
            Action::Block(low) => (self.guard[usize::from(low)], false),
            Action::Hit => (self.hit, false),
            Action::Down => (self.down, false),
            Action::Step(i) => (self.steps[i], true),
            Action::Attack(kind) => (self.attack(kind).clip, false),
        }
    }
}
