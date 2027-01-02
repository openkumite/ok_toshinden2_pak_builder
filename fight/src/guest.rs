//! A fighter of this game in a match with those of others, who are known here only by what a `View` says of them.
use crate::{
    Fighter, Launch,
    common::*,
    model::{AFTER, Place, Strike},
    moves::{Class, MEMORY, tapped},
};
use glam::{Mat4, Quat, Vec2, Vec3, Vec3Swizzles};
use ok_pak_common::{
    input::Pad,
    rig::Rig,
    versus::{Attack, Contact, Grab, Impulse, Level, Phase, Sweep, View, body_overlap},
};
use std::{collections::VecDeque, sync::Arc};

/// Points of this game that a match's 10000 stand for: a little more than its fighters have, as moves here meet more
/// often with all their blows.
pub const LIFE: i32 = 600;
/// What each next blow of a combo does, and what one does to who strikes themselves.
const SCALE: [f32; 10] = [1., 0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.25, 0.2];
const COUNTER: f32 = 1.2;
/// The most one special move takes, and a great one.
const MOST: [i32; 2] = [4000, 6000];
/// What a blow's flags mean: who is down cannot be hit, it goes through a guard, it does not push, it fells.
const PAST_STANDING: u32 = 0x1_0000;
const PAST_CROUCHING: u32 = 0x2_0000;
const NO_PUSH: u32 = 0x8000_0000;
const FELLS: u32 = 0x1000 | 0x2000 | 0x20_0000 | 0x40_0000 | 0x400_0000;
const STANDS: u32 = 0x200_0000;
/// Metres a tick lost each tick by who falls.
const PULL: f32 = 0.0055;
/// How long two buttons may be apart and count as pressed together, and how long after a contact a blow may go on into
/// another.
const TOGETHER: u32 = 3;
const CANCEL: u32 = 22;
/// Until when a throw can be broken.
const BREAK: u32 = 12;
/// From how far on the far blows are used, and within which one reaches to throw.
const FAR: f32 = 1.05;
const REACH: f32 = 1.25;
const BROAD: f32 = 2.;
/// Ticks in which one motion goes over into the next.
const FADE: u32 = 6;
/// How long nothing thrown hits after something did.
const REST: u32 = 10;

/// A sound's file and how loud it is.
pub type Call = (String, f32);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Stand,
    Crouch,
    /// 1 ahead, -1 back.
    Walk(i8),
    Dash(i8),
    /// Around the other.
    Side,
    Jump,
    Land,
    Strike,
    Hurt,
    Guard,
    Fall,
    Lie,
    Rise,
    Win,
}
use Act::*;

#[derive(Clone)]
struct Shot {
    kind: i32,
    at: Vec3,
    was: Vec3,
    way: Vec3,
    age: u32,
    spent: bool,
}
/// How one is drawn: which of the fighter's sprites, which of its eight pictures, how wide.
#[derive(Clone, Copy, Debug)]
pub struct Puff {
    pub sprite: usize,
    pub cell: u32,
    pub at: Vec3,
    pub size: f32,
}
/// Where a blow met somebody.
#[derive(Clone, Copy, Debug)]
pub struct Spark {
    pub at: Vec3,
    pub age: u32,
    pub blocked: bool,
    /// 0 to 2.
    pub weight: usize,
}

#[derive(Clone)]
struct Pair {
    tick: u32,
    had: i32,
    taken: i32,
    /// Where both motions are played from.
    from: Vec3,
    /// The other's motion, and from which tick it goes on: before it they stand.
    other: usize,
    since: u32,
    broken: bool,
    shown: Vec<Place>,
}

#[derive(Clone)]
pub struct Guest {
    data: Arc<Fighter>,
    health: i32,
    floor: f32,
    /// Over the floor.
    at: Vec3,
    face: Vec3,
    act: Act,
    clip: usize,
    frame: f32,
    pace: f32,
    /// The last frame whose sounds were heard.
    heard: i32,
    age: u32,
    /// The jump that goes on under a blow, and its frame.
    flight: Option<(usize, f32)>,
    /// Above where a motion of a move in the air begins or ends on the floor.
    base: Option<f32>,
    /// How high they are besides what a motion does, and how fast they rise.
    high: f32,
    speed: f32,
    push: Vec3,
    stun: u32,
    /// The slot of a plain blow.
    slot: Option<usize>,
    /// The blow of this motion that met somebody last, and how long ago.
    struck: Option<usize>,
    met: Option<u32>,
    /// What this motion took already.
    took: i32,
    aims: bool,
    dirs: VecDeque<u8>,
    held: u8,
    power: f32,
    combo: usize,
    chain: u32,
    shots: Vec<Shot>,
    quiet: u32,
    /// How long the hands are still out for a throw.
    wants: Option<u32>,
    pair: Option<Pair>,
    /// Where the other is.
    foe: Vec3,
    /// The nodes now and a tick ago in the world, and as they were about their place when the last motion ended.
    shown: Vec<Place>,
    previous: Vec<Place>,
    from: Vec<Place>,
    fade: u32,
    /// How far the head is turned to the other, to the side and up.
    gaze: Vec2,
    spark: Option<Spark>,
    calls: Vec<Call>,
    mind: Option<Mind>,
}

/// Plays by itself.
#[derive(Clone, Copy)]
struct Mind {
    seed: u32,
    /// Holds this direction for so long.
    dir: u8,
    ticks: u32,
}
impl Mind {
    fn chance(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1 << 24) as f32
    }
    fn of(&mut self, n: usize) -> usize {
        ((self.chance() * n as f32) as usize).min(n.saturating_sub(1))
    }
}

#[derive(Clone, Copy)]
enum Out {
    Limb(usize),
    Shot(usize),
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0., v.z)
}
/// Balls along a weapon or a limb, with those between them: some stand more than a metre apart.
fn chain(balls: Vec<Sweep>) -> Vec<Sweep> {
    let mut all = vec![];
    for (k, b) in balls.iter().enumerate() {
        if let Some(a) = k.checked_sub(1).map(|k| balls[k]) {
            let far = a.to.distance(b.to);
            let n = if far < 2. { (far / a.radius.min(b.radius).max(0.05) / 1.5) as u32 } else { 0 };
            all.extend((1..=n).map(|i| {
                let t = i as f32 / (n + 1) as f32;
                Sweep {
                    from: a.from.lerp(b.from, t),
                    to: a.to.lerp(b.to, t),
                    radius: a.radius + (b.radius - a.radius) * t,
                }
            }));
        }
        all.push(*b);
    }
    all
}
fn turn(face: Vec3) -> Quat {
    Quat::from_rotation_y(face.x.atan2(face.z))
}

