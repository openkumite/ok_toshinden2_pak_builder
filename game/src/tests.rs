use super::*;
use crate::fight::{Action, CLOCK, Phase, RADIUS};
use crate::moves::{Attack, Move, Style};
use sdk::Call;
use std::{fs::File, io::BufReader};

fn key(k: Key) -> Input {
    Input { keys: vec![(0, k)], ..Default::default() }
}
fn pads(a: u16, b: u16) -> Input {
    Input { pads: [a, b, 0, 0], ..Default::default() }
}
fn close(mode: Mode) -> Fight {
    let mock = || {
        let mut s = Style::default();
        for (startup, damage) in [(9, 9), (14, 14), (21, 24), (18, 16), (19, 26), (12, 18)] {
            s.attacks.push(Move { clip: 0, startup, damage, reach: 1.58, path: vec![glam::Vec2::ZERO; 42] });
        }
        s
    };
    let mut f = Fight::new(mode, [mock(), mock()]);
    f.phase = Phase::Play;
    f.players[0].pos.x = -0.6;
    f.players[1].pos.x = 0.6;
    f
}

#[test]
fn single_contacts_trades_and_guard_heights() {
    let hit = |a, b| {
        let mut f = close(Mode::Versus);
        for _ in 0..70 {
            f.tick(&pads(a, b));
        }
        f.players.map(|p| p.hp)
    };
    assert_eq!(hit(1, 1), [91, 91]);
    assert_eq!(hit(8, 4), [100, 100]);
    assert_eq!(hit(button::DOWN | 2, 4), [100, 84]);
    assert_eq!(hit(button::DOWN | 2, button::DOWN | 4), [100, 100]);
    assert_eq!(hit(2, button::DOWN | 4), [100, 86]);
    assert_eq!(hit(3, 0), [100, 74]);
    assert_eq!(hit(0, button::LEFT | 8), [82, 100]);
    assert_eq!(hit(8, button::UP), [100, 100]);
}
#[test]
fn practice_heals_and_pause_stops_time() {
    let mut f = close(Mode::Practice);
    for _ in 0..32 {
        f.tick(&pads(2, 8));
    }
    assert_eq!(f.players.map(|p| p.hp), [100, 86]);
    f.tick(&key(Key::Start));
    let ticks = f.ticks;
    for _ in 0..180 {
        f.tick(&Input::default());
    }
    assert_eq!(f.ticks, ticks);
    f.tick(&key(Key::Start));
    for _ in 0..180 {
        f.tick(&Input::default());
    }
    assert_eq!(f.players[1].hp, 100);
    assert_eq!(f.time, CLOCK);
}
#[test]
fn knockout_timeout_and_match_progression() {
    let mut f = close(Mode::Versus);
    f.players[1].hp = 1;
    for _ in 0..16 {
        f.tick(&pads(1, 0));
    }
    assert_eq!(f.wins, [1, 0]);
    assert_eq!(f.players[1].action, Action::Down);
    for _ in 0..250 {
        f.tick(&Input::default());
    }
    assert_eq!((f.round, f.phase), (2, Phase::Play));
    f.time = 1;
    f.players[1].hp = 99;
    assert_eq!(f.tick(&Input::default()), Event::Finish(0));
    assert!(f.finished());
    for _ in 0..46 {
        f.tick(&Input::default());
    }
    assert_eq!(f.tick(&key(Key::Start)), Event::Continue);
}
#[test]
fn demo_finishes_and_allows_takeover() {
    let mut f = close(Mode::Demo);
    f.tick(&key(Key::Start));
    assert_eq!(f.mode, Mode::Solo);
    let mut f = close(Mode::Demo);
    for _ in 0..18000 {
        if f.tick(&Input::default()) == Event::Leave {
            break;
        }
        assert!(f.players.iter().all(|p| p.pos.length() <= RADIUS + 0.001));
    }
    assert!(f.finished());
}
#[test]
fn menu_wraps_in_both_directions() {
    assert_eq!(cycle(0, -1, COUNT), COUNT - 1);
    assert_eq!(cycle(12, 5, COUNT), 2);
    assert_eq!(cycle(2, -5, COUNT), 12);
}

