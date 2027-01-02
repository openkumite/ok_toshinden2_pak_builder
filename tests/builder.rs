//! Exercise the shared CLI and the PakBuilder used by the WASI module.
use anyhow::Result;
use kumite_pak::Pak;
use ok_pak_common::builder::{Files, InputKind, PakBuilder, Source, Sources};
use ok_pak_common::cli::build_file;
use ok_toshinden2_pak_builder::{GAME, Toshinden2};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::BufReader,
    path::Path,
    sync::atomic::AtomicU64,
};

fn build(game: &str, disc: Option<&Path>, out: &Path, stop: bool, skip: &[&str]) -> Result<()> {
    let mut from = Sources::new();
    if let Some(image) = disc {
        from.insert(
            GAME.id.into(),
            Source { files: Files::at(image, InputKind::Image)?, skip: skip.iter().map(|s| s.to_string()).collect() },
        );
    }
    build_file(&Toshinden2, game, &from, out, &|_| {}, &|| stop, &AtomicU64::default())
}

#[test]
fn advertises_one_disc_and_embeds_the_sdk_game() {
    let [game] = Toshinden2.games() else { panic!("one game") };
    let [disc] = game.inputs else { panic!("one disc") };
    assert_eq!((game.id, disc.id, disc.required, disc.kind), ("toshinden2", "toshinden2", true, InputKind::Image));
    assert_eq!(game.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(game.data, 4);
    assert_eq!(disc.optional.iter().map(|p| p.id).collect::<Vec<_>>(), ["fights", "music", "endings", "movies"]);
    assert_eq!(
        i64::from(toshinden2_pak::FORMAT),
        ok_toshinden2_converter::pack::FORMAT,
        "the game plays what is built"
    );
    let wasm = Toshinden2.logic();
    assert!(wasm.starts_with(b"\0asm"));
    for name in ["kumite_api", "kumite_start", "kumite_tick", "kumite_draw"] {
        assert!(wasm.windows(name.len()).any(|w| w == name.as_bytes()));
    }
}

#[test]
fn errors_preserve_a_finished_pak_and_clean_work_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path().join("game.pak");
    let image = dir.path().join("one.cue");
    fs::write(&out, b"previous pak")?;
    fs::write(dir.path().join("disk.bin"), [0; 2352 * 20])?;
    fs::write(&image, "FILE \"disk.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n")?;
    for (id, disc, stop, why) in [
        ("other", None, false, "no game"),
        (GAME.id, None, false, "disc is missing"),
        (GAME.id, Some(image.as_path()), true, "cancelled"),
        (GAME.id, Some(image.as_path()), false, "CD tracks"),
    ] {
        let e = build(id, disc, &out, stop, &[]).unwrap_err();
        assert!(format!("{e:#}").contains(why), "{e:#}");
        assert_eq!(fs::read(&out)?, b"previous pak");
        assert!(!out.with_extension("part").exists() && !out.with_extension("work").exists());
    }
    // Omitting music permits a data-only image but still requires a real USA disc.
    let error = build(GAME.id, Some(&image), &out, false, &["music"]).unwrap_err();
    assert!(!error.to_string().contains("CD tracks"));
    assert_eq!(fs::read(out)?, b"previous pak");
    Ok(())
}

/// Every file an entry of the index names.
fn files(item: &Value, all: &mut std::collections::BTreeSet<String>) {
    match item {
        Value::String(s) if s.contains('/') && s.rsplit('/').next().is_some_and(|n| n.contains('.')) => {
            all.insert(format!("assets/{s}"));
        }
        Value::Array(list) => list.iter().for_each(|v| files(v, all)),
        Value::Object(map) => map.iter().filter(|(k, _)| *k != "name").for_each(|(_, v)| files(v, all)),
        _ => {}
    }
}

