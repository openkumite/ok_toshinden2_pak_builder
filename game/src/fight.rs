//! Local 60 Hz matches. Resolve both players against the same positions so simultaneous attacks can trade.
use crate::moves::{Attack, Style};
use glam::Vec2;
use kumite_sdk::{Input, Key, button::*};

// Internal controls use the original OpenKumite bindings plus a fourth attack.
const STRONG_KICK: u16 = 1 << 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub seconds: u16,
    pub wins: u8,
    pub difficulty: u8,
    pub life: [u8; 2],
    pub button_guard: bool,
}
impl Default for Rules {
    fn default() -> Self {
        Self { seconds: 60, wins: 2, difficulty: 4, life: [100; 2], button_guard: false }
    }
}

// Preserve double-button commands while separating weapon and kick strengths.
fn four_button(pad: u16, back: u16, threatened: bool) -> u16 {
    let mut bits = pad & !15;
    bits |= match pad & 15 {
        0 if threatened && pad & back != 0 => 4,
        0 => 0,
        1 => 1,
        2 => 8,
        4 => 2,
        8 => STRONG_KICK,
        _ => 3,
    };
    bits
}
const READY: u16 = 80;
const GAP: f32 = 0.85;
// The regular arena floor meshes span approximately -7.76 to +7.76 on X and Z.
pub const EDGE: f32 = 7.76;
const FOOTING: f32 = EDGE - 0.40;
const STUN: u16 = 16;
const RECOIL: u16 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Arcade,
    Solo,
    Versus,
    Practice,
    Demo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Idle,
    Tired,
    Crouch,
    Jump(usize),
    Step(usize),
    Block(bool),
    Attack(Attack),
    Hit,
    LowHit,
    Down,
    Rise,
    Fall,
}

#[derive(Clone, Copy)]
struct Flight {
    direction: usize,
    tick: u16,
    pending: Option<Attack>,
}

#[derive(Clone, Copy)]
pub struct Player {
    pub pos: Vec2,
    pub hp: u8,
    pub action: Action,
    pub frame: u16,
    pub combo: u8,
    chain: u16,
    pub health_trail: u8,
    pub height: f32,
    flight: Option<Flight>,
    jump_buffer: u8,
    connected: bool,
    knockback: Vec2,
    knockdown: bool,
    locked: Vec2,
    buffer: Option<(Attack, u8)>,
}

impl Player {
    fn new(x: f32, hp: u8) -> Self {
        Self {
            pos: Vec2::new(x, 0.),
            hp,
            action: Action::Idle,
            frame: 0,
            combo: 0,
            chain: 0,
            health_trail: hp,
            height: 0.,
            flight: None,
            jump_buffer: 0,
            connected: false,
            knockback: Vec2::ZERO,
            knockdown: false,
            locked: Vec2::X,
            buffer: None,
        }
    }
    fn set(&mut self, action: Action) {
        if self.action != action {
            self.frame = 0;
            self.action = action;
        }
    }
    pub fn facing(self, axis: Vec2) -> Vec2 {
        if matches!(self.action, Action::Attack(_) | Action::Jump(_)) { self.locked } else { axis }
    }
    pub fn near_edge(self) -> bool {
        self.pos.abs().max_element() > EDGE - 1.
    }
    pub fn motion_tick(self) -> u32 {
        // Recovery plays one animation frame per game tick.
        u32::from(self.frame) * if self.action == Action::Rise { 2 } else { 1 }
    }
    // Jump animations already include their vertical displacement. Other
    // poses (airborne strikes, interrupted jumps, falls) need an offset.
    pub fn lift(self) -> f32 {
        match self.action {
            Action::Jump(_) => 0.,
            Action::Fall => -0.006 * f32::from(self.frame.min(45)).powi(2),
            _ => self.height,
        }
    }
    pub fn draw_pos(self) -> Vec2 {
        if self.action == Action::Fall {
            self.pos + self.knockback.normalize_or_zero() * (f32::from(self.frame.min(30)) * 0.056)
        } else {
            self.pos
        }
    }
    fn queue(&mut self, pad: u16, press: u16, frozen: bool, toward: u16) {
        if press & UP != 0 && self.flight.is_none() {
            self.jump_buffer = 7;
        } else if !frozen {
            self.jump_buffer = self.jump_buffer.saturating_sub(1);
        }
        let low = pad & DOWN != 0;
        let attack = if press & 3 == 3 || (low && press & 8 != 0) {
            Some(Attack::Special)
        } else if press & STRONG_KICK != 0 {
            Some(if low { Attack::Sweep } else { Attack::HeavyKick })
        } else if press & 8 != 0 && pad & toward != 0 {
            Some(Attack::Dash)
        } else if press & 8 != 0 {
            Some(Attack::Power)
        } else if press & 2 != 0 {
            Some(if low { Attack::Sweep } else { Attack::Kick })
        } else if press & 1 != 0 {
            Some(Attack::Strike)
        } else {
            None
        };
        if let Some(a) = attack {
            self.buffer = Some((a, 9));
        } else if !frozen {
            self.buffer = self.buffer.filter(|(_, n)| *n > 1).map(|(a, n)| (a, n - 1));
        }
    }
    fn begin_attack(&mut self, kind: Attack, axis: Vec2) {
        self.locked = axis;
        self.frame = 0;
        self.connected = false;
        self.action = Action::Attack(kind);
    }