impl Guest {
    pub fn load(data: Arc<Fighter>) -> Self {
        let mut guest = Self {
            data,
            health: 10000,
            floor: 0.,
            at: Vec3::ZERO,
            face: Vec3::X,
            act: Stand,
            clip: STAND,
            frame: 0.,
            pace: 1.,
            heard: -1,
            age: 0,
            flight: None,
            base: None,
            high: 0.,
            speed: 0.,
            push: Vec3::ZERO,
            stun: 0,
            slot: None,
            struck: None,
            met: None,
            took: 0,
            aims: false,
            dirs: VecDeque::new(),
            held: 0,
            power: 0.,
            combo: 0,
            chain: 0,
            shots: vec![],
            quiet: 0,
            wants: None,
            pair: None,
            foe: Vec3::X,
            shown: vec![],
            previous: vec![],
            from: vec![],
            fade: 0,
            gaze: Vec2::ZERO,
            spark: None,
            calls: vec![],
            mind: None,
        };
        guest.reset(Vec3::ZERO, Vec3::X);
        guest
    }
    pub fn fighter(&self) -> &Fighter {
        &self.data
    }
    pub fn rig(&self) -> Rig {
        self.data.body.rig()
    }
    pub fn position(&self) -> Vec3 {
        self.at + Vec3::Y * self.floor
    }
    pub fn motion(&self) -> String {
        format!("toshinden2_{}", self.clip)
    }
    pub fn checksum(&self) -> u64 {
        let mut all = 0xcbf2_9ce4_8422_2325_u64;
        let places = [self.at.x, self.at.y, self.at.z, self.face.x, self.face.z, self.power, self.frame, self.speed];
        let numbers = [self.health as u32, self.clip as u32, self.stun, self.shots.len() as u32];
        for n in places.map(f32::to_bits).into_iter().chain(numbers).chain(self.mind.map(|m| m.seed)) {
            all = (all ^ u64::from(n)).wrapping_mul(0x100_0000_01b3);
        }
        all
    }
    pub fn set_cpu(&mut self, on: bool) {
        if on && self.mind.is_none() {
            // two of them in one match do not think alike
            let seed = 9029 ^ (self.at.x * 1000.) as i32 as u32;
            self.mind = Some(Mind { seed, dir: 5, ticks: 30 });
        } else if !on {
            self.mind = None;
        }
    }
    fn neutral(&self) -> bool {
        matches!(self.act, Stand | Crouch | Walk(_))
    }
    /// Of 10000.
    pub fn health(&self) -> i32 {
        self.health
    }
    /// On the floor after a fall.
    pub fn lies(&self) -> bool {
        self.health == 0 || self.act == Lie
    }
    /// How full the gauge for the great moves is, to 1.
    pub fn power(&self) -> f32 {
        self.power
    }
    /// They stand and may do as they please.
    pub fn free(&self) -> bool {
        self.health > 0 && self.neutral()
    }
    fn air(&self) -> bool {
        self.at.y > 0.03 || self.speed > 0.
    }
    pub fn shift(&mut self, d: Vec3) {
        self.at += flat(d);
        self.floor += d.y;
        self.foe += d;
        self.shots.iter_mut().for_each(|s| (s.at, s.was) = (s.at + d, s.was + d));
        self.spark.iter_mut().for_each(|s| s.at += d);
        self.shown.iter_mut().chain(&mut self.previous).for_each(|p| p.0 += d);
        if let Some(pair) = &mut self.pair {
            pair.from += flat(d);
            pair.shown.iter_mut().for_each(|p| p.0 += d);
        }
    }
    pub fn set_floor(&mut self, y: f32) {
        self.shift(Vec3::Y * (y - self.floor));
    }

    fn has(&self, clip: usize) -> bool {
        self.data.model.clips.contains_key(&clip)
    }
    fn frames(&self, clip: usize) -> usize {
        self.data.model.clips.get(&clip).map_or(1, |c| c.frames)
    }
    fn round(&self) -> Option<usize> {
        self.data.model.clips.get(&self.clip)?.round
    }
    fn strikes(&self) -> &[Strike] {
        self.data.model.clips.get(&self.clip).map_or(&[], |c| &c.strikes)
    }
    /// Which blow this one is a part of.
    fn blow(&self, mut k: usize) -> usize {
        while k > 0 && self.strikes()[k].same {
            k -= 1;
        }
        k
    }
    /// The nodes of a motion about the place they stand at, and what the motion does to that.
    fn nodes(&self, clip: usize, frame: f32) -> (Vec<Place>, Vec3) {
        let (model, body) = (&self.data.model, &self.data.body);
        let Some(c) = model.clips.get(&clip) else { return (model.places(None), Vec3::ZERO) };
        let mut pose = body.pose(model, c, frame, c.round.is_some());
        // (who stands sways about one place)
        let still = matches!(clip, STAND | CROUCH) || GUARD.contains(&clip);
        let path = body.path(&if still { body.pose(model, c, 0., false) } else { pose.clone() });
        pose.iter_mut().for_each(|p| p.0 -= path);
        (pose, path)
    }
    /// About where they are now.
    fn about(&self) -> Vec<Place> {
        let (at, back) = (self.position(), turn(self.face).inverse());
        self.shown.iter().map(|p| (back * (p.0 - at), back * p.1, p.2)).collect()
    }
    fn start(&mut self, act: Act, clip: usize) {
        self.from = self.about();
        self.fade = FADE;
        (self.act, self.clip, self.frame, self.pace, self.heard, self.age) = (act, clip, 0., 1., -1, 0);
        (self.base, self.took, self.aims) = (None, 0, false);
        (self.slot, self.struck, self.met, self.wants) = (None, None, None, None);
    }
    /// Unless they do it already.
    fn stay(&mut self, act: Act, clip: usize) {
        if self.act != act || self.clip != clip {
            self.start(act, clip);
        }
    }
    pub fn pose(&mut self, at: Vec3, forward: Vec3) {
        self.start(Stand, STAND);
        self.floor = at.y;
        self.at = flat(at);
        self.face = flat(forward).normalize_or(Vec3::X);
        self.foe = at + self.face * 2.;
        (self.flight, self.high, self.speed, self.push, self.stun) = (None, 0., 0., Vec3::ZERO, 0);
        (self.combo, self.chain, self.pair, self.spark, self.fade) = (0, 0, None, None, 0);
        self.gaze = Vec2::ZERO;
        self.shots.clear();
        self.dirs.clear();
        self.calls.clear();
        self.settle(None);
        self.previous.clone_from(&self.shown);
    }
    /// How long it takes, in ticks.
    pub fn win(&mut self, at: Vec3, forward: Vec3) -> u32 {
        // (one of four, by how it went)
        let which = WIN + (self.health / 7 % 4) as usize;
        self.pose(at, forward);
        self.start(Win, if self.has(which) { which } else { WIN });
        self.fade = 0;
        self.settle(None);
        (self.frames(self.clip) as u32 * 2).max(180)
    }
    pub fn reset(&mut self, at: Vec3, other: Vec3) {
        (self.health, self.power) = (10000, 0.);
        self.pose(at, other - at);
    }

