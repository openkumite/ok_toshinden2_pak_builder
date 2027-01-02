//! Runs the disc's own program: its menus, fights, opponents, camera, drawing lists and sound driver are the original's.
//! Only what it asked the console for is done here ([`console`]), and shown and played by the engine.
mod arena;
mod brawl;
mod console;
mod cpu;
mod endings;
mod gpu;
mod hud;
mod melee;
mod movie;
mod page;
mod party;
mod ring;
mod spu;

use anyhow::{Context, Result, ensure};
use brawl::Brawl;
use console::{Console, Disc, LAYOUT, LAYOUTS, Options, Tune, pad};
use endings::{Endings, Pick};
use kumite_sdk::{self as sdk, Draw, Game, Input, Key, MusicFile, TouchButton, TouchPlace, button};
use movie::Movie;
use party::{News, Party, Phase, Rule};
use serde::Deserialize;

fn read(file: &str) -> Result<Vec<u8>> {
    sdk::file(&format!("assets/{file}")).with_context(|| format!("Missing {file}"))
}

#[derive(Clone, Deserialize)]
struct Raw {
    file: String,
    name: String,
    size: u32,
}
#[derive(Clone, Deserialize)]
struct Audio {
    file: String,
}
#[derive(Clone, Deserialize)]
struct Film {
    file: String,
    sound: String,
}
#[derive(Clone, Deserialize)]
struct Catalog {
    pack: String,
    format: u32,
    source: String,
    disc: Vec<Raw>,
    music: Vec<Audio>,
    endings: Vec<Audio>,
    movies: Vec<Film>,
    /// Only for fights of more than two, which a pak can be without.
    #[serde(default)]
    fighters: Vec<serde::de::IgnoredAny>,
}

/// The converter's format this plays.
pub const FORMAT: u32 = 3;

/// The first sectors of the endings' streams: after the files, before the audio tracks.
const ENDINGS: [u32; 2] = [75 * 300, 75 * 400];

/// The disc as the program sees it: its files in a row, each from a new sector on.
struct Files {
    list: Vec<(Raw, u32)>,
}
impl Files {
    fn new(data: &Catalog) -> Self {
        // each from the end of the one before
        let mut next = 200;
        let place = |f: &Raw| {
            let at = next;
            next += f.size.div_ceil(2048);
            (f.clone(), at)
        };
        Self { list: data.disc.iter().map(place).collect() }
    }
}
impl Disc for Files {
    fn find(&self, name: &str) -> Option<(u32, u32)> {
        match name {
            // never read: the movie and the endings are the engine's to play
            "MOVIE/OPAV00.STR" => Some((ENDINGS[0] - 75, 2048)),
            "MOVIE/ENDING0.XA" => Some((ENDINGS[0], 2048)),
            "MOVIE/ENDING1.XA" => Some((ENDINGS[1], 2048)),
            _ => self.list.iter().find(|(f, _)| f.name == name).map(|(f, at)| (*at, f.size)),
        }
    }
    fn read(&self, sector: u32, count: u32) -> Vec<u8> {
        let Some((f, at)) = self.list.iter().rev().find(|(_, at)| *at <= sector) else { return vec![] };
        let from = (sector - at) * 2048;
        let len = f.size.saturating_sub(from).min(count.saturating_mul(2048));
        sdk::file_part(&format!("assets/{}", f.file), from.into(), len).unwrap_or_default()
    }
}

/// The console's buttons of the engine's pad.
fn buttons(p: u16) -> u16 {
    let [square, triangle, cross, circle] = button::ATTACKS;
    let [l1, l2, r1, r2] = button::SHOULDERS;
    [
        (button::UP, pad::UP),
        (button::DOWN, pad::DOWN),
        (button::LEFT, pad::LEFT),
        (button::RIGHT, pad::RIGHT),
        (square, pad::SQUARE),
        (triangle, pad::TRIANGLE),
        (cross, pad::CROSS),
        (circle, pad::CIRCLE),
        (button::START, pad::START),
        (l1 | button::TARGET, pad::L1),
        (r1 | button::TAG, pad::R1),
        (l2, pad::L2),
        (r2, pad::R2),
    ]
    .into_iter()
    .filter(|(b, _)| p & b != 0)
    .fold(0, |all, (_, b)| all | b)
}