    fn airborne(&mut self, mut flight: Flight, style: &Style) {
        let jump = &style.jumps[flight.direction];
        let heights = &jump.heights;
        let tick = usize::from(flight.tick);
        let Some(&height) = heights.get(tick) else {
            self.flight = None;
            self.height = 0.;
            self.set(Action::Idle);
            return;
        };
        self.height = height;
        let travel = [0., 1.85, -1.58][flight.direction];
        self.pos += self.locked * (travel / heights.len() as f32);
        // Align the extension with torso height on descent. Skip the wind-up
        // of long clips and late inputs, always leaving time to react.
        if matches!(self.action, Action::Jump(_)) {
            if let Some((a, _)) = self.buffer.take() {
                flight.pending = Some(match a {
                    Attack::Kick | Attack::HeavyKick | Attack::Sweep => Attack::AirKick,
                    _ => Attack::AirStrike,
                });
            }
            if let Some(a) = flight.pending {
                let startup = style.attack(a).startup;
                let remaining = jump.contact.saturating_sub(flight.tick);
                if remaining <= startup.min(24) {
                    self.begin_attack(a, self.locked);
                    self.frame = startup.saturating_sub(remaining.max(5));
                    flight.pending = None;
                }
            }
        } else {
            self.buffer = None;
        }
        flight.tick += 1;
        self.flight = Some(flight);
    }

