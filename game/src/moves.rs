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
    AirStrike,
    AirKick,
    HeavyKick,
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
pub struct Leap {
    pub clip: usize,
    pub heights: Vec<f32>,
    pub contact: u16,
}
#[derive(Clone, Default)]
pub struct Style {
    pub idle: usize,
    tired: usize,
    crouch: usize,
    pub jumps: [Leap; 3],
    guard: [usize; 2],
    hit: usize,
    low_hit: usize,
    fall: usize,
    rise: usize,
    pub rise_ticks: u16,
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
            ("Air attack", 0, 13),
            ("Air attack", 4, 17),
            ("Attack", 6, 20),
        ] {
            let clip = find(group, slot)?;
            let (mut path, startup, reach) = model.measure(clip);
            // A diagonal lunge can pass completely beside a stationary target
            // before its swing. Align those lunges with the chosen attack axis.
            if matches!(group, "Special" | "Dash attack") && (path[startup as usize].y - path[0].y).abs() > 0.43 {
                for point in &mut path {
                    point.y = 0.;
                }
            }
            attacks.push(Move { clip, path, startup, reach, damage });
        }
        let jump = |group| -> Result<Leap> {
            let clip = find(group, 0)?;
            let heights = model.heights(clip);
            let contact = heights.iter().rposition(|h| *h > 1.05).context("Jump never leaves the ground")? + 1;
            Ok(Leap { clip, heights, contact: contact as u16 })
        };
        let mut jumps = [jump("Jump")?, jump("Jump forward")?, jump("Jump back")?];
        // Some directional clips contain only the upward half of a jump.
        for i in 1..3 {
            if jumps[i].heights.last().is_some_and(|h| *h > 0.1) {
                jumps[i] = jumps[0].clone();
            }
        }
        let rise = find("Get up", 0)?;
        Ok(Self {
            idle: find("Stand", 0)?,
            tired: find("Stand (tired)", 0)?,
            crouch: find("Crouch", 0)?,
            jumps,
            guard: [find("Guard", 2)?, find("Guard", 4)?],
            hit: find("Hit standing", 0)?,
            low_hit: find("Hit crouching", 0)?,
            fall: find("Fall", 0)?,
            rise,
            rise_ticks: clips[rise].frames as u16,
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
            Action::Tired => (self.tired, true),
            Action::Crouch => (self.crouch, true),
            Action::Jump(i) => (self.jumps[i].clip, false),
            Action::Block(low) => (self.guard[usize::from(low)], false),
            Action::Hit => (self.hit, false),
            Action::LowHit => (self.low_hit, false),
            Action::Fall => (self.fall, false),
            Action::Rise => (self.rise, false),
            Action::Down => (self.down, false),
            Action::Step(i) => (self.steps[i], true),
            Action::Attack(kind) => (self.attack(kind).clip, false),
        }
    }
}