/// The on-screen pad: the original's buttons in their places, and its four shoulder buttons, which step aside, around
/// them.
fn touch_buttons() -> Vec<TouchButton> {
    [
        (TouchPlace::TopLeft, "L1", 1 << 4),
        (TouchPlace::TopRight, "R1", 1 << 5),
        (TouchPlace::BottomLeft, "L2", 1 << 6),
        (TouchPlace::BottomRight, "R2", 1 << 7),
    ]
    .map(|(place, label, buttons)| TouchButton { place, label: label.into(), buttons })
    .into()
}

/// Plays the sound chip's 44100 frames a second at the engine's rate.
#[derive(Default)]
struct Rate {
    /// The last two frames, and how far after the first the next one is.
    last: [[f32; 2]; 2],
    at: f64,
}
impl Rate {
    fn turn(&mut self, step: f64, wanted: usize, more: impl FnOnce(&mut [[f32; 2]]) -> Result<()>) -> Result<Vec<f32>> {
        let end = self.at + step * wanted as f64;
        let used = end as usize;
        let mut from = self.last.to_vec();
        from.resize(used + 2, [0.; 2]);
        more(&mut from[2..])?;
        let mut out = Vec::with_capacity(wanted * 2);
        for i in 0..wanted {
            let at = self.at + step * i as f64;
            let (k, t) = (at as usize, at.fract() as f32);
            out.extend([0, 1].map(|c| from[k][c] + (from[k + 1][c] - from[k][c]) * t));
        }
        (self.last, self.at) = ([from[used], from[used + 1]], end.fract());
        Ok(out)
    }
}

/// The sounds of the menus: the next line, and a choice.
const MOVE: u32 = 7;
const CHOICE: u32 = 15;

mod mode {
    pub const AT: u32 = 0x1f80_000e;
    /// How far a mode is, and where that is once the title's menu can be used.
    pub const STEP: u32 = 0x1f80_0010;
    pub const MENU: u16 = 2;
    pub const PAUSED: u32 = 0x1f80_0014;
    /// The title: as the game starts, as a demonstration ends, and after the options.
    pub const TITLE: u16 = 0x50;
    pub const TITLES: [u16; 3] = [TITLE, 0x58, 0x5c];
    pub const OPTIONS: u16 = 0x48;
    pub const VERSUS: u16 = 0x130;
    pub const FIGHT: u16 = 0x4000;
}

/// The saved options.
const SAVE: &str = "options";

