//! Local matches and motion gallery using the player's converted disc assets.
mod fight;
mod model;
mod moves;
mod ui;
mod view;

use anyhow::{Context, Result, ensure};
use fight::{Event, Fight, Mode};
use kumite_sdk::{self as sdk, Game, Input, Key, MusicFile, SoundFile, button};
use serde::Deserialize;
use std::collections::BTreeMap;

const COUNT: usize = 15;
const MENU: [&str; 5] = ["ARCADE", "VS CPU", "VS PLAYER", "PRACTICE", "MOTION GALLERY"];
const MODES: [Mode; 4] = [Mode::Arcade, Mode::Solo, Mode::Versus, Mode::Practice];

fn read(file: &str) -> Result<Vec<u8>> {
    sdk::file(&format!("assets/{file}")).with_context(|| format!("Missing {file}"))
}
fn png(data: &[u8]) -> Result<image::RgbaImage> {
    Ok(image::load_from_memory_with_format(data, image::ImageFormat::Png)?.into_rgba8())
}
fn play(file: &str, volume: f32) {
    let path = format!("assets/{file}");
    if sdk::file_size(&path).is_some() {
        sdk::sound_file(SoundFile { path: &path, volume, speed: 1., voice: None, loop_at: None });
    }
}
fn cycle(i: usize, d: isize, count: usize) -> usize {
    (i as isize + d).rem_euclid(count as isize) as usize
}