    fn advance(&mut self, pad: u16, axis: Vec2, sign: f32, style: &Style) {
        self.frame = self.frame.wrapping_add(1);
        self.chain = self.chain.saturating_sub(1);
        if self.chain == 0 {
            self.combo = 0;
        }
        if self.health_trail > self.hp && !matches!(self.action, Action::Hit | Action::LowHit) {
            self.health_trail = self.health_trail.saturating_sub(2).max(self.hp);
        }
        if let Some(flight) = self.flight {
            self.airborne(flight, style);
            return;
        }
        match self.action {
            Action::Hit | Action::LowHit => {
                self.height = (self.height - 0.14).max(0.);
                if self.frame <= RECOIL {
                    // Triangular ease-out, with total displacement equal to knockback.
                    let total = RECOIL * (RECOIL + 1) / 2;
                    self.pos += self.knockback * (f32::from(RECOIL + 1 - self.frame) / f32::from(total));
                }
                if self.frame < STUN || self.height > 0. {
                    return;
                }
                if self.knockdown {
                    self.set(Action::Down);
                    return;
                }
            }
            Action::Down => {
                if self.frame >= 24 {
                    self.set(Action::Rise);
                }
                return;
            }
            Action::Rise if self.frame < style.rise_ticks => return,
            Action::Attack(a) => {
                let m = style.attack(a);
                self.pos += self.locked.rotate(m.delta(self.frame));
                let cancel = a == Attack::Strike
                    && self.combo > 0
                    && self.connected
                    && self.buffer.is_some()
                    && self.frame >= m.startup + 6;
                if usize::from(self.frame) < m.path.len() && !cancel {
                    return;
                }
            }
            _ => {}
        }
        let held = |bit| f32::from(u8::from(pad & bit != 0));
        let forward = sign * (held(RIGHT) - held(LEFT));
        let low = pad & DOWN != 0;
        let guard = pad & (4 | SHOULDERS[3]) != 0;
        if self.jump_buffer > 0 && !low && !guard {
            self.jump_buffer = 0;
            let direction = if forward == 0. {
                0
            } else if forward > 0. {
                1
            } else {
                2
            };
            self.set(Action::Jump(direction));
            self.locked = axis;
            self.airborne(Flight { direction, tick: 0, pending: None }, style);
        } else if let Some((a, _)) = self.buffer.take() {
            self.begin_attack(a, axis);
        } else if guard {
            self.set(Action::Block(low));
        } else if low {
            self.set(Action::Crouch);
        } else {
            let side = sign * (held(TAG | SHOULDERS[2]) - held(TARGET | SHOULDERS[0]));
            let action = if side != 0. {
                Action::Step(2 + usize::from(side < 0.))
            } else if forward != 0. {
                Action::Step(usize::from(forward < 0.))
            } else if self.hp <= 23 {
                Action::Tired
            } else {
                Action::Idle
            };
            self.set(action);
            self.pos += axis * (forward * if forward > 0. { 0.042 } else { 0.032 });
            self.pos += axis.perp() * (side * 0.053);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Impact {
    pub point: Vec2,
    pub height: f32,
    pub blocked: bool,
    pub age: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Ready(u16),
    Play,
    Result(u16),
}

pub struct Fight {
    pub mode: Mode,
    pub rules: Rules,
    pub players: [Player; 2],
    pub wins: [u8; 2],
    pub phase: Phase,
    pub ring_outs: bool,
    pub time: u16,
    pub paused: bool,
    pub impact: Option<Impact>,
    pub round: u16,
    pub ticks: u32,
    pub previous: [u16; 2],
    pub styles: [Style; 2],
    freeze: u8,
    pub quiet: u16,
    seed: u32,
    cpu: [u16; 2],
    think: [u8; 2],
}

#[derive(PartialEq, Eq, Debug)]
pub enum Event {
    None,
    Hit,
    Guard,
    Round,
    Finish(usize),
    Continue,
    Leave,
}

impl Fight {
    pub fn new(mode: Mode, styles: [Style; 2], rules: Rules) -> Self {
        Self {
            mode,
            rules,
            styles,
            players: [Player::new(-1.23, rules.life[0]), Player::new(1.23, rules.life[1])],
            ring_outs: mode != Mode::Practice,
            phase: if mode == Mode::Practice { Phase::Play } else { Phase::Ready(READY) },
            wins: [0; 2],
            time: rules.seconds * 60,
            paused: false,
            previous: [0; 2],
            freeze: 0,
            impact: None,
            round: 1,
            ticks: 0,
            quiet: 0,
            seed: 9029,
            cpu: [0; 2],
            think: [0; 2],
        }
    }
    pub fn axis(&self) -> Vec2 {
        (self.players[1].pos - self.players[0].pos).normalize_or(Vec2::X)
    }
    pub fn winner(&self) -> Option<usize> {
        let [a, b] = self.players.map(|p| if p.action == Action::Fall { -1 } else { i16::from(p.hp) });
        (a != b).then_some(usize::from(a < b))
    }
    pub fn finished(&self) -> bool {
        self.wins.contains(&self.rules.wins)
    }
    fn ai(&mut self, i: usize) -> u16 {
        if self.think[i] > 0 {
            self.think[i] -= 1;
            return self.cpu[i];
        }
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let r = (self.seed >> 16) % 100;
        let [a, b] = [self.players[i], self.players[1 - i]];
        let gap = a.pos.distance(b.pos);
        let approach = if i == 0 { RIGHT } else { LEFT };
        let level = self.rules.difficulty;
        self.think[i] = 16 - 2 * level + (r % 9) as u8;
        self.cpu[i] = if a.flight.is_some() {
            if r < 50 { 1 } else { 2 }
        } else if a.near_edge() && r < 40 {
            approach | if r < 20 { TAG } else { TARGET }
        } else if gap > 1.6 && gap < 3.2 && r < 18 {
            approach | UP | 2
        } else if gap > 1.35 {
            approach
        } else if matches!(b.action, Action::Attack(_)) && r < 11 + 7 * u32::from(level) {
            4 | if b.action == Action::Attack(Attack::Sweep) && r < 30 { DOWN } else { 0 }
        } else {
            match r {
                0..=12 => approach,
                13..=20 => {
                    if i == 0 {
                        LEFT
                    } else {
                        RIGHT
                    }
                }
                21..=24 => TAG,
                25..=29 => TARGET,
                30..=36 => 4,
                37..=57 => 1,
                58..=67 => 2,
                68..=73 => STRONG_KICK,
                74..=82 => DOWN | 2,
                83..=90 => DOWN | 8,
                _ => 8,
            }
        };
        self.cpu[i]
    }
    pub fn ring_out(&self) -> bool {
        self.players.iter().any(|p| p.action == Action::Fall)
    }

    fn space(&mut self) {
        // Only unguarded hit recoil can send someone off the stage. Walking,
        // root motion, blocked hits and body separation all keep their footing.
        let mut limit = [Vec2::splat(FOOTING); 2];
        for (i, p) in self.players.iter_mut().enumerate() {
            if self.ring_outs && matches!(p.action, Action::Hit | Action::LowHit) && p.frame <= RECOIL {
                limit[i] = Vec2::splat(EDGE);
                if p.pos.abs().max_element() > EDGE {
                    p.set(Action::Fall);
                }
            }
            p.pos = p.pos.clamp(-limit[i], limit[i]);
        }
        if self.ring_out() {
            return;
        }
        let axis = self.axis();
        let [a, b] = &mut self.players;
        let push = (GAP - a.pos.distance(b.pos)).max(0.) * 0.5;
        a.pos = (a.pos - axis * push).clamp(-limit[0], limit[0]);
        b.pos = (b.pos + axis * push).clamp(-limit[1], limit[1]);
        // Give the other player the remaining correction at a wall.
        let missing = (GAP - a.pos.distance(b.pos)).max(0.);
        if missing > 0.0001 {
            a.pos = (a.pos - axis * missing).clamp(-limit[0], limit[0]);
            let rest = (GAP - a.pos.distance(b.pos)).max(0.);
            b.pos = (b.pos + axis * rest).clamp(-limit[1], limit[1]);
        }
    }
    fn contact(&mut self) -> Event {
        let before = self.players;
        let mut sound = Event::None;
        for i in 0..2 {
            let j = 1 - i;
            let (a, b) = (before[i], before[j]);
            let Action::Attack(kind) = a.action else { continue };
            let m = self.styles[i].attack(kind);
            let delta = b.pos - a.pos;
            let low = kind == Attack::Sweep;
            let width = if low { 0.9 } else { 0.43 };
            let air = matches!(kind, Attack::AirStrike | Attack::AirKick);
            let active = if air { 7 } else { 3 };
            let ducking = matches!(b.action, Action::Crouch | Action::Block(true));
            if a.connected
                || !(m.startup..m.startup + active).contains(&a.frame)
                || matches!(b.action, Action::Down | Action::Rise)
                || (low && b.height > 0.26)
                || b.height - a.height > 1.16
                || a.height - b.height > 1.45
                || (kind == Attack::Strike && ducking)
                || delta.length() > m.reach
                || delta.dot(a.locked) <= 0.
                || a.locked.perp_dot(delta).abs() > width
            {
                continue;
            }
            self.players[i].connected = true;
            let blocked = b.action == Action::Block(low);
            self.freeze = self.freeze.max(if blocked {
                3
            } else if kind == Attack::Power {
                8
            } else {
                5
            });
            self.quiet = 0;
            let height = if low { 0.36 } else { 1.02 + (a.height + b.height) * 0.5 };
            self.impact = Some(Impact { point: b.pos - a.locked * 0.22, height, blocked, age: 0 });
            let target = &mut self.players[j];
            if blocked {
                target.pos += a.locked * 0.15;
                sound = Event::Guard;
                continue;
            }
            target.hp = target.hp.saturating_sub(m.damage);
            if self.mode == Mode::Practice {
                target.hp = target.hp.max(1)
            }
            target.action = if ducking { Action::LowHit } else { Action::Hit };
            target.frame = 0;
            target.flight = None;
            target.jump_buffer = 0;
            target.buffer = None;
            target.knockdown = matches!(kind, Attack::Power | Attack::Sweep) || b.height > 0.3;
            let distance = match kind {
                Attack::Power => 1.35,
                Attack::Dash | Attack::Special | Attack::HeavyKick => 0.92,
                Attack::Sweep | Attack::AirKick => 0.6,
                _ => 0.46,
            };
            target.knockback = a.locked * distance;
            let attacker = &mut self.players[i];
            attacker.combo = attacker.combo.saturating_add(1);
            attacker.chain = 35;
            sound = Event::Hit;
        }
        sound
    }
    fn next_round(&mut self) {
        let mut next = Self::new(self.mode, std::mem::take(&mut self.styles), self.rules);
        next.ring_outs = self.ring_outs;
        next.wins = self.wins;
        next.round = self.round.saturating_add(1);
        next.seed = self.seed;
        *self = next;
    }
    pub fn tick(&mut self, input: &Input) -> Event {
        let key = |k| input.keys.iter().any(|v| v.1 == k);
        if key(Key::Back) {
            return Event::Leave;
        }
        if self.mode == Mode::Demo && key(Key::Start) {
            self.mode = Mode::Solo;
            self.paused = false;
            return Event::None;
        }
        if input.blurred {
            self.paused = true;
        } else if key(Key::Start) {
            if matches!(self.phase, Phase::Result(n) if n >= 45) && self.finished() {
                return Event::Continue;
            }
            if !matches!(self.phase, Phase::Result(_)) || self.paused {
                self.paused = !self.paused;
            }
            return Event::None;
        }
        if self.paused {
            if key(Key::Button(2)) {
                let ring_outs = self.ring_outs;
                *self = Self::new(self.mode, std::mem::take(&mut self.styles), self.rules);
                self.ring_outs = ring_outs;
            }
            return Event::None;
        }
        self.ticks = self.ticks.wrapping_add(1);
        if let Some(h) = &mut self.impact {
            h.age += 1;
            if h.age >= 15 {
                self.impact = None
            }
        }
        match self.phase {
            Phase::Ready(n) => {
                self.phase = if n <= 1 { Phase::Play } else { Phase::Ready(n - 1) };
                for p in &mut self.players {
                    p.frame += 1;
                }
                return if n == 1 { Event::Round } else { Event::None };
            }
            Phase::Result(n) => {
                for p in &mut self.players {
                    p.frame = p.frame.saturating_add(1);
                    p.health_trail = p.health_trail.saturating_sub(2).max(p.hp);
                }
                self.phase = Phase::Result(n.saturating_add(1));
                if n >= 145 {
                    if !self.finished() {
                        self.next_round()
                    } else if self.mode == Mode::Demo {
                        return Event::Leave;
                    }
                }
                return Event::None;
            }
            Phase::Play => {}
        }
        let axis = self.axis();
        let mut pads = [input.pads[0], input.pads[1]];
        if !self.rules.button_guard {
            for (i, pad) in pads.iter_mut().enumerate() {
                let p = self.players[1 - i];
                let threat = match p.action {
                    Action::Attack(kind) => p.frame <= self.styles[1 - i].attack(kind).startup + 7,
                    _ => false,
                };
                *pad = four_button(*pad, if i == 0 { LEFT } else { RIGHT }, threat);
            }
        }
        if self.mode == Mode::Demo {
            pads[0] = self.ai(0);
        }
        match self.mode {
            Mode::Practice => pads[1] = 0,
            Mode::Versus => {}
            _ => pads[1] = self.ai(1),
        }
        for (i, pad) in pads.into_iter().enumerate() {
            let press = pad & !self.previous[i];
            self.players[i].queue(pad, press, self.freeze > 0, if i == 0 { RIGHT } else { LEFT });
        }
        self.previous = pads;
        if self.freeze > 0 {
            self.freeze -= 1;
            return Event::None;
        }
        self.players[0].advance(pads[0], axis, 1., &self.styles[0]);
        self.players[1].advance(pads[1], -axis, -1., &self.styles[1]);
        self.space();
        let event = if self.ring_out() {
            Event::None
        } else {
            let event = self.contact();
            if event == Event::Guard {
                self.space();
            }
            event
        };
        if self.mode == Mode::Practice {
            self.quiet = self.quiet.saturating_add(1);
            if self.quiet > 120 {
                self.players[1].hp = self.rules.life[1];
                self.players[1].health_trail = self.rules.life[1];
            }
        } else {
            self.time = self.time.saturating_sub(1);
            if self.ring_out() || (self.rules.seconds > 0 && self.time == 0) || self.players.iter().any(|p| p.hp == 0) {
                self.phase = Phase::Result(0);
                for p in &mut self.players {
                    p.height = 0.;
                    p.flight = None;
                    if p.action != Action::Fall {
                        p.set(if p.hp == 0 { Action::Down } else { Action::Idle });
                    }
                }
                if let Some(i) = self.winner() {
                    self.wins[i] += 1;
                    return Event::Finish(i);
                }
            }
        }
        event
    }
}