#[test]
fn load_every_fighter_costume_motion_and_arena() -> Result<()> {
    let Some(path) = std::env::var_os("OK_TOSHINDEN2_PAK") else { return Ok(()) };
    let mut pak = kumite_pak::Pak::open(BufReader::new(File::open(path)?))?;
    sdk::set_handler(move |call| match call {
        Call::FileSize(name) => postcard::to_allocvec(&pak.size(name)?).ok(),
        Call::FileRead { path, from, len } => pak.read_part(path, from, len).ok(),
        Call::Scene(Some(s)) => {
            assert!(s.eye.iter().chain(&s.target).all(|x| x.is_finite()));
            assert!(!s.meshes.is_empty());
            Some(vec![])
        }
        Call::MeshMove { vertices, .. } => {
            assert!(vertices.as_chunks::<4>().0.iter().all(|v| f32::from_le_bytes(*v).is_finite()));
            Some(vec![])
        }
        Call::MusicFile(m) => {
            assert!(pak.size(m.path).is_some());
            Some(vec![])
        }
        Call::Exit(e) | Call::Log(e) => panic!("{e}"),
        _ => Some(vec![]),
    });
    let mut g = Toshinden::open()?;
    let size = [960., 640.];
    g.draw(size)?;
    for k in [Key::Start, Key::Up, Key::Start, Key::Start, Key::Button(0)] {
        g.tick(&key(k))?;
    }
    assert_eq!(g.page, Page::Gallery);
    assert_eq!(g.clip + 1, g.data.fighters[0].clips.len());
    g.draw(size)?;
    let mut count = 0;
    for id in 0..COUNT {
        g.arena = id;
        g.picks[1] = Pick { id: (id + 1) % COUNT, costume: 0 };
        g.go(Page::Gallery);
        g.clip = 0;
        for costume in 0..4 {
            g.picks[0] = Pick { id, costume };
            g.draw(size)?;
        }
        for i in 0..g.data.fighters[id].clips.len() {
            g.clip = i;
            g.clock = g.data.fighters[id].clips[i].frames;
            g.draw(size)?;
            count += 1;
        }
        g.start(Mode::Versus)?;
        for attack in [Attack::Strike, Attack::Kick, Attack::Power, Attack::Sweep, Attack::Special, Attack::Dash] {
            let f = g.game.as_mut().unwrap();
            let m = f.styles[0].attack(attack);
            assert!(m.startup > 0 && usize::from(m.startup) < m.path.len());
            assert!(m.reach.is_finite() && m.path.iter().all(|p| p.is_finite()));
            f.players[0].action = Action::Attack(attack);
            f.players[0].frame = m.startup;
            g.draw(size)?;
        }
        g.go(Page::Ending);
        g.music();
        g.draw(size)?;
    }
    assert_eq!(count, 3424);
    g.bout = 0;
    g.start(Mode::Arcade)?;
    let mut seen = std::collections::BTreeSet::new();
    for _ in 1..COUNT {
        assert_ne!(g.picks[0].id, g.picks[1].id);
        assert!(seen.insert(g.picks[1].id));
        let f = g.game.as_mut().unwrap();
        f.phase = Phase::Result(90);
        f.wins = [2, 0];
        g.tick(&key(Key::Start))?;
    }
    assert_eq!(g.page, Page::Ending);
    g.tick(&key(Key::Start))?;
    g.tick(&key(Key::Button(3)))?;
    g.tick(&key(Key::Start))?;
    g.tick(&key(Key::Down))?;
    g.tick(&key(Key::Start))?;
    assert_eq!(g.page, Page::Select(0));
    Ok(())
}