#[derive(Deserialize)]
struct Clip {
    name: String,
    group: String,
    frames: u32,
}
#[derive(Deserialize)]
struct Fighter {
    id: String,
    name: String,
    file: String,
    costumes: usize,
    clips: Vec<Clip>,
}
#[derive(Deserialize)]
struct Arena {
    name: String,
    file: String,
}
#[derive(Deserialize)]
struct Bank {
    bank: String,
    ids: BTreeMap<String, u32>,
}
#[derive(Deserialize)]
struct Audio {
    file: String,
}
#[derive(Deserialize)]
struct Catalog {
    pack: String,
    format: u32,
    source: String,
    fighters: Vec<Fighter>,
    arenas: Vec<Arena>,
    sounds: Vec<Bank>,
    music: Vec<Audio>,
    endings: Vec<Audio>,
}
impl Catalog {
    fn load() -> Result<Self> {
        let c: Self = serde_json::from_slice(&read("manifest.json")?)?;
        ensure!(
            c.pack == "toshinden2"
                && c.format == 1
                && c.source == "SLUS-00220"
                && c.fighters.len() == COUNT
                && c.arenas.len() == COUNT + 1,
            "Please rebuild from the USA disc"
        );
        for f in &c.fighters {
            ensure!(
                f.costumes == 4 && !f.clips.is_empty() && f.clips.iter().all(|c| (1..=400).contains(&c.frames)),
                "Incomplete fighter {}",
                f.name
            );
        }
        Ok(c)
    }
    fn bank(&self, id: usize) -> Option<&Bank> {
        let name = format!("{}_f", self.fighters[id].id.to_lowercase());
        self.sounds.iter().find(|b| b.bank == name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pick {
    id: usize,
    costume: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Title,
    Mode,
    Select(usize),
    Arena,
    Battle,
    Gallery,
    Ending,
}
const DEFAULTS: [Pick; 2] = [Pick { id: 0, costume: 0 }, Pick { id: 1, costume: 0 }];

struct Toshinden {
    data: Catalog,
    view: view::View,
    page: Page,
    cursor: usize,
    picks: [Pick; 2],
    arena: usize,
    clock: u32,
    game: Option<Fight>,
    bout: usize,
    clip: usize,
    paused: bool,
    pause_choice: usize,
    yaw: f32,
    zoom: f32,
    track: Option<String>,
}
impl Toshinden {
    fn open() -> Result<Self> {
        let data = Catalog::load()?;
        ui::load()?;
        Ok(Self {
            data,
            view: Default::default(),
            page: Page::Title,
            cursor: 0,
            picks: DEFAULTS,
            arena: 0,
            clock: 0,
            game: None,
            bout: 0,
            clip: 0,
            paused: false,
            pause_choice: 0,
            yaw: 0.,
            zoom: 4.,
            track: None,
        })
    }
    fn music(&mut self) {
        let audio = match self.page {
            Page::Battle => self.data.music.get(self.arena),
            Page::Ending => self.data.endings.get(self.picks[0].id),
            Page::Title | Page::Mode => self.data.music.get(15),
            _ => self.data.music.get(16),
        };
        let file = audio.map(|a| a.file.as_str());
        if file == self.track.as_deref() {
            return;
        }
        self.track = file.map(str::to_owned);
        let path = format!("assets/{}", file.unwrap_or_default());
        sdk::music_file(file.map(|_| MusicFile {
            path: &path,
            gain: 0.39,
            looped: self.page != Page::Ending,
            start: 0.,
            loop_at: 0.,
        }));
    }
    fn go(&mut self, page: Page) {
        self.page = page;
        self.clock = 0;
        if page != Page::Battle {
            self.game = None;
            sdk::share_keyboard(false);
            sdk::duck(false);
        }
        sdk::release_keys();
        sdk::touch_menu(page != Page::Battle);
    }
    fn start(&mut self, mode: Mode) -> Result<()> {
        if mode == Mode::Arcade {
            let hero = self.picks[0].id;
            let id = (0..COUNT).filter(|&i| i != hero).nth(self.bout).context("Invalid match")?;
            self.picks[1] = Pick { id, costume: 0 };
            self.arena = id;
        }
        if self.picks[0] == self.picks[1] {
            self.picks[1].costume = (self.picks[0].costume + 1) % 4;
        }
        if matches!(mode, Mode::Solo | Mode::Demo) {
            self.cursor = 1
        }
        let mut style = |side: usize| {
            let p = self.picks[side];
            self.view.prepare(side, &self.data.fighters[p.id], p)
        };
        let mut fight = Fight::new(mode, [style(0)?, style(1)?]);
        // The optional ending backdrop has no raised square platform.
        fight.ring_outs &= self.arena < COUNT;
        self.game = Some(fight);
        self.pause_choice = 0;
        sdk::share_keyboard(mode == Mode::Versus);
        self.go(Page::Battle);
        Ok(())
    }
    fn battle(&mut self, input: &Input) -> Result<()> {
        let game = self.game.as_mut().context("Missing match")?;
        if game.paused
            && let Some(&(_, key)) = input.keys.first()
        {
            match key {
                Key::Up | Key::Down => {
                    self.pause_choice = cycle(self.pause_choice, if key == Key::Up { -1 } else { 1 }, 3);
                    play("sounds/comse/003.wav", 0.4);
                    return Ok(());
                }
                Key::Start | Key::Button(3) => {
                    match self.pause_choice {
                        1 => {
                            self.bout = 0;
                            self.go(Page::Select(0))
                        }
                        2 => self.go(Page::Title),
                        _ => {
                            game.paused = false;
                            sdk::duck(false);
                            sdk::release_keys()
                        }
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        let before = game.players;
        let paused = game.paused;
        let event = game.tick(input);
        if game.paused != paused {
            self.pause_choice = 0;
            sdk::duck(game.paused);
            sdk::release_keys();
        }
        for (i, p) in game.players.iter().enumerate() {
            if (p.action, p.frame) != (before[i].action, before[i].frame)
                && let Some(bank) = self.data.bank(self.picks[i].id)
            {
                let (clip, repeat) = game.styles[i].motion(p.action);
                self.view.cues(i, clip, p.motion_tick(), repeat, bank);
            }
        }
        match event {
            Event::None => {}
            Event::Hit => play("sounds/comse/007.wav", 0.5),
            Event::Guard => play("sounds/comse/011.wav", 0.55),
            Event::Round => play("sounds/comse/009.wav", 0.6),
            Event::Finish(i) => {
                let id = self.data.fighters[self.picks[i].id].id.to_lowercase();
                play(&format!("sounds/{id}_v/001.wav"), 0.85);
            }
            Event::Leave => self.go(Page::Title),
            Event::Continue => {
                let mode = game.mode;
                if mode == Mode::Arcade && game.wins[0] == 2 {
                    self.bout += 1;
                    if self.bout == COUNT - 1 {
                        self.go(Page::Ending);
                        return Ok(());
                    }
                }
                self.start(mode)?;
            }
        }
        Ok(())
    }
    fn quick(&mut self, mode: Mode) -> Result<()> {
        self.picks = DEFAULTS;
        self.arena = 0;
        self.start(mode)
    }
    fn menu(&mut self, key: Key) -> Result<()> {
        let by = if matches!(key, Key::Left | Key::Up | Key::Button(0)) { -1 } else { 1 };
        let confirm = matches!(key, Key::Start | Key::Button(2 | 3));
        let back = key == Key::Back;
        play(if confirm { "sounds/comse/001.wav" } else { "sounds/comse/003.wav" }, 0.33);
        match self.page {
            Page::Title => match key {
                Key::Button(2) => self.quick(Mode::Demo)?,
                Key::Button(3) => self.quick(Mode::Solo)?,
                Key::Back => sdk::exit(""),
                _ => {
                    self.cursor = 0;
                    self.go(Page::Mode)
                }
            },
            Page::Mode => match key {
                Key::Up | Key::Down | Key::Left | Key::Right => self.cursor = cycle(self.cursor, by, MENU.len()),
                Key::Back => self.go(Page::Title),
                _ if confirm => {
                    self.bout = 0;
                    self.picks = DEFAULTS;
                    self.go(Page::Select(0))
                }
                _ => {}
            },
            Page::Select(side) => {
                let p = &mut self.picks[side];
                match key {
                    Key::Up | Key::Down => p.id = cycle(p.id, 5 * by, COUNT),
                    Key::Left | Key::Right => p.id = cycle(p.id, by, COUNT),
                    Key::Button(0 | 1) => p.costume = cycle(p.costume, by, 4),
                    _ if back => self.go(if side == 1 { Page::Select(0) } else { Page::Mode }),
                    _ if confirm => {
                        if self.cursor == 4 {
                            self.clip = 0;
                            self.paused = false;
                            self.yaw = 0.45;
                            self.zoom = 4.25;
                            self.arena = p.id;
                            self.go(Page::Gallery);
                        } else if self.cursor == 0 {
                            self.start(Mode::Arcade)?
                        } else if side == 0 {
                            self.go(Page::Select(1))
                        } else {
                            self.arena = p.id;
                            self.go(Page::Arena)
                        }
                    }
                    _ => {}
                }
            }
            Page::Arena => match key {
                Key::Up | Key::Down | Key::Left | Key::Right => {
                    self.arena = cycle(self.arena, by, self.data.arenas.len())
                }
                Key::Back => self.go(Page::Select(1)),
                _ if confirm => self.start(MODES[self.cursor])?,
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
                if confirm || back {
                    self.go(Page::Title)
                }
            }
            Page::Battle => {}
        }
        Ok(())
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        if self.page == Page::Battle {
            self.battle(input)?
        } else {
            if self.page == Page::Gallery {
                let held = |b| f32::from(u8::from(input.pads.iter().any(|p| p & b != 0)));
                self.yaw += (held(button::RIGHT) - held(button::LEFT)) * 0.04;
                self.zoom = (self.zoom + (held(button::DOWN) - held(button::UP)) * 0.05).clamp(1.3, 9.);
                self.paused |= input.blurred;
            }
            if self.page != Page::Gallery || !self.paused {
                self.clock = self.clock.wrapping_add(1)
            }
            if let Some(&(_, key)) = input.keys.first() {
                self.menu(key)?
            } else if self.page == Page::Title && self.clock >= 720 {
                self.quick(Mode::Demo)?
            }
            if self.page == Page::Gallery && !self.paused {
                let pick = self.picks[0];
                let f = &self.data.fighters[pick.id];
                self.view.preview_actor(f, pick)?;
                if let Some(bank) = self.data.bank(pick.id) {
                    self.view.cues(0, self.clip, self.clock, true, bank)
                }
            }
        }
        self.music();
        Ok(())
    }
    fn draw(&mut self, size: [f32; 2]) -> Result<()> {
        let mut camera = None;
        let stage = &self.data.arenas[self.arena];
        let p = self.picks[0];
        let fighter = &self.data.fighters[p.id];
        let t = self.clock as f32;
        match self.page {
            Page::Battle => {
                camera = Some(self.view.battle(
                    stage,
                    self.game.as_ref().context("Missing match")?,
                    size[0] / size[1].max(1.),
                )?)
            }
            Page::Gallery => {
                self.view.preview(stage, Some((fighter, p, self.clip)), [self.yaw, self.zoom, 0.92], self.clock)?
            }
            Page::Ending => {
                let win = fighter.clips.iter().position(|c| c.name.starts_with("137 ")).unwrap_or(0);
                self.view.preview(&self.data.arenas[COUNT], Some((fighter, p, win)), [0.45, 4.5, 1.], self.clock)?
            }
            Page::Arena => self.view.preview(stage, None, [t * 0.004, 5.7, 1.], self.clock)?,
            Page::Select(i) => {
                let who = self.picks[i];
                self.view.preview(
                    &self.data.arenas[who.id],
                    Some((&self.data.fighters[who.id], who, 0)),
                    [0.48 + 0.17 * (t * 0.026).sin(), 5.25, 0.34],
                    self.clock,
                )?;
            }
            _ => sdk::scene::show(None),
        }
        sdk::draw(ui::draw(self, size, camera.as_ref()));
        Ok(())
    }
}
struct App(Option<Toshinden>);
impl App {
    fn run(&mut self, f: impl FnOnce(&mut Toshinden) -> Result<()>) {
        if let Some(g) = &mut self.0
            && let Err(e) = f(g)
        {
            sdk::exit(&format!("Toshinden 2: {e:#}"));
            self.0 = None;
        }
    }
}
impl Game for App {
    fn new() -> Self {
        match Toshinden::open() {
            Ok(g) => Self(Some(g)),
            Err(e) => {
                sdk::exit(&format!("Toshinden 2: {e:#}"));
                Self(None)
            }
        }
    }
    fn tick(&mut self, input: &Input) {
        self.run(|g| g.tick(input))
    }
    fn draw(&mut self, size: [f32; 2]) {
        self.run(|g| g.draw(size))
    }
}
sdk::game!(App);

#[cfg(test)]
mod tests;
