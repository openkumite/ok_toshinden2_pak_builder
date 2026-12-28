//! Runs the disc's own program: its menus, fights, opponents, camera, drawing lists and sound driver are the original's.
//! Only what it asked the console for is done here ([`console`]), and shown and played by the engine.
mod console;
mod cpu;
mod gpu;
mod movie;
mod spu;

use anyhow::{Context, Result, ensure};
use console::{Console, Disc, Tune, pad};
use kumite_sdk::{self as sdk, Draw, Game, Input, Key, MusicFile, button};
use movie::Movie;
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
    seconds: f64,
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
}

/// The first sector of the audio tracks, and of the endings' streams.
const AUDIO: u32 = 75 * 1200;
const ENDINGS: [u32; 2] = [75 * 1000, 75 * 1100];
/// Seconds of silence before a track.
const GAP: u32 = 2;
const TRACKS: usize = 17;

/// The disc as the program sees it: its files in a row, each from a new sector on.
struct Files {
    list: Vec<(Raw, u32)>,
    tracks: Vec<u32>,
}
impl Files {
    fn new(data: &Catalog) -> Self {
        // each from the end of the one before
        let row = |mut at: u32, sizes: &mut dyn Iterator<Item = u32>| -> Vec<u32> {
            let mut starts = vec![at];
            starts.extend(sizes.map(|n| {
                at += n;
                at
            }));
            starts
        };
        let starts = row(200, &mut data.disc.iter().map(|f| f.size.div_ceil(2048)));
        let list = data.disc.iter().cloned().zip(starts).collect();
        // (a pak without the music keeps the tracks' places)
        let seconds = |i: usize| data.music.get(i).map_or(180, |m| m.seconds.ceil() as u32);
        let tracks = row(AUDIO, &mut (0..TRACKS).map(|i| 75 * (seconds(i) + GAP)));
        Self { list, tracks }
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
    fn tracks(&self) -> &[u32] {
        &self.tracks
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

mod mode {
    pub const AT: u32 = 0x1f80_000e;
    pub const PAUSED: u32 = 0x1f80_0014;
    pub const TITLE: u16 = 0x50;
    pub const FIGHT: u16 = 0x4000;
}

struct Toshinden {
    data: Catalog,
    program: Vec<u8>,
    console: Console,
    movie: Option<Movie>,
    size: [f32; 2],
    stream: sdk::Stream,
    rate: Rate,
    /// What the engine plays, from which beat on, and how loud.
    tune: Option<(Tune, u32)>,
    gain: f32,
    /// The buttons that skipped the opening are still held: the title must not take them.
    held: bool,
    /// Beats left of the press that pauses a fight nobody looks at.
    pause: u8,
}
impl Toshinden {
    fn open() -> Result<Self> {
        let data: Catalog = serde_json::from_slice(&read("manifest.json")?).context("Please rebuild the pak")?;
        ensure!(
            data.pack == "toshinden2" && data.format == 2 && data.source == "SLUS-00220",
            "Please rebuild the pak from the USA disc"
        );
        let movie = data.movies.first().map(|m| Movie::open(&format!("assets/{}", m.file))).transpose()?;
        let program = read("disc/SLUS_00.220")?;
        // the program mixes the music and the effects itself
        sdk::levels(1., 1., false, (1., 0));
        let console = Console::new(&program, Box::new(Files::new(&data)), movie.as_ref().map_or(0, Movie::beats))?;
        Ok(Self {
            data,
            program,
            console,
            movie,
            size: [0.; 2],
            stream: sdk::stream(&[]),
            rate: Rate::default(),
            tune: None,
            gain: 0.,
            held: false,
            pause: 0,
        })
    }
    fn mode(&self) -> u16 {
        self.console.cpu().u16(mode::AT)
    }
    /// The console's reset button, up to the title.
    fn reset(&mut self) -> Result<()> {
        self.console = Console::new(&self.program, Box::new(Files::new(&self.data)), 0)?;
        self.open_title()
    }
    /// Through the opening at once.
    fn open_title(&mut self) -> Result<()> {
        self.console.skip_movie();
        self.held = true;
        for _ in 0..1200 {
            if self.mode() == mode::TITLE {
                break;
            }
            self.console.beat([0; 2], &mut [])?;
        }
        Ok(())
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        if input.keys.iter().any(|(_, k)| *k == Key::Back) {
            if matches!(self.mode() & !8, 0 | mode::TITLE) {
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
        let was = self.console.movie();
        // any button skips the logos and the movie
        self.held &= pads != [0; 2];
        if self.mode() & !8 == 0 && pads != [0; 2] && !self.held {
            self.open_title()?;
        }
        if self.held {
            pads = [0; 2];
        }
        let (wanted, step) = (self.stream.wanted.min(9600), 44_100. / f64::from(self.stream.rate.max(1)));
        let console = &mut self.console;
        let mix = self.rate.turn(step, wanted as usize, |sound| console.beat(pads, sound))?;
        self.stream = sdk::stream(&mix);
        // loading takes only the time the computer needs
        for _ in 0..600 {
            if !self.console.loads() {
                break;
            }
            self.console.beat(pads, &mut [])?;
        }
        // two on one keyboard
        match self.mode() {
            0x130 | 0x4220 => sdk::share_keyboard(true),
            mode::TITLE | 0x110 | 0x120 | 0x4200 | 0x4210 => sdk::share_keyboard(false),
            _ => {}
        }
        self.music(was);
        Ok(())
    }
    /// The engine plays the disc's tracks and streams.
    fn music(&mut self, was: Option<u32>) {
        let play = |file: &str, gain: f32| {
            let path = format!("assets/{file}");
            sdk::music_file(Some(MusicFile { path: &path, gain, looped: false, start: 0., loop_at: 0. }));
        };
        match (was, self.console.movie()) {
            (None, Some(_)) => {
                if let Some(m) = self.data.movies.first() {
                    play(&m.sound, 1.);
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
            play(&a.file, gain);
        }
    }
    fn draw(&mut self, size: [f32; 2]) -> Result<()> {
        let resized = size != self.size;
        self.size = size;
        // 4:3 in the middle
        let (w, h) = (size[0].min(size[1] * 4. / 3.), size[1].min(size[0] * 0.75));
        let texture = if let (Some(beat), Some(movie)) = (self.console.movie(), &mut self.movie) {
            movie.show(beat)?;
            movie::TEXTURE
        } else {
            if self.console.drawn() || resized {
                let ([wide, high], rgba) = self.console.gpu().picture();
                let times = |room: f32, pixels: usize, most: f32| (room * sdk::scale() / pixels as f32).clamp(1., most);
                let by = [times(w, wide, 2.) as usize, times(h, high, 4.) as usize];
                let size = [wide * by[0], high * by[1]].map(|v| v as u32);
                ensure!(sdk::texture(SCREEN, size, true, &enlarge(&rgba, wide, by)), "Cannot show the picture");
            }
            SCREEN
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

/// The texture of the console's screen.
const SCREEN: u32 = movie::TEXTURE + 1;

/// Every pixel this many times across and down: the window's smoothing then only softens the pixels' edges.
fn enlarge(rgba: &[u8], wide: usize, [across, down]: [usize; 2]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() * across * down);
    for row in rgba.chunks(wide * 4) {
        let start = out.len();
        row.as_chunks::<4>().0.iter().for_each(|p| (0..across).for_each(|_| out.extend(p)));
        let end = out.len();
        (1..down).for_each(|_| out.extend_from_within(start..end));
    }
    out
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
