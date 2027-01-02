//! The CLI and the installable module share this disc-to-pak path.
use anyhow::{Result, ensure};
use ok_pak_common::builder::{Game, Input, InputKind, Job, Out, Pak, PakBuilder, Part, Renamed, Sources, Vfs};
use ok_toshinden2_converter::{disc, fighter, pack};

const LOGIC: &[u8] = include_bytes!("../logic/toshinden2.wasm");
const TITLE: &str = "Battle Arena Toshinden 2";
pub const GAME: Game = Game {
    id: pack::KIND,
    name: TITLE,
    version: env!("CARGO_PKG_VERSION"),
    data: 5,
    stage: Some("ALPHA"),
    inputs: &[Input {
        id: pack::KIND,
        name: TITLE,
        about: "PlayStation, USA (SLUS-00220). The original game: its own program, menus, fights and endings.",
        choose: "Choose the .cue with its .bin tracks beside it, a .chd, or a .zip or .7z of the disc.",
        required: true,
        kind: InputKind::Image,
        types: &[],
        bytes: 809_000_000,
        optional: &[
            Part { id: "fights", name: "Fights of three and four", bytes: 213_000_000 },
            Part { id: "music", name: "CD music", bytes: 436_000_000 },
            Part { id: "endings", name: "Ending audio", bytes: 81_000_000 },
            Part { id: "movies", name: "Opening movie", bytes: 63_000_000 },
        ],
    }],
};

/// Banks of sounds that only the program plays, and their folders.
const SONGS: [(&str, &str); 3] =
    [("music", "sounds/music/"), ("continue", "sounds/continue/"), ("name", "sounds/name/")];

pub struct Toshinden2;

impl PakBuilder for Toshinden2 {
    fn games(&self) -> &'static [Game] {
        &[GAME]
    }
    fn logic(&self) -> &'static [u8] {
        LOGIC
    }
    fn build(&self, game: &str, from: &Sources, job: &Job, out: &mut dyn Out) -> Result<()> {
        ensure!(game == GAME.id, "no game {game}");
        job.go()?;
        let mut image = job.disc(from, game)?;
        let skip = |part: &str| from.get(game).is_some_and(|s| s.skip.iter().any(|v| v == part));
        if skip("music") {
            image.tracks.retain(|t| !t.audio);
        } else {
            ensure!(
                image.tracks.iter().filter(|t| t.audio && !t.is_empty()).map(|t| t.number).eq(2..=18),
                "The USA disc needs CD tracks 02–18. Choose the complete image or leave out CD music."
            );
        }
        // The converter writes relative paths. Stage its parallel writes before
        // Pak::take orders the files and adds the single assets/ prefix.
        let files = job.folder(game);
        let (movies, endings, fights) = (!skip("movies"), !skip("endings"), !skip("fights"));
        let dest = Renamed {
            to: &files,
            name: &|path| {
                // the program brings its own of everything; these are for the fights of more than two
                let more = [
                    "models/fighters/",
                    "models/arenas/",
                    "textures/fighters/",
                    "textures/arenas/",
                    "textures/effects/",
                    "sounds/",
                ];
                let starts = |list: &[&str]| list.iter().any(|p| path.starts_with(p));
                let more = fights && starts(&more) && !starts(&SONGS.map(|s| s.1));
                if !(more || starts(&["disc/", "music/", "movies/"]))
                    || (!movies && path.starts_with("movies/"))
                    || (!endings && path.starts_with("music/ending_"))
                {
                    return None;
                }
                Some(path.to_owned())
            },
        };
        (job.log)("[toshinden2] Converting the PlayStation disc");
        let mut index = pack::convert(&job.ctx(&dest), &image)?;
        ensure!(index["source"] == disc::PRODUCT && index["format"] == pack::FORMAT, "Unsupported converter format");
        let roster = index["fighters"].as_array().ok_or_else(|| anyhow::anyhow!("Missing roster"))?;
        ensure!(roster.len() == fighter::FIGHTERS.len(), "Incomplete roster");
        for (f, (id, _)) in roster.iter().zip(fighter::FIGHTERS) {
            ensure!(
                f["id"] == id
                    && f["costumes"] == 4
                    && f["failed"].as_array().is_some_and(Vec::is_empty)
                    && f["clips"].as_array().is_some_and(|c| !c.is_empty()),
                "Incomplete fighter {id}"
            );
        }
        for list in pack::LISTS {
            if !match list {
                "movies" => movies,
                "fighters" | "arenas" | "sounds" => fights,
                "endings" => endings,
                _ => matches!(list, "disc" | "music"),
            } {
                index[list] = serde_json::json!([]);
            }
        }
        if let Some(banks) = index["sounds"].as_array_mut() {
            banks.retain(|b| !SONGS.iter().any(|s| b["bank"] == s.0));
        }
        files.write("manifest.json", &serde_json::to_vec(&index)?)?;
        (job.log)("[toshinden2] Writing the OpenKumite pak");
        let pak = Pak::new(&GAME, LOGIC, job, out)?;
        pak.take(&files)?;
        pak.finish()
    }
}