fn verify(path: &Path, music: bool, endings: bool, movies: bool, fights: bool) -> Result<()> {
    let mut pak = Pak::open(BufReader::new(File::open(path)?))?;
    pak.verify()?;
    assert_eq!(pak.manifest().id, GAME.id);
    assert_eq!(pak.manifest().version, GAME.version);
    assert_eq!(pak.manifest().data, GAME.data);
    assert_eq!(pak.logic()?, Toshinden2.logic());
    let index: Value = serde_json::from_slice(&pak.read("assets/manifest.json")?)?;
    assert_eq!(index["source"], "SLUS-00220");
    assert_eq!(index["pack"], GAME.id);
    let names = pak.names()?;
    let list = |key: &str| index[key].as_array().unwrap();
    assert_eq!(list("disc").len(), 276);
    assert!(list("disc").iter().any(|f| f["name"] == "SLUS_00.220"));
    assert_eq!(list("music").len(), if music { 17 } else { 0 });
    assert_eq!(list("endings").len(), if endings { 15 } else { 0 });
    assert_eq!(list("movies").len(), usize::from(movies));
    assert_eq!([list("fighters").len(), list("arenas").len()], if fights { [15, 16] } else { [0; 2] });
    // The converter's paths are relative to assets/. Check in both directions
    // so a skipped part cannot leave either an orphan or a dangling entry.
    let mut expected = std::collections::BTreeSet::new();
    for category in ok_toshinden2_converter::pack::LISTS {
        // (the arenas' skies are in their models, too)
        list(category).iter().for_each(|item| files(item, &mut expected));
    }
    for name in &names {
        if matches!(name.as_str(), "manifest.json" | "logic.wasm" | "assets/manifest.json") {
            continue;
        }
        assert!(expected.remove(name), "Unexpected pak entry {name}");
        if name.starts_with("assets/disc/") {
            continue;
        }
        let magic: &[u8] = match name.rsplit('.').next().unwrap() {
            "avi" => b"RIFF",
            "flac" => b"fLaC",
            "wav" => b"RIFF",
            "glb" => b"glTF",
            "png" => b"\x89PNG",
            _ => panic!("Unexpected file {name}"),
        };
        assert_eq!(pak.read_part(name, 0, 4)?, magic, "{name}");
    }
    assert!(expected.is_empty(), "Missing assets {expected:?}");
    Ok(())
}

#[test]
fn whole_disc_and_optional_parts() -> Result<()> {
    let Some(disc) = std::env::var_os("TOSHINDEN2_DISC") else { return Ok(()) };
    let temp = tempfile::tempdir()?;
    let out = temp.path().join("game.pak");
    for skip in [&[][..], &["music", "movies", "endings", "fights"]] {
        build(GAME.id, Some(Path::new(&disc)), &out, false, skip)?;
        verify(
            &out,
            !skip.contains(&"music"),
            !skip.contains(&"endings"),
            !skip.contains(&"movies"),
            !skip.contains(&"fights"),
        )?;
    }
    Ok(())
}

#[test]
fn module_matches_builder() -> Result<()> {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_BUILDER") else { return Ok(()) };
    let mut file = File::open(path)?;
    let info: Value = serde_json::from_slice(&kumite_pak::builder::manifest(&mut file)?)?;
    assert_eq!(info["id"], GAME.id);
    assert_eq!(info["version"], GAME.version);
    assert_eq!(info["games"], serde_json::to_value(Toshinden2.games())?);
    let module = kumite_pak::builder::code(file)?;
    for name in ["kumite_builder_api", "kumite_alloc", "kumite_build", "kumite_update", "kumite_old_saves"] {
        assert!(module.windows(name.len()).any(|w| w == name.as_bytes()));
    }
    Ok(())
}

#[test]
fn render_with_openkumite() -> Result<()> {
    let (Some(engine), Some(pak)) = (std::env::var_os("OPENKUMITE"), std::env::var_os("OK_TOSHINDEN2_PAK")) else {
        return Ok(());
    };
    let temp = tempfile::tempdir()?;
    let render = |ticks: &str, pads: &str| -> Result<Vec<u8>> {
        let path = temp.path().join(format!("{ticks}.png"));
        let result = std::process::Command::new(&engine)
            .arg(&pak)
            .args(["--size", "800x600", "--frames", ticks, "--pads", pads, "--shot"])
            .arg(&path)
            .env("OPENKUMITE_SAVE_DIR", temp.path())
            .output()?;
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let bytes = fs::read(path)?;
        assert!(bytes.starts_with(b"\x89PNG") && bytes.len() > 10000);
        Ok(bytes)
    };
    let logo = render("200", "0")?;
    let movie = render("400", "0")?;
    // Cross skips the opening, then goes through the title and the selection
    let game = "0,0,0,4,0,0,4,0,0,4,0,0,4,0,4,0,0,0,0,0,0";
    let title = render("300", game)?;
    let select = render("500", game)?;
    let fight = render("1230", game)?;
    let kick = render("1290", &format!("{game},4"))?;
    let all = [logo, movie, title, select, fight, kick];
    assert!((1..all.len()).all(|i| !all[..i].contains(&all[i])));
    Ok(())
}