    /// Takes the picture of this tick. `foe`: the other's head.
    fn settle(&mut self, foe: Option<Vec3>) {
        let data = Arc::clone(&self.data);
        if let Some(mut pair) = self.pair.take() {
            // both motions are from one place
            let way = turn(self.face);
            let set = |mut pose: Vec<Place>| {
                let from = pair.from + Vec3::Y * self.floor;
                pose.iter_mut().for_each(|p| (p.0, p.1) = (from + way * p.0, way * p.1));
                pose
            };
            let raw = |clip: usize, frame: f32| {
                let c = data.model.clips.get(&clip);
                c.map_or_else(|| data.model.places(None), |c| data.body.pose(&data.model, c, frame, true))
            };
            self.shown = set(raw(self.clip, self.frame));
            pair.shown = if pair.other < THROWN || pair.broken {
                // before them, and face to face
                let (clip, frame) = if pair.tick < pair.since || pair.broken {
                    (STAND, pair.tick as f32 / 2.)
                } else {
                    (pair.other, (pair.tick - pair.since) as f32 / 2.)
                };
                let about = Quat::from_rotation_y(std::f32::consts::PI);
                let mut pose = raw(clip, frame);
                pose.iter_mut().for_each(|p| (p.0, p.1) = (Vec3::Z * 0.85 + about * p.0, about * p.1));
                set(pose)
            } else {
                set(raw(pair.other, pair.tick as f32 / 2.))
            };
            self.pair = Some(pair);
            return;
        }
        let (mut now, _) = self.nodes(self.clip, self.frame);
        if self.fade > 0 && self.from.len() == now.len() {
            let t = 1. - self.fade as f32 / (FADE + 1) as f32;
            for (n, was) in now.iter_mut().zip(&self.from) {
                (n.0, n.1) = (was.0.lerp(n.0, t), was.1.slerp(n.1, t));
            }
        }
        let (at, way) = (self.position(), turn(self.face));
        now.iter_mut().for_each(|p| (p.0, p.1) = (at + way * p.0, way * p.1));
        let head = data.body.head(&now);
        let face = self.face.xz();
        let wish = foe.filter(|_| self.neutral()).map_or(Vec2::ZERO, |foe| {
            let way = foe - head;
            let side = -face.perp_dot(way.xz()).atan2(way.xz().dot(face));
            Vec2::new(side.clamp(-0.7, 0.7), way.y.atan2(way.xz().length().max(0.3)).clamp(-0.45, 0.45))
        });
        self.gaze += (wish - self.gaze) * 0.15;
        let across = self.face.cross(Vec3::Y);
        data.body.gaze(&mut now, Quat::from_rotation_y(self.gaze.x) * Quat::from_axis_angle(across, self.gaze.y));
        self.shown = now;
    }
    pub fn matrices(&self) -> Vec<Mat4> {
        self.data.body.joints(&self.shown)
    }
    pub fn partner_pose(&self) -> Vec<Mat4> {
        self.data.body.joints(self.pair.as_ref().map_or(&self.shown, |p| &p.shown))
    }
    pub fn puffs(&self) -> impl Iterator<Item = Puff> + '_ {
        self.shots.iter().filter_map(|s| {
            let l = self.data.launch(s.kind)?;
            let frame = s.age / 2;
            (l.flies() || frame < 8).then_some(Puff { sprite: l.sprite, cell: frame % 8, at: s.at, size: l.size })
        })
    }
    pub fn spark(&self) -> Option<Spark> {
        self.spark
    }
    /// How long ago they began one of their greatest moves, for a moment.
    pub fn flash(&self) -> Option<u32> {
        let great = self.act == Strike && self.age < 24;
        let m = self.data.book.is_special(self.clip).filter(|_| great)?;
        (m.class != Class::Special).then_some(self.age)
    }
    /// Of the body.
    pub fn middle(&self) -> Vec3 {
        self.data.body.hips(&self.shown) + Vec3::Y * 0.25
    }

    /// Makes no sound, for whoever does not step now.
    pub fn hush(&mut self) {
        self.calls.clear();
    }
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }
    fn hear(&mut self, common: usize, volume: f32) {
        self.calls.push((format!("sounds/comse/{common:03}.wav"), volume));
    }
    /// One of their own sounds, if there is such a one.
    fn say(&mut self, id: i32) {
        let win = usize::from((WIN..WIN + 4).contains(&self.clip));
        if let Some(file) = self.data.noises[win].get(&id) {
            self.calls.push((file.clone(), 0.75));
        }
    }

    pub fn step(&mut self, pad: Pad, other: &View, axis: Vec3, phase: Phase) {
        self.previous.clone_from(&self.shown);
        self.calls.clear();
        self.pair = None;
        self.foe = other.position;
        self.chain = self.chain.saturating_sub(1);
        if self.chain == 0 {
            self.combo = 0;
        }
        self.quiet = self.quiet.saturating_sub(1);
        self.spark = self.spark.map(|s| Spark { age: s.age + 1, ..s }).filter(|s| s.age < 16);
        let to = flat(other.position - self.at).normalize_or(self.face);
        if self.neutral() {
            self.face = to;
        }
        let fights = phase == Phase::Fight && self.health > 0;
        let right = flat(axis).dot(to) >= 0.;
        let ahead =
            i8::from(if right { pad.right } else { pad.left }) - i8::from(if right { pad.left } else { pad.right });
        let up = i8::from(pad.up) - i8::from(pad.down);
        let (mut dir, mut held) = ((5 + ahead + 3 * up) as u8, pad.buttons & 15);
        if !fights {
            (dir, held) = (5, 0);
        }
        if fights && self.mind.is_some() {
            (dir, held) = (self.think(other), 0);
        }
        let press = held & !std::mem::replace(&mut self.held, held);
        self.dirs.push_front(dir);
        self.dirs.truncate(MEMORY);

        let data = Arc::clone(&self.data);
        self.shots.retain_mut(|s| {
            s.was = s.at;
            s.at += s.way;
            s.age += 1;
            s.at.y > self.floor - 0.2
                && data.launch(s.kind).is_some_and(|l| s.age < 2 * if l.flies() { l.ticks } else { 8 })
        });
        self.met = self.met.map(|t| t + 1);
        self.wants = self.wants.and_then(|left| left.checked_sub(1));

        if fights && press != 0 {
            self.pressed(press, dir, other);
        }
        self.act(dir, other);
        self.go_on();
        self.settle(Some(other.head.unwrap_or(other.position + Vec3::Y * 1.5)));
    }

    /// Buttons went down.
    fn pressed(&mut self, press: u8, dir: u8, other: &View) {
        const HANDS: u8 = 3;
        // both hands take hold
        let fresh = self.act == Strike && self.age <= TOGETHER && self.slot.is_some_and(|s| s < 16 && s / 2 % 4 < 2);
        if (self.neutral() && press & HANDS == HANDS) || (fresh && press & HANDS != 0) {
            self.reach();
            return;
        }
        let button = press.trailing_zeros() as usize;
        let (kick, strong) = (button > 1, button % 2 == 1);
        // from a blow that met somebody on into another or a move, and from a move into a great one
        let special = self.data.book.is_special(self.clip).filter(|_| self.act == Strike).map(|m| m.class);
        let onward = self.act == Strike && self.met.is_some_and(|t| t < CANCEL);
        let ready = self.neutral() || matches!(self.act, Dash(_) | Jump) || self.act == Land && self.age > 3;
        let told = self.data.book.told(&self.dirs, kick, strong, self.power >= 1., self.health, self.flight.is_some());
        if let Some(clip) = told.filter(|_| ready || onward) {
            let class = self.data.book.is_special(clip).map_or(Class::Special, |m| m.class);
            if special.is_none() || special == Some(Class::Special) && class != Class::Special {
                self.dirs.clear();
                self.strike(clip, None);
                return;
            }
        }
        let far = usize::from(flat(other.position - self.at).length() > FAR);
        let slot = match self.act {
            Dash(1) => 24 + button,
            Jump => 16 + 2 * button + usize::from(self.clip != JUMP),
            _ if other.down && self.neutral() => 36 + usize::from(kick),
            // (each blow once in a string)
            _ if ready || onward && special.is_none() && self.slot.is_some_and(|s| s / 2 % 4 != button) => {
                2 * button + far + if dir < 4 { 8 } else { 0 }
            }
            _ => return,
        };
        if self.flight.is_some() != (16..24).contains(&slot) {
            return;
        }
        if let Some(clip) = self.data.book.blow(slot) {
            self.strike(clip, Some(slot));
        }
    }
    /// Steps aside, to the left or to the right of where they look.
    pub fn sidestep(&mut self, left: bool) {
        let clip = SIDE[usize::from(left)];
        if self.free() && self.wants.is_none() && self.has(clip) {
            self.start(Side, clip);
        }
    }
    /// A blow has them, or they are in the air: nothing holds them on the ground they stand on.
    pub fn loose(&self) -> bool {
        self.health == 0 || self.air() || matches!(self.act, Hurt | Fall | Lie)
    }
    fn strike(&mut self, clip: usize, slot: Option<usize>) {
        if self.act == Jump {
            self.flight = Some((self.clip, self.frame));
        }
        self.start(Strike, clip);
        self.slot = slot;
        if self.data.book.is_special(clip).is_some_and(|m| m.air) {
            // (its motion takes them down by itself, from as high as they are)
            self.base = Some(self.at.y - self.nodes(clip, 0.).1.y);
            self.flight = None;
        }
        if self.data.book.is_special(clip).is_some_and(|m| m.class == Class::Super) {
            self.power = 0.;
        }
        if self.flash().is_some() {
            self.hear(13, 0.5);
        }
    }
    /// Puts out the hands for a throw.
    fn reach(&mut self) {
        self.start(Stand, STAND);
        self.wants = Some(6);
    }

    fn act(&mut self, dir: u8, other: &View) {
        self.age += 1;
        let ahead = i8::from(matches!(dir, 3 | 6 | 9)) - i8::from(matches!(dir, 1 | 4 | 7));
        let ended = self.frame >= (self.frames(self.clip) - 1) as f32;
        match self.act {
            Stand | Crouch | Walk(_) => {
                let danger =
                    (other.attacking || other.windup.is_some()) && flat(other.position - self.at).length() < 2.6;
                if self.wants == Some(0) {
                    // nobody was there
                    if let Some(clip) = self.data.book.blow(38).filter(|c| *c < 192).or(self.data.book.blow(2)) {
                        self.strike(clip, Some(2));
                    }
                } else if dir > 6 {
                    self.start(Jump, JUMP + usize::from(ahead == 1) + 2 * usize::from(ahead == -1));
                    self.flight = Some((self.clip, 0.));
                } else if tapped(&self.dirs, 6) && self.has(DASH) {
                    self.start(Dash(1), DASH);
                } else if tapped(&self.dirs, 4) && self.has(DASH_BACK) {
                    self.start(Dash(-1), DASH_BACK);
                } else if danger && ahead == -1 {
                    let low = dir < 4;
                    self.stay(if low { Crouch } else { Stand }, GUARD[usize::from(low)]);
                } else if dir < 4 {
                    self.stay(Crouch, CROUCH);
                } else if ahead != 0 {
                    let clip = if ahead > 0 { AHEAD } else { BACK };
                    self.stay(Walk(ahead), clip);
                    if ended && self.round().is_none() && self.clip == clip && self.frame > 0. {
                        // (Gaia's way back does not go round by itself)
                        self.start(Walk(ahead), clip);
                    }
                } else {
                    self.stay(Stand, STAND);
                }
            }
            Dash(way) => {
                // (Uranus's is a single leap)
                let on = way > 0 && ahead > 0 && self.age < 120 && !(ended && self.round().is_none());
                if dir > 6 {
                    self.start(Jump, JUMP + if way > 0 { 1 } else { 2 });
                    self.flight = Some((self.clip, 0.));
                } else if (way > 0 && !on && self.age > 10) || (way < 0 && ended) {
                    self.start(Stand, STAND);
                }
            }
            Side => {
                // (always around the other)
                let to = flat(self.foe - self.at).normalize_or(self.face);
                let off = -self.face.xz().perp_dot(to.xz()).atan2(self.face.dot(to));
                self.face = Quat::from_rotation_y(off.clamp(-0.12, 0.12)) * self.face;
                if ended {
                    self.start(Stand, STAND);
                }
            }
            Jump => {
                if ended {
                    self.land();
                }
            }
            Land => {
                if ended || self.age > 6 && dir != 5 {
                    self.start(Stand, STAND);
                }
            }
            Strike if ended => match self.flight {
                Some((clip, frame)) => {
                    let (struck, met) = (self.struck, self.met);
                    self.start(Jump, clip);
                    (self.frame, self.heard, self.struck, self.met) = (frame, frame as i32, struck, met);
                }
                None if self.at.y > 0.05 => {
                    // falls on, as from a jump
                    let last = self.frames(JUMP) - 1;
                    let low = |f: &usize| self.nodes(JUMP, *f as f32).1.y <= self.at.y;
                    let frame = (last / 2..last).find(low).unwrap_or(last) as f32;
                    self.start(Jump, JUMP);
                    (self.frame, self.heard, self.flight) = (frame, frame as i32, Some((JUMP, frame)));
                }
                None if self.slot.is_some_and(|s| (8..16).contains(&s)) && dir < 4 => self.start(Crouch, CROUCH),
                None => self.start(Stand, STAND),
            },
            Strike => {
                // who went aside first turns to the other for the blow
                let first = self.strikes().first().map_or(0., |s| s.from as f32);
                let to = flat(self.foe - self.at).normalize_or(self.face);
                let off = -self.face.xz().perp_dot(to.xz()).atan2(self.face.dot(to));
                self.aims |= off.abs() > 0.35 && self.slot.is_none() && (first - 7. ..first).contains(&self.frame);
                self.aims &= off.abs() > 0.03 && self.met.is_none();
                if self.aims {
                    self.face = Quat::from_rotation_y(off.clamp(-0.12, 0.12)) * self.face;
                }
            }
            Hurt | Guard => {
                self.stun = self.stun.saturating_sub(1);
                if self.stun == 0 {
                    let low = self.view().crouch;
                    self.start(if low { Crouch } else { Stand }, if low { CROUCH } else { STAND });
                }
            }
            Fall => {
                if ended || self.round().is_some_and(|r| self.frame >= r as f32) && self.high <= 0. {
                    self.act = Lie;
                    self.age = 0;
                }
            }
            Lie => {
                if self.health > 0 && self.age > 18 {
                    let about = &self.shown;
                    let side = usize::from(self.data.body.upwards(about));
                    let way = match ahead {
                        -1 => 1,
                        1 => 2,
                        _ => 0,
                    };
                    let clip = Some(RISE[side][way]).filter(|c| self.has(*c)).unwrap_or(RISE[side][0]);
                    self.start(Rise, clip);
                    // (these begin upright and drop to where they lie)
                    (self.frame, self.heard, self.fade) = (6., 6, FADE);
                }
            }
            Rise => {
                if ended {
                    self.start(Stand, STAND);
                }
            }
            Win => {}
        }
    }
    fn land(&mut self) {
        self.flight = None;
        self.at.y = 0.;
        self.start(Land, LAND);
    }

    /// Time goes by: the motion goes on and takes them with it.
    fn go_on(&mut self) {
        let way = turn(self.face);
        self.fade = self.fade.saturating_sub(1);
        self.push *= 0.86;
        self.at += self.push;
        // (a jump's own path under a blow in the air)
        let mut up = 0.;
        if let Some((clip, frame)) = &mut self.flight {
            let (clip, was) = (*clip, *frame);
            if self.act == Strike {
                *frame += 0.5;
                let next = *frame;
                let (a, b) = (self.nodes(clip, was).1, self.nodes(clip, next).1);
                self.at += way * flat(b - a);
                up = b.y;
                if next >= (self.frames(clip) - 1) as f32 {
                    self.land();
                    return;
                }
            }
        }
        let was = self.nodes(self.clip, self.frame).1;
        let last = (self.frames(self.clip) - 1) as f32;
        let mut frame = self.frame + 0.5 * self.pace;
        if frame > last {
            frame = match self.round().filter(|_| self.act != Strike) {
                Some(r) => r as f32 + (frame - last - 1.).max(0.),
                None => last,
            };
        }
        let now = self.nodes(self.clip, frame).1;
        if frame >= self.frame {
            self.at += way * flat(now - was);
        }
        self.frame = frame;
        if self.high > 0. || self.speed > 0. {
            self.high += self.speed;
            self.speed -= PULL;
            if self.high <= 0. {
                (self.high, self.speed) = (0., 0.);
            }
        }
        self.at.y = (now.y + up + self.high + self.base.unwrap_or(0.)).max(0.);
        if self.base.is_some() && self.at.y == 0. && now.y > 0.05 {
            // the floor comes before the motion's own end
            self.base = None;
            self.land();
            return;
        }
        self.happens();
    }
    /// What the motion's frames since the last tick have in them.
    fn happens(&mut self) {
        let (was, now) = (self.heard, self.frame as i32);
        if now <= was {
            return;
        }
        self.heard = now;
        let data = Arc::clone(&self.data);
        let Some(clip) = data.model.clips.get(&self.clip) else { return };
        let due = |f: usize| (was + 1..=now).contains(&(f as i32));
        // (a fall is heard once, by who fell, and not each time a corpse is struck)
        clip.sounds.iter().filter(|s| due(s.0)).for_each(|s| self.say(s.1));
        for (_, bone, kind) in clip.shots.iter().filter(|s| due(s.0)) {
            let Some(l) = data.launch(*kind) else { continue };
            let bone = data.model.names.get(&format!("bone_{bone:02}")).copied().unwrap_or(data.body.root);
            let way = turn(self.face);
            // (where the bone is in this frame of the motion)
            let on = self.position() + way * self.nodes(self.clip, now as f32).0[bone].0;
            let at = on + way * Vec3::from(l.at);
            let aim = way * Quat::from_rotation_y(l.turn * std::f32::consts::TAU / 4096.);
            let go = (aim * Vec3::Z * l.speed + Vec3::Y * l.rise) / 2.;
            self.shots.push(Shot { kind: *kind, at, was: at, way: go, age: 0, spent: false });
        }
        // (as many as anybody can see)
        let over = self.shots.len().saturating_sub(64);
        self.shots.drain(..over);
    }

    fn balls(&self, list: &[(String, f32)], from: &[Place]) -> Vec<Sweep> {
        let node = |n: &str| self.data.model.names.get(n).copied();
        let ball = |b: &(String, f32)| {
            let n = node(&b.0)?;
            Some(Sweep { from: from.get(n)?.0, to: self.shown.get(n)?.0, radius: b.1 })
        };
        list.iter().filter_map(ball).collect()
    }
    /// What others bump into: the trunk and the thighs.
    pub fn body(&self) -> Vec<Sweep> {
        let solid = ["part_00", "part_02", "part_03", "part_04", "part_05", "part_08"];
        let list = self.data.model.spheres.body.iter();
        let list: Vec<_> = list.filter(|b| solid.contains(&b.0.as_str())).map(|b| (b.0.clone(), b.1 * 1.2)).collect();
        self.balls(&list, &self.shown)
    }
    fn hurt(&self) -> Vec<Sweep> {
        let s = &self.data.model.spheres;
        let mut all = self.balls(&s.upper, &self.previous);
        all.extend(self.balls(&s.lower, &self.previous));
        // (the disc's are thinner than the bodies they are in)
        all.iter_mut().for_each(|b| b.radius *= 1.25);
        all
    }

    /// The blow that is out, and where: of several the one that is nearest to the other.
    fn out(&self) -> Option<(Out, Vec<Sweep>)> {
        let strikes = if self.act == Strike { self.strikes() } else { &[] };
        let on = self.frame as usize;
        let limbs = strikes.iter().enumerate().filter(|(k, s)| {
            (s.from..s.to.max(s.from + 1)).contains(&on) && self.struck.is_none_or(|was| self.blow(*k) > was)
        });
        let limbs = limbs.map(|(k, s)| {
            let list: Vec<_> =
                s.spheres.iter().filter_map(|n| self.data.model.spheres.attack.get(*n).cloned()).collect();
            (Out::Limb(k), chain(self.balls(&list, &self.previous)))
        });
        let shots = self.shots.iter().enumerate().filter(|(_, s)| !s.spent && self.quiet == 0);
        let shots = shots.filter_map(|(k, s)| {
            let l = self.data.launch(s.kind).filter(|l| l.hurts() && s.age <= 2 * l.ticks)?;
            Some((Out::Shot(k), vec![Sweep { from: s.was, to: s.at, radius: l.radius.max(0.1) }]))
        });
        let gap = |o: &[Sweep]| o.iter().map(|s| s.to.xz().distance(self.foe.xz()) - s.radius).fold(f32::MAX, f32::min);
        limbs.chain(shots).filter(|o| !o.1.is_empty()).min_by(|a, b| gap(&a.1).total_cmp(&gap(&b.1)))
    }
    /// When the next blow of this motion after this one comes, in ticks.
    fn next(&self, k: usize) -> Option<u32> {
        let from = (k + 1..self.strikes().len()).find(|n| !self.strikes()[*n].same)?;
        Some(((self.strikes()[from].from as f32 - self.frame).max(0.) * 2.) as u32)
    }
    fn attack(&self, out: Out, volumes: Vec<Sweep>) -> Option<Attack> {
        let (damage, flags, guard, more) = match out {
            Out::Limb(k) => {
                let s = &self.strikes()[k];
                let guard = 3 - u8::from(s.flags & PAST_STANDING != 0) - 2 * u8::from(s.flags & PAST_CROUCHING != 0);
                (s.damage, s.flags, guard, self.next(k))
            }
            Out::Shot(k) => {
                let l = self.data.launch(self.shots.get(k)?.kind)?;
                (l.damage, if l.effect == 1 { FELLS } else { STANDS }, l.guard, None)
            }
        };
        let falls = more.is_none() && (flags & FELLS != 0 || damage >= 61 && flags & STANDS == 0 || damage >= 100);
        let class = self.data.book.is_special(self.clip).map(|m| m.class);
        let left = class.map_or(10000, |c| MOST[usize::from(c != Class::Special)] - self.took);
        let hurt =
            |k: f32| ((damage as f32 * 10000. / LIFE as f32 * SCALE[self.combo.min(9)] * k) as i32).min(left).max(20);
        let weight = usize::from(damage >= 50) + usize::from(damage >= 80);
        // (one of many holds until the next)
        let stun = [20, 26, 30][weight].max(more.map_or(0, |m| (m + 8).min(60)));
        let slide = |k: f32| {
            let travel = if flags & NO_PUSH != 0 { 0. } else { [0.25, 0.4, 0.6][weight] * k };
            Impulse { speed: travel / 6., travel: if more.is_some() { travel * 0.25 } else { travel } }
        };
        let middle = volumes.iter().map(|v| v.to.y).sum::<f32>() / volumes.len().max(1) as f32 - self.floor;
        Some(Attack {
            name: format!("toshinden2_{}", self.clip),
            level: match guard {
                _ if self.slot.is_some_and(|s| matches!(s, 36 | 37)) => Level::Ground,
                1 => Level::Mid,
                2 => Level::Low,
                _ => Level::SpecialLow,
            },
            damage: hurt(1.),
            native_damage: damage,
            impulses: Some([slide(1.), slide(1.2), slide(0.8)]),
            turn: None,
            limb: u32::from(middle > 1.1),
            kick: self.slot.map(|s| s / 2 % 4 > 1),
            stun,
            knockdown: falls,
            counter_knockdown: falls,
            rise: falls.then_some(if middle < 0.4 { 0. } else { 0.5 }),
            counter_stun: stun + 4,
            guard_stun: [14, 17, 21][weight],
            counter_damage: hurt(COUNTER),
            unblockable: guard == 0,
            volumes,
        })
    }

    pub fn view(&self) -> View {
        let next = self.strikes().iter().position(|s| self.act == Strike && s.from as f32 > self.frame);
        let next = next.and_then(|k| {
            let list: Vec<_> = self.strikes()[k]
                .spheres
                .iter()
                .filter_map(|n| self.data.model.spheres.attack.get(*n).cloned())
                .collect();
            let mut attack = self.attack(Out::Limb(k), self.balls(&list, &self.shown))?;
            attack.volumes.clear();
            Some((attack, ((self.strikes()[k].from as f32 - self.frame) * 2.).ceil() as u32))
        });
        let back = self.dirs.front().is_some_and(|d| matches!(d, 1 | 4));
        let low = match self.act {
            Crouch => true,
            Guard => self.clip == GUARDED[1],
            Hurt => (HURT_LOW..HURT_LOW + 24).contains(&self.clip),
            Strike => self.slot.is_some_and(|s| (8..16).contains(&s)),
            _ => false,
        };
        View {
            position: self.position(),
            forward: self.face,
            health: self.health,
            crouch: low,
            guard: self.act == Guard || self.neutral() && back,
            down: self.health == 0 || self.act == Lie,
            air: self.air() || self.act == Fall,
            attacking: self.act == Strike,
            invulnerable: matches!(self.act, Win | Rise),
            head: Some(self.data.body.head(&self.shown)),
            hurt: self.hurt(),
            attack: self.out().and_then(|(o, volumes)| self.attack(o, volumes)),
            windup: next,
        }
    }

    pub fn connected(&mut self, c: &Contact) {
        let Some((out, _)) = self.out() else { return };
        match out {
            Out::Limb(k) => {
                self.struck = Some(self.blow(k));
                self.met = Some(0);
                // some moves go on in another way now
                if let Some(from) = self.data.follows.get(&self.clip).copied().filter(|_| !c.blocked) {
                    if self.frame > from as f32 {
                        self.from = self.about();
                        self.fade = FADE;
                        self.frame = from as f32;
                        self.heard = from as i32;
                    }
                    self.clip += AFTER;
                }
            }
            Out::Shot(k) => {
                self.quiet = REST;
                let flies = self.data.launch(self.shots[k].kind).is_some_and(Launch::flies);
                self.shots[k].spent = true;
                if flies {
                    self.shots.remove(k);
                }
                self.met = self.met.or(Some(0));
            }
        }
        let weight = usize::from(c.attack.native_damage >= 50) + usize::from(c.attack.native_damage >= 80);
        self.spark = Some(Spark { at: c.point, age: 0, blocked: c.blocked, weight });
        self.hear(if c.blocked { 11 } else { 7 }, if c.blocked { 0.7 } else { 0.55 + 0.1 * weight as f32 });
        if !c.blocked {
            self.took += c.attack.damage;
            // (the small ones only hold for the great one to come)
            self.combo += usize::from(c.attack.native_damage >= 20);
            self.chain = c.attack.stun + 12;
        }
        self.power = (self.power + if c.blocked { 0.03 } else { 0.08 }).min(1.);
    }

    pub fn hit(&mut self, c: &Contact, source: &View) {
        let way = flat(self.at - source.position).normalize_or(-self.face);
        if !c.blocked {
            self.health = (self.health - c.attack.damage).max(0);
            self.power = (self.power + c.attack.damage.max(0) as f32 / 6000.).min(1.);
        }
        if self.act == Lie {
            let clip = LYING_HURT + usize::from(!self.data.body.upwards(&self.shown));
            if self.has(clip) {
                self.start(Lie, clip);
            }
            return;
        }
        let which = if c.blocked { 2 } else { usize::from(c.counter) };
        let travel = c.attack.impulses.map_or(0.25, |i| i[which].travel).clamp(0., 2.5);
        let stun = if c.blocked { c.attack.guard_stun } else { c.attack.stun };
        let low = self.view().crouch;
        let aloft = self.air() || self.act == Fall;
        let behind = self.face.dot(way) > 0.;
        self.face = if behind { way } else { -way };
        let high = self.at.y;
        self.flight = None;
        if c.blocked {
            self.start(Guard, GUARDED[usize::from(low)]);
            self.stun = stun.clamp(3, 75);
            self.push = way * travel * 0.14 / 0.86;
            return;
        }
        // to the head, or to the body
        let part = if c.attack.level == Level::High || c.point.y - self.floor > 1.25 { 0 } else { 4 };
        let from = part + usize::from(behind);
        if c.attack.knockdown || c.counter && c.attack.counter_knockdown || self.health == 0 || aloft {
            let rise = c.attack.rise.unwrap_or(0.35).clamp(0., 1.2);
            let clip = match () {
                _ if aloft || rise > 0.7 => HURT_ALOFT + usize::from(behind),
                _ if rise < 0.1 && self.health > 0 => TRIP,
                _ => FELLED + from + if low { HURT_LOW - HURT } else { 0 },
            };
            self.start(Fall, clip);
            self.high = if aloft { high } else { 0. };
            self.speed = if aloft || rise > 0.7 { (2. * PULL * rise.max(0.2) * 0.9).sqrt() } else { 0. };
        } else {
            let weight = [24, 30].iter().filter(|t| stun >= **t).count().min(1);
            self.start(Hurt, if low { HURT_LOW } else { HURT } + 8 * weight + from);
            self.stun = stun.clamp(3, 75);
            self.pace = (self.frames(self.clip) as f32 * 2. / self.stun as f32).clamp(0.6, 2.5);
        }
        // (what the motion itself does not go of the way)
        let own = self.round().unwrap_or(self.frames(self.clip) - 1) as f32;
        let own = flat(self.nodes(self.clip, own).1 - self.nodes(self.clip, 0.).1).length();
        self.push = way * (travel - own).max(0.) * 0.14 / 0.86;
    }

    /// Goes on by themselves, after another game had them.
    pub fn release(&mut self, v: &View) {
        self.health = v.health;
        self.pose(v.position, v.forward);
        if v.health <= 0 || v.down {
            self.start(Lie, FELLED);
            self.frame = self.round().unwrap_or(self.frames(FELLED) - 1) as f32;
            (self.heard, self.fade) = (self.frame as i32, 0);
            self.settle(None);
        }
    }

    pub fn grab(&self, other: &View) -> Option<Grab> {
        self.wants?;
        let at = other.hurt.first()?.to;
        let way = flat(other.position - self.at);
        // (two as broad as Chaos touch before they are as near as others)
        let touch = || {
            let mut mine = self.body();
            mine.iter_mut().for_each(|b| b.radius += 0.15);
            body_overlap(&mine, &other.hurt, way.normalize_or(self.face)) > 0.
        };
        let near = way.length() < REACH || way.length() < BROAD && touch();
        (self.neutral() && near).then(|| Grab {
            name: "toshinden2_throw".into(),
            low: false,
            volumes: vec![Sweep { from: at, to: at, radius: 0.3 }],
        })
    }
    pub fn begin_grab(&mut self, other: &View) {
        self.calls.clear();
        self.face = flat(other.position - self.at).normalize_or(self.face);
        let clip = self.data.book.blow(38).unwrap_or(STAND);
        self.start(Strike, clip);
        (self.push, self.high, self.speed, self.at.y, self.flight, self.fade) = (Vec3::ZERO, 0., 0., 0., None, 0);
        // (Uranus, the Master and Vermilion only strike: who is struck so is thrown off)
        let own = THROWN + self.data.number;
        let thrown = self.data.model.clips.get(&own).is_some_and(|c| !c.harm.is_empty()) && clip >= 192;
        let first = self.strikes().first().map_or(12, |s| s.from);
        self.pair = Some(Pair {
            tick: 0,
            had: other.health,
            taken: 0,
            from: self.at - turn(self.face) * flat(self.nodes(clip, 0.).1),
            other: if thrown { own } else { FELLED },
            since: if thrown { 0 } else { first as u32 * 2 },
            broken: false,
            shown: vec![],
        });
        self.settle(None);
    }
    /// How long the throw takes, in ticks.
    fn long(&self, pair: &Pair) -> u32 {
        let rests = self.data.model.clips.get(&pair.other).map_or(0, |c| c.round.unwrap_or(c.frames)) as u32;
        (pair.since + rests * 2).max(self.frames(self.clip) as u32 * 2)
    }
    /// `escape`: the other presses what breaks a throw. True when it is over: the other lies, or got away.
    pub fn step_grab(&mut self, escape: bool) -> bool {
        self.calls.clear();
        self.spark = self.spark.map(|s| Spark { age: s.age + 1, ..s }).filter(|s| s.age < 16);
        let data = Arc::clone(&self.data);
        let Some(mut pair) = self.pair.take() else { return true };
        pair.tick += 1;
        let long = self.long(&pair);
        self.frame = (pair.tick as f32 / 2.).min((self.frames(self.clip) - 1) as f32);
        pair.broken |= escape && pair.tick < BREAK;
        if pair.broken {
            self.hear(11, 0.7);
        } else if pair.tick.is_multiple_of(2) {
            let frame = (pair.tick / 2) as usize;
            let mine = data.model.clips.get(&self.clip).map_or(&[][..], |c| &c.sounds);
            mine.iter().filter(|s| s.0 == frame).for_each(|s| self.say(s.1));
            let harm = data.model.clips.get(&pair.other).map_or(&[][..], |c| &c.harm);
            let of: i32 = harm.iter().filter(|h| h.0 == frame).map(|h| h.1).sum();
            // (as much as others' throws take)
            let of = if pair.since > 0 && pair.tick == pair.since { 80 } else { of };
            if of > 0 {
                pair.taken += of * 10000 / LIFE;
                self.hear(7, 0.8);
                let at = data.body.hips(&pair.shown);
                self.spark = Some(Spark { at, age: 0, blocked: false, weight: 2 });
            }
        }
        let over = pair.broken || pair.tick >= long;
        self.pair = Some(pair);
        self.settle(None);
        // they are where the motion took them
        let hips = self.data.body.hips(&self.shown);
        self.at = flat(hips);
        if over {
            self.start(Stand, STAND);
        }
        over
    }
    pub fn victim(&self) -> View {
        let Some(pair) = &self.pair else { return View::default() };
        let body = &self.data.body;
        let (hips, head) = (body.hips(&pair.shown), body.head(&pair.shown));
        // who lies on the back has the feet ahead
        let along = flat(if body.upwards(&pair.shown) { hips - head } else { head - hips });
        let lies = along.length() > 0.3;
        let mut at = flat(hips) + Vec3::Y * self.floor;
        if pair.broken {
            at = self.position() + self.face * 1.1;
        }
        View {
            health: (pair.had - pair.taken).max(0),
            position: at,
            forward: if lies && !pair.broken { along.normalize() } else { -self.face },
            down: !pair.broken,
            head: Some(head),
            ..View::default()
        }
    }

    /// Which way the stick goes. It begins its blows and moves here.
    fn think(&mut self, other: &View) -> u8 {
        let Some(mut mind) = self.mind else { return 5 };
        let far = flat(other.position - self.at).length();
        let data = Arc::clone(&self.data);
        let any = |mind: &mut Mind, air: bool, afar: bool| {
            let may = |m: &&crate::moves::Move| {
                let clip = &data.model.clips[&m.clips[1]];
                let flies = clip.shots.iter().any(|s| data.launch(s.2).is_some_and(|l| l.hurts() && l.flies()));
                m.air == air
                    && (!afar || flies)
                    && match m.class {
                        Class::Special => true,
                        Class::Super => self.power >= 1.,
                        Class::Desperate => self.health <= crate::moves::DESPERATE,
                    }
            };
            let all: Vec<_> = data.book.moves.iter().filter(may).collect();
            (!all.is_empty()).then(|| all[mind.of(all.len())].clips[mind.of(2)])
        };
        mind.ticks = mind.ticks.saturating_sub(1);
        if self.act == Strike && self.met == Some(4) && self.slot.is_some_and(|s| s < 16) && mind.chance() < 0.4 {
            // a blow that met them goes on into a move
            if let Some(clip) = any(&mut mind, false, false) {
                self.strike(clip, None);
            }
        } else if self.act == Jump && self.frame > 14. && far < 1.7 && mind.chance() < 0.2 {
            let slot = 16 + mind.of(8);
            let clip = any(&mut mind, true, false).filter(|_| slot % 2 == 0);
            if let Some(clip) = clip.or(data.book.blow(slot)) {
                self.strike(clip, (clip < 200).then_some(slot));
            }
        } else if self.neutral() {
            let threat = other.attack.is_some() || other.windup.as_ref().is_some_and(|w| w.1 < 12);
            if threat && far < 2.4 && mind.ticks < 100 {
                // (once for each blow; 100 more says it is decided)
                let low = other.windup.as_ref().is_some_and(|w| w.0.level == Level::Low) || mind.chance() < 0.25;
                mind.dir = if mind.chance() < 0.5 { if low { 1 } else { 4 } } else { 5 };
                mind.ticks = 116;
            } else if mind.ticks == 0 || mind.ticks == 100 {
                let luck = mind.chance();
                let near = far < 1.4;
                (mind.dir, mind.ticks) = (5, 6 + mind.of(16) as u32);
                let special = any(&mut mind, false, far > 2.4);
                match () {
                    _ if other.down && near && luck < 0.3 => {
                        if let Some(clip) = data.book.blow(36 + mind.of(2)) {
                            self.strike(clip, Some(36));
                        }
                    }
                    _ if other.down || other.invulnerable => mind.dir = if far < 1.2 { 4 } else { 5 },
                    _ if near && luck < 0.12 => self.reach(),
                    _ if near && luck < 0.7 || far < 1.9 && luck < 0.4 => {
                        let slot = 2 * mind.of(4) + usize::from(far > FAR) + 8 * mind.of(2);
                        if let Some(clip) = data.book.blow(slot) {
                            self.strike(clip, Some(slot));
                        }
                    }
                    _ if luck < 0.86 && far < 3. || luck < 0.5 => match special {
                        Some(clip) => self.strike(clip, None),
                        None => mind.dir = 6,
                    },
                    _ if luck > 0.95 && far > 1.6 => mind.dir = 9,
                    _ if far > 3.5 && self.has(DASH) => self.start(Dash(1), DASH),
                    _ => (mind.dir, mind.ticks) = (if near { 4 } else { 6 }, 14 + mind.of(20) as u32),
                }
            }
        }
        self.mind = Some(mind);
        if self.act == Dash(1) && far > 2. { 6 } else { mind.dir }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