struct Toshinden {
    data: Catalog,
    program: Vec<u8>,
    console: Console,
    movie: Option<Movie>,
    size: [f32; 2],
    /// The triangles that show the screen.
    rows: (Vec<u8>, Vec<u8>),
    stream: sdk::Stream,
    rate: Rate,
    /// What the engine plays, from which beat on, and how loud.
    tune: Option<(Tune, u32)>,
    gain: f32,
    /// The buttons that skipped the opening are still held: the title must not take them.
    held: bool,
    /// Beats left of the press that pauses a fight nobody looks at.
    pause: u8,
    /// The player wants all fighters from the start.
    all: bool,
    /// What the player set on the options page: a restart of the program loses it.
    options: Option<Options>,
    /// Matches with others, once the title's line for them was chosen.
    party: Option<Party>,
    /// A room's match of two begins: both tell what their shoulder buttons do, for so many ticks yet.
    greeting: usize,
    /// A match that is not the program's.
    brawl: Option<Brawl>,
    /// The page of the endings, once the title's line for it was chosen.
    endings: Option<Endings>,
}
impl Toshinden {
    fn open() -> Result<Self> {
        let data: Catalog = serde_json::from_slice(&read("manifest.json")?).context("Please rebuild the pak")?;
        ensure!(
            data.pack == "toshinden2" && data.format == FORMAT && data.source == "SLUS-00220",
            "Please rebuild the pak from the USA disc"
        );
        let movie = data.movies.first().map(|m| Movie::open(&format!("assets/{}", m.file))).transpose()?;
        let program = read("disc/SLUS_00.220")?;
        // the program mixes the music and the effects itself
        sdk::levels(1., 1., false, (1., 0));
        sdk::touch_pad(touch_buttons());
        let console = Console::new(&program, Box::new(Files::new(&data)), movie.as_ref().map_or(0, Movie::beats))?;
        Ok(Self {
            data,
            program,
            console,
            movie,
            size: [0.; 2],
            rows: Default::default(),
            stream: sdk::stream(&[]),
            rate: Rate::default(),
            tune: None,
            gain: 0.,
            held: false,
            pause: 0,
            all: sdk::preferences().unlock_all,
            options: sdk::saved(SAVE).and_then(|s| serde_json::from_slice(&s).ok()),
            party: None,
            greeting: 0,
            brawl: None,
            endings: None,
        })
    }
    fn mode(&self) -> u16 {
        self.console.cpu().u16(mode::AT)
    }
    fn at_title(&self) -> bool {
        mode::TITLES.contains(&self.mode())
    }
    /// At the title the player's options are set again. Uranus, Master, Vermilion and Sho come up under the select
    /// screen's question mark too, as after the title's two secret codes.
    fn prepare(&mut self) -> Result<()> {
        // (in a room all have the host's)
        let room = self.party.as_ref().is_some_and(|p| p.online() && p.phase == Phase::Match);
        // (a stopped fight's menu leads to the options, too)
        let stopped = self.mode() & mode::FIGHT != 0 && self.console.cpu().u16(mode::PAUSED) != 0;
        if (stopped || self.mode() == mode::OPTIONS) && self.party.is_none() && self.endings.is_none() {
            let now = self.console.options();
            if self.options.replace(now) != Some(now)
                && let Ok(data) = serde_json::to_vec(&now)
            {
                sdk::save(SAVE, &data);
            }
        }
        if self.at_title()
            && let Some(options) = if room { self.party.as_ref().and_then(|p| p.setup.options) } else { self.options }
        {
            self.console.set_options(&options)?;
        }
        // (in a room it is the host's to say)
        let all = self.party.as_ref().filter(|p| p.phase == Phase::Match).map_or(self.all, |p| p.setup.all);
        if all && self.at_title() {
            self.console.unlock();
        }
        Ok(())
    }
    /// The console's reset button, up to the title.
    fn reset(&mut self) -> Result<()> {
        self.console = Console::new(&self.program, Box::new(Files::new(&self.data)), 0)?;
        self.open_title()
    }
    /// Back to the title, at one of its lines.
    fn leave_to(&mut self, line: u8) -> Result<()> {
        self.reset()?;
        // (the program begins at the first line once its title has come up)
        for _ in 0..900 {
            if self.at_title() && self.console.cpu().u16(mode::STEP) == mode::MENU {
                break;
            }
            self.console.beat([0; 2], &mut [])?;
        }
        self.console.choose_line(line);
        Ok(())
    }
    /// From the title to what one of its lines leads to, at once.
    fn open_line(&mut self, line: u8, to: u16) -> Result<()> {
        for beat in 0..900 {
            if self.mode() == to {
                break;
            }
            if self.at_title() {
                self.console.choose_line(line);
            }
            self.console.beat([if beat % 16 < 4 { pad::CROSS } else { 0 }, 0], &mut [])?;
        }
        self.held = true;
        Ok(())
    }
    /// The page of matches with others: a party that left its match, or a new one.
    fn open_party(&mut self, mut party: Party) -> Result<()> {
        // (after a match they are still its host's)
        (party.setup.all, party.setup.options) = (self.all, self.options);
        self.party = Some(party);
        self.show_party();
        self.open_line(page::SETTINGS, mode::OPTIONS)
    }
    fn open_endings(&mut self, endings: Endings) -> Result<()> {
        let (lines, boxes) = endings.page();
        self.endings = Some(endings);
        self.console.show(Some((&lines, &boxes)));
        self.open_line(page::SETTINGS, mode::OPTIONS)
    }
    /// A tick of the endings' page, or of what it shows.
    fn endings(&mut self, held: u16, back: bool) -> Result<()> {
        let Some(mut endings) = self.endings.take() else { return Ok(()) };
        let pick = endings.tick(held, back);
        if let Some(who) = endings.plays {
            if pick == Pick::Leave || !self.console.ending(who) {
                endings.stop();
                self.reset()?;
                return self.open_endings(endings);
            }
        } else if pick == Pick::Leave {
            return self.leave_to(page::ENDINGS);
        } else if let Pick::Play(who) = pick {
            self.reset()?;
            self.console.open_ending(who);
            endings.plays = Some(who);
        } else if pick == Pick::Moved {
            self.console.effect(MOVE)?;
            let (lines, boxes) = endings.page();
            self.console.show(Some((&lines, &boxes)));
        }
        self.endings = Some(endings);
        self.step([0; 2])
    }
    fn show_party(&mut self) {
        let page = self.party.as_ref().map(Party::page);
        self.console.show(page.as_ref().map(|(lines, boxes)| (&lines[..], &boxes[..])));
    }
    /// In a room every computer plays the same program from its start.
    fn begin(&mut self) -> Result<()> {
        let party = self.party.as_ref().map(|p| (p.setup, p.online(), p.seat));
        if let Some((setup, online, seat)) = party.filter(|p| p.0.rule != Rule::Duel) {
            self.brawl = Some(Brawl::open(setup, online.then_some(seat))?);
            sdk::share_keyboard(!online && setup.humans > 1);
            return Ok(());
        }
        self.reset()?;
        if party.is_some_and(|p| !p.1) {
            // on this device it is just the original's own
            self.party = None;
        }
        self.greeting = if self.party.is_some() { party::GREETING } else { 0 };
        self.open_line(2, mode::VERSUS)
    }
    /// What the others' page does with a tick; the program itself gets no buttons meanwhile.
    fn party(&mut self, input: &Input) -> Result<()> {
        // (either pad, as in the program's menus)
        let held = buttons(input.pads[0] | input.pads[1]);
        let Some(party) = &mut self.party else { return Ok(()) };
        let before = party.page();
        match party.tick(held, input) {
            News::None => {
                if party.page() != before {
                    self.console.effect(MOVE)?;
                }
                self.show_party();
            }
            News::Begin => self.begin()?,
            News::Leave => {
                self.party = None;
                self.leave_to(page::PARTY)?;
            }
        }
        Ok(())
    }
    /// Through the opening at once.
    fn open_title(&mut self) -> Result<()> {
        self.console.skip_movie();
        self.held = true;
        for _ in 0..1200 {
            if self.at_title() {
                break;
            }
            self.console.beat([0; 2], &mut [])?;
        }
        self.prepare()
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        let back = input.keys.iter().any(|(_, k)| *k == Key::Back);
        if self.brawl.is_some() {
            return self.fray(input, back);
        }
        if self.endings.is_some() {
            return self.endings(buttons(input.pads[0] | input.pads[1]), back);
        }
        let online = self.party.as_ref().is_some_and(|p| p.phase == Phase::Match);
        if self.party.is_some() && !online {
            self.party(input)?;
            return self.step([0; 2]);
        }
        if online {
            return self.together(buttons(input.pads[0]), back);
        }
        if back {
            if self.at_title() || self.mode() & !8 == 0 {
                sdk::exit("");
                return Ok(());
            }
            self.reset()?;
        }
        if input.blurred && self.mode() & mode::FIGHT != 0 && self.console.cpu().u16(mode::PAUSED) == 0 {
            self.pause = 4;
        }
        let mut pads = [buttons(input.pads[0]), buttons(input.pads[1])];
        if self.pause > 0 {
            self.pause -= 1;
            pads[0] |= pad::START;
        }
        // any button skips the logos and the movie
        self.held &= pads != [0; 2];
        if self.mode() & !8 == 0 && pads != [0; 2] && !self.held {
            self.open_title()?;
        }
        if self.held {
            pads = [0; 2];
        }
        if self.at_title()
            && matches!(self.console.line(), page::PARTY | page::ENDINGS)
            && (pads[0] | pads[1]) & (pad::CROSS | pad::START) != 0
        {
            self.console.effect(CHOICE)?;
            if self.console.line() == page::ENDINGS {
                return self.open_endings(Endings::new());
            }
            return self.open_party(Party::new(self.all, !self.data.fighters.is_empty()));
        }
        self.step(pads)?;
        // two on one keyboard
        match self.mode() {
            0x130 | 0x4220 => sdk::share_keyboard(true),
            mode::TITLE | 0x58 | 0x5c | 0x110 | 0x120 | 0x4200 | 0x4210 => sdk::share_keyboard(false),
            _ => {}
        }
        Ok(())
    }
    /// A tick of a match of up to four.
    fn fray(&mut self, input: &Input, back: bool) -> Result<()> {
        let (Some(party), Some(brawl)) = (&mut self.party, &mut self.brawl) else { return Ok(()) };
        let mut on = true;
        let pads = if party.online() {
            let pads = party.shared(buttons(input.pads[0]), brawl.hash(), back);
            on = party.phase == Phase::Match;
            pads
        } else {
            on &= !back;
            if input.blurred && !brawl.paused {
                brawl.stop();
            }
            Some(input.pads.map(buttons))
        };
        if let Some(pads) = pads.filter(|_| on) {
            let mut sound = None;
            on = brawl.tick(pads, &mut sound)?;
            if let Some(sound) = sound {
                self.console.effect(sound)?;
            }
        }
        if on {
            return if self.brawl.as_ref().is_some_and(Brawl::choosing) { self.step([0; 2]) } else { Ok(()) };
        }
        self.tune = None;
        sdk::music_file(None);
        sdk::share_keyboard(false);
        self.brawl = None;
        let Some(mut party) = self.party.take() else { return Ok(()) };
        if party.phase == Phase::Match {
            party.close("");
        }
        self.reset()?;
        self.open_party(party)
    }
    /// A tick of a match in a room.
    fn together(&mut self, held: u16, back: bool) -> Result<()> {
        let over = self.at_title();
        let Some(party) = &mut self.party else { return Ok(()) };
        if over {
            // (somebody chose RESET in a stopped fight, or nobody wanted to go on)
            party.close("");
        }
        let hash = self.console.hash();
        let pads = if over {
            None
        } else if self.greeting == 0 {
            party.shared(held, hash, back)
        } else {
            let tick = party::GREETING - self.greeting;
            let now = self.console.options();
            let own = self.options.as_ref().unwrap_or(&now);
            let all = party.exchange(party::greet(&own[LAYOUTS..LAYOUTS + LAYOUT], tick), hash, back);
            if let Some(all) = all {
                let mut now = now;
                for (seat, sent) in all.into_iter().enumerate().take(2) {
                    let from = LAYOUTS + seat * LAYOUT + tick * 2;
                    now[from..from + 2].copy_from_slice(&party::greeted(sent));
                }
                self.console.set_options(&now)?;
                self.greeting -= 1;
            }
            // (nobody presses anything meanwhile)
            all.map(|_| [0; 4])
        };
        if party.phase != Phase::Match {
            let party = self.party.take();
            self.reset()?;
            return party.map_or(Ok(()), |p| self.open_party(p));
        }
        match pads {
            Some([one, two, ..]) => self.step([one, two]),
            // the sound goes on without the program
            None => {
                let (wanted, step) = self.wanted();
                let mix = self.rate.turn(step, wanted, |_| Ok(()))?;
                self.stream = sdk::stream(&mix);
                Ok(())
            }
        }
    }
    /// How many frames of sound the engine wants, and how far apart they are in the console's.
    fn wanted(&self) -> (usize, f64) {
        (self.stream.wanted.min(9600) as usize, 44_100. / f64::from(self.stream.rate.max(1)))
    }
    /// A beat of the program.
    fn step(&mut self, pads: [u16; 2]) -> Result<()> {
        let was = self.console.movie();
        let (wanted, step) = self.wanted();
        let console = &mut self.console;
        let mix = self.rate.turn(step, wanted, |sound| console.beat(pads, sound))?;
        self.stream = sdk::stream(&mix);
        // loading takes only the time the computer needs
        for _ in 0..600 {
            if !self.console.loads() {
                break;
            }
            self.console.beat(pads, &mut [])?;
        }
        self.prepare()?;
        self.music(was);
        Ok(())
    }
    /// The engine plays the disc's tracks and streams.
    fn music(&mut self, was: Option<u32>) {
        let play = |file: &str, gain: f32, start: f64| {
            let path = format!("assets/{file}");
            sdk::music_file(Some(MusicFile { path: &path, gain, looped: false, start, loop_at: 0. }));
        };
        match (was, self.console.movie()) {
            (None, Some(_)) => {
                if let Some(m) = self.data.movies.first() {
                    play(&m.sound, 1., 0.);
                }
            }
            (Some(_), None) => sdk::music_file(None),
            _ => {}
        }
        let (tune, gain) = (self.console.tune(), self.console.tune_volume());
        if tune == self.tune && (tune.is_none() || (gain - self.gain).abs() < 0.004) {
            return;
        }
        if tune != self.tune {
            sdk::music_file(None);
        }
        (self.tune, self.gain) = (tune, gain);
        let audio = match tune {
            Some((Tune::Track(n), _)) => self.data.music.get(n - 2),
            Some((Tune::Stream { sector, channel }, _)) => {
                self.data.endings.get(usize::from(channel) + if sector >= ENDINGS[1] { 8 } else { 0 })
            }
            None => None,
        };
        if let Some(a) = audio {
            // (after a pause it goes on where it was)
            play(&a.file, gain, self.console.tune_seconds());
        }
    }
    fn banner(&self, size: [f32; 2], all: &mut Vec<Draw>) {
        if let Some(text) = self.party.as_ref().filter(|p| p.phase == Phase::Match).and_then(Party::banner) {
            let (wide, x, y) = (sdk::text_width(text, 20.) + 32., size[0] / 2., size[1] * 0.3);
            all.push(Draw::Rect { at: [x - wide / 2., y - 20., wide, 40.], round: 8., color: [0, 0, 0, 200] });
            all.push(Draw::Text {
                text: text.into(),
                at: [x, y],
                size: 20.,
                align: sdk::Align::Center,
                row: sdk::Row::Middle,
                mono: false,
                color: [255; 4],
            });
        }
    }
    fn draw(&mut self, size: [f32; 2]) -> Result<()> {
        let resized = size != self.size;
        self.size = size;
        if let Some(brawl) = &mut self.brawl {
            let mut all = brawl.draw(size)?;
            self.banner(size, &mut all);
            sdk::draw(all);
            return Ok(());
        }
        // 4:3 in the middle
        let (w, h) = (size[0].min(size[1] * 4. / 3.), size[1].min(size[0] * 0.75));
        let texture = if let (Some(beat), Some(movie)) = (self.console.movie(), &mut self.movie) {
            movie.show(beat)?;
            movie::TEXTURE
        } else {
            if self.console.changed() || resized {
                let [wide, high] = self.console.gpu().size();
                let times = |room: f32, pixels: usize, most: f32| (room * sdk::scale() / pixels as f32).clamp(1., most);
                let across = times(w, wide, 2.) as usize;
                let sheet = sdk::Call::Sheet {
                    id: SCREEN,
                    at: None,
                    size: [wide * across, high].map(|v| v as u32),
                    look: sdk::SheetLook { smooth: [true; 2], wrap: sdk::Wrap::Clamp },
                    rgba: &self.console.gpu().picture(across),
                };
                ensure!(sdk::call(&sheet).is_some(), "Cannot show the picture");
                let at = [(size[0] - w) / 2., (size[1] - h) / 2., w, h];
                self.rows = rows(at, high, times(h, high, 4.).floor());
            }
            let (vertices, indices) = self.rows.clone();
            let mut all = vec![
                Draw::Rect { at: [0., 0., size[0], size[1]], round: 0., color: [0, 0, 0, 255] },
                Draw::Mesh { sheet: SCREEN, vertices, indices },
            ];
            self.banner(size, &mut all);
            sdk::draw(all);
            return Ok(());
        };
        sdk::draw(vec![
            Draw::Rect { at: [0., 0., size[0], size[1]], round: 0., color: [0, 0, 0, 255] },
            Draw::Image {
                texture,
                at: [(size[0] - w) / 2., (size[1] - h) / 2., w, h],
                from: [0., 0., 1., 1.],
                tint: [255; 4],
            },
        ]);
        Ok(())
    }
}

/// The sheet of the console's screen.
const SCREEN: u64 = 1;

/// A sheet of this many rows as one that is `times` as high would look: every row is even, only its edge to the next
/// one is smooth. (So the engine gets a fraction of the pixels.)
fn rows([x, y, w, h]: [f32; 4], high: usize, times: f32) -> (Vec<u8>, Vec<u8>) {
    let (mut vertices, mut indices) = (vec![], vec![]);
    let edge = 0.5 / times;
    for i in 0..high {
        let row = i as f32;
        let from = if i == 0 { 0. } else { row + edge };
        let to = if i + 1 == high { row + 1. } else { row + 1. - edge };
        for end in [from, to] {
            for side in [0., 1.] {
                let place = [x + side * w, y + end / high as f32 * h, side, (row + 0.5) / high as f32];
                vertices.extend(place.iter().flat_map(|v| v.to_le_bytes()));
                vertices.extend([255; 4]);
            }
        }
    }
    for i in 0..(2 * high as u32).saturating_sub(1) {
        indices.extend([0, 1, 2, 2, 1, 3].iter().flat_map(|k| (2 * i + k).to_le_bytes()));
    }
    (vertices, indices)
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
