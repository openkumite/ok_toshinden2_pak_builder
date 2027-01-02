//! Fighters of Battle Arena Toshinden 2 for a match with those of other games. The converter's pack has what the disc
//! says of them: motions, blows, what they throw. How a fight goes by that is ours, and so is which command leads to
//! which special move.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::collections::HashMap;

pub mod guest;
pub mod model;
pub mod moves;
pub mod pose;

use model::{AFTER, Model};
use moves::Book;
use pose::Body;

/// Motions all fighters have. Of blows that meet them there are eight each: to the head from the front, from behind and
/// from the sides, and the same to the body.
pub mod common {
    pub const STAND: usize = 0;
    pub const AHEAD: usize = 2;
    pub const DASH: usize = 3;
    pub const BACK: usize = 4;
    pub const DASH_BACK: usize = 5;
    pub const CROUCH: usize = 6;
    /// To the right and to the left of where they look.
    pub const SIDE: [usize; 2] = [11, 12];
    /// Upwards, ahead, back.
    pub const JUMP: usize = 17;
    /// Light, and by eight on medium and heavy.
    pub const HURT: usize = 31;
    pub const HURT_LOW: usize = 55;
    pub const FELLED: usize = 47;
    /// While they lie: on the back, on the face.
    pub const LYING_HURT: usize = 79;
    pub const TRIP: usize = 85;
    pub const HURT_ALOFT: usize = 93;
    /// From the face and from the back, each: plainly, and then rolls back and ahead.
    pub const RISE: [[usize; 3]; 2] = [[109, 112, 113], [115, 119, 118]];
    pub const GUARD: [usize; 2] = [124, 125];
    pub const GUARDED: [usize; 2] = [126, 127];
    pub const WIN: usize = 137;
    pub const LAND: usize = 149;
    /// From here on, by who throws them.
    pub const THROWN: usize = 241;
}

/// What a fighter lets go of: a ball that flies, or a puff that stays where it was made. Times are thirtieths of a
/// second, places metres to the side, up and ahead of the bone.
#[derive(Clone, Debug, Deserialize)]
pub struct Launch {
    pub sprite: usize,
    pub flags: u32,
    pub ticks: u32,
    pub speed: f32,
    pub rise: f32,
    /// 4096 to a whole turn.
    pub turn: f32,
    pub size: f32,
    /// Who can guard it: 1 standing, 2 crouching.
    pub guard: u8,
    pub damage: i32,
    pub effect: i32,
    pub at: [f32; 3],
    pub radius: f32,
}
impl Launch {
    pub fn hurts(&self) -> bool {
        self.flags & 0x8000 == 0 && self.damage > 0
    }
    /// Short ones end with their pictures, the others show them again and again.
    pub fn flies(&self) -> bool {
        self.ticks > 8
    }
}

/// Eight pictures beside each other.
#[derive(Clone, Debug, Deserialize)]
pub struct Sprite {
    pub file: String,
    pub add: bool,
}

#[derive(Clone, Deserialize)]
struct Entry {
    name: String,
    #[serde(default)]
    follows: Option<(usize, usize)>,
}
/// A fighter as the pack's `manifest.json` has them.
#[derive(Clone, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub file: String,
    pub textures: Vec<String>,
    pub sprites: Vec<Option<Sprite>>,
    shots: Vec<Launch>,
    clips: Vec<Entry>,
    commands: Vec<Option<usize>>,
}
#[derive(Deserialize)]
pub struct Bank {
    pub bank: String,
    pub items: Vec<Item>,
}
#[derive(Deserialize)]
pub struct Item {
    pub file: String,
    pub id: i32,
}
#[derive(Deserialize)]
pub struct Arena {
    pub id: String,
    pub name: String,
    pub file: String,
    pub texture: String,
    /// The areas of its image: texture page, CLUT, semi-transparent, the area in the page (x, y, width, height), its
    /// place in the image (x, y).
    #[serde(default)]
    pub tiles: Vec<[usize; 9]>,
}
#[derive(Deserialize)]
pub struct Tune {
    pub file: String,
}
#[derive(Deserialize)]
pub struct Manifest {
    pub fighters: Vec<Person>,
    pub sounds: Vec<Bank>,
    pub arenas: Vec<Arena>,
    pub music: Vec<Tune>,
}

pub struct Fighter {
    pub person: Person,
    /// Which of the fighters.
    pub number: usize,
    pub model: Model,
    pub body: Body,
    pub book: Book,
    /// From which frame on the clip after a hit differs, by the clip.
    pub follows: HashMap<usize, usize>,
    /// Files of their noises and of what they say, by number.
    pub noises: [HashMap<i32, String>; 2],
}

impl Fighter {
    /// `file`: their GLB.
    pub fn read(all: &Manifest, number: usize, file: &[u8]) -> Result<Self> {
        let person = all.fighters.get(number).context("no such fighter")?.clone();
        let model = Model::read(file).with_context(|| person.file.clone())?;
        let numbers: Vec<usize> = person
            .clips
            .iter()
            .map(|c| c.name.split(' ').next().unwrap_or_default().parse().context("a clip without a number"))
            .collect::<Result<_>>()?;
        let mut follows = HashMap::new();
        for (clip, frame) in person.clips.iter().filter_map(|c| c.follows) {
            let clip = *numbers.get(clip).context("a clip that follows none")?;
            ensure!(model.clips.contains_key(&(clip + AFTER)), "clip {clip} after a hit is missing");
            follows.insert(clip, frame);
        }
        let commands: Vec<_> = person.commands.iter().map(|c| numbers.get((*c)?).copied()).collect();
        use common::*;
        let needed = [STAND, AHEAD, BACK, CROUCH, JUMP, JUMP + 1, JUMP + 2, LAND, WIN, GUARD[0], GUARD[1]];
        for clip in needed.into_iter().chain(HURT..=HURT_ALOFT + 1) {
            ensure!(model.clips.contains_key(&clip), "{}: clip {clip} is missing", person.id);
        }
        let body = Body::new(&model)?;
        let book = Book::new(number, &commands, &model, &person.shots);
        let noises = ["f", "v"].map(|which| {
            let name = format!("{}_{which}", person.id.to_lowercase());
            let bank = all.sounds.iter().find(|b| b.bank == name);
            bank.into_iter().flat_map(|b| &b.items).map(|i| (i.id, i.file.clone())).collect()
        });
        Ok(Self { person, number, model, body, book, follows, noises })
    }
    pub fn launch(&self, which: i32) -> Option<&Launch> {
        self.person.shots.get(usize::try_from(which).ok()?)
    }
}
