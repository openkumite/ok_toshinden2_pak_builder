use super::*;
use crate::fight::{Action, EDGE, Phase};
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
        s.rise_ticks = 28;
        for jump in &mut s.jumps {
            jump.contact = 46;
            jump.heights = (0..55).map(|t| 2. * (1. - ((t as f32 - 27.) / 27.).powi(2))).collect()
        }
        for (startup, damage) in
            [(9, 9), (14, 14), (21, 24), (18, 16), (19, 26), (12, 18), (12, 13), (11, 17), (17, 20)]
        {
            s.attacks.push(Move { clip: 0, startup, damage, reach: 1.58, path: vec![glam::Vec2::ZERO; 42] });
        }
        s
    };
    let mut f = Fight::new(mode, [mock(), mock()], Rules { button_guard: true, ..Rules::default() });
    f.phase = Phase::Play;
    f.players[0].pos.x = -0.6;
    f.players[1].pos.x = 0.6;
    f
}

#[test]
fn four_attacks_and_directional_defense() {
    use button::*;
    for (pad, damage) in [(1, 9), (2, 24), (4, 14), (8, 20), (3, 26), (DOWN | 4, 16)] {
        for i in 0..2 {
            for guard in [true, false] {
                let mut f = close(Mode::Versus);
                f.rules.button_guard = false;
                let mut held = [0u16; 2];
                held[i] = pad;
                let low = pad & DOWN != 0;
                if guard {
                    held[1 - i] = if i == 0 { RIGHT } else { LEFT } | if low { DOWN } else { 0 };
                }
                let mut events = vec![];
                for _ in 0..70 {
                    let event = f.tick(&pads(held[0], held[1]));
                    if event != Event::None {
                        events.push(event);
                    }
                }
                assert_eq!(events, [if guard { Event::Guard } else { Event::Hit }], "input {pad} side {i}");
                assert_eq!(f.players[1 - i].hp, if guard { 100 } else { 100 - damage });
            }
        }
    }
    let mut f = close(Mode::Versus);
    f.rules.button_guard = false;
    f.tick(&pads(LEFT, RIGHT));
    assert!(f.players[0].pos.x < -0.6 && f.players[1].pos.x > 0.6);
}

#[test]
fn custom_match_rules_survive_rounds_and_restarts() {
    let rules = Rules { seconds: 0, wins: 3, life: [50, 125], difficulty: 7, button_guard: false };
    let mut f = Fight::new(Mode::Versus, close(Mode::Versus).styles, rules);
    for _ in 0..6200 {
        f.tick(&Input::default());
    }
    assert_eq!(f.phase, Phase::Play);
    assert_eq!(f.players.map(|p| p.hp), rules.life);
    for win in 1..=3 {
        f.players[0].hp = 0;
        assert_eq!(f.tick(&Input::default()), Event::Finish(1));
        assert_eq!(f.finished(), win == 3);
        for _ in 0..240 {
            f.tick(&Input::default());
        }
        assert_eq!(f.wins, [0, win]);
        assert_eq!(f.rules, rules);
    }
    let mut f = Fight::new(Mode::Versus, f.styles, Rules { seconds: 99, ..rules });
    f.tick(&key(Key::Start));
    f.tick(&key(Key::Button(2)));
    assert_eq!(f.time, 99 * 60);
    assert_eq!(f.players.map(|p| p.hp), rules.life);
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
    assert_eq!(f.time, 60 * 60);
}

#[test]
fn knockback_can_decide_a_round_even_with_a_health_deficit() {
    use glam::Vec2;
    for axis in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
        for attacker in 0..2 {
            let mut f = close(Mode::Versus);
            let loser = 1 - attacker;
            f.players[attacker].pos = axis * (EDGE - 2.);
            f.players[loser].pos = axis * (EDGE - 0.8);
            f.players[attacker].hp = 10;
            let mut input = pads(0, 0);
            input.pads[attacker] = 8;
            let mut finishes = vec![];
            for _ in 0..80 {
                if let Event::Finish(i) = f.tick(&input) {
                    finishes.push(i);
                }
            }
            assert_eq!(finishes, [attacker]);
            assert_eq!(f.players[loser].hp, 76);
            assert_eq!(f.players[loser].action, Action::Fall);
            assert!(f.players[loser].lift() < 0.);
            assert_eq!(f.winner(), Some(attacker));
            assert_eq!(f.wins[attacker], 1);
            for _ in 0..200 {
                f.tick(&Input::default());
            }
            assert_eq!(f.round, 2);
            assert!(!f.ring_out());
            assert_eq!(f.players.map(|p| p.hp), [100; 2]);
        }
    }
}

#[test]
fn safe_edges_for_movement_guard_practice_and_flat_stage() {
    for (mode, ring, attack, defense) in [
        (Mode::Versus, true, 0, button::RIGHT),
        (Mode::Versus, true, 8, 4),
        (Mode::Practice, false, 8, 0),
        (Mode::Versus, false, 8, 0),
    ] {
        let mut f = close(mode);
        if mode == Mode::Practice {
            assert!(!f.ring_outs);
        }
        f.ring_outs = ring;
        f.players[0].pos.x = EDGE - 1.4;
        f.players[1].pos.x = EDGE - 0.2;
        for _ in 0..80 {
            f.tick(&pads(attack, defense));
            assert!(!f.ring_out());
            assert!(f.players[1].pos.x < EDGE);
        }
        assert!(f.players[1].near_edge());
        assert_eq!(f.phase, Phase::Play);
        assert_eq!(f.players[1].hp, if ring { 100 } else { 76 });
    }
}

#[test]
fn evasion_jump_arcs_and_single_airborne_contacts() {
    use button::*;
    for (pad, other, hp) in [(DOWN, 1, 100), (DOWN, 2, 86), (UP, DOWN | 2, 100), (TAG, 8, 100), (TARGET, 8, 100)] {
        let mut f = close(Mode::Versus);
        for _ in 0..80 {
            f.tick(&pads(pad, other));
        }
        assert_eq!(f.players[0].hp, hp, "input {pad} against {other}");
    }
    for (pad, damage) in [(1, 13), (2, 17)] {
        for guard in [0, 4] {
            let mut f = close(Mode::Versus);
            let mut contacts = 0;
            for tick in 0..90 {
                let event = f.tick(&pads(UP | pad, guard));
                if matches!(event, Event::Guard | Event::Hit) {
                    contacts += 1;
                }
                if tick == 27 {
                    assert!(f.players[0].height > 1.9);
                }
            }
            assert_eq!(contacts, 1);
            assert_eq!(f.players[0].height, 0.);
            assert_eq!(f.players[0].action, Action::Idle);
            assert_eq!(f.players[1].hp, if guard == 0 { 100 - damage } else { 100 });
        }
    }
}

#[test]
fn knockdown_recovery_and_hitstop_are_consistent() {
    let mut f = close(Mode::Versus);
    for _ in 0..22 {
        f.tick(&pads(8, 0));
    }
    assert_eq!(f.players[1].action, Action::Hit);
    let pos = f.players[1].pos;
    for _ in 0..8 {
        f.tick(&pads(0, 0));
    }
    assert_eq!(pos, f.players[1].pos);
    let mut seen = vec![];
    for _ in 0..75 {
        f.tick(&pads(0, 0));
        let action = f.players[1].action;
        if seen.last() != Some(&action) {
            seen.push(action);
        }
    }
    assert_eq!(seen, [Action::Hit, Action::Down, Action::Rise, Action::Idle]);
    assert_eq!(f.players[1].health_trail, 76);
    assert!((f.players[1].pos.x - pos.x - 1.35).abs() < 0.001);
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
        assert!(f.players.iter().all(|p| p.pos.abs().max_element() <= EDGE + 0.001));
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
    for k in [Key::Up, Key::Start, Key::Start, Key::Button(0)] {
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
        for attack in [
            Attack::Strike,
            Attack::Kick,
            Attack::Power,
            Attack::Sweep,
            Attack::Special,
            Attack::Dash,
            Attack::AirStrike,
            Attack::AirKick,
            Attack::HeavyKick,
        ] {
            let f = g.game.as_mut().unwrap();
            let m = f.styles[0].attack(attack);
            assert!(m.startup > 0 && usize::from(m.startup) < m.path.len());
            assert!(m.reach.is_finite() && m.path.iter().all(|p| p.is_finite()));
            f.players[0].action = Action::Attack(attack);
            f.players[0].frame = m.startup;
            g.draw(size)?;
        }
        for direction in [0, button::LEFT, button::RIGHT] {
            let mut f = Fight::new(Mode::Practice, g.game.as_ref().unwrap().styles.clone(), Rules::default());
            let start = f.players[0].pos.x;
            let mut top = 0.0f32;
            for _ in 0..100 {
                f.tick(&pads(button::UP | direction, 0));
                top = top.max(f.players[0].height);
            }
            assert!(top > 1. && f.players[0].height == 0., "Jump {id} {direction}");
            let travel = f.players[0].pos.x - start;
            match direction {
                button::LEFT => assert!(travel < -1.),
                button::RIGHT => assert!(travel > 1.),
                _ => assert!(travel.abs() < 0.001),
            }
        }
        let styles = &g.game.as_ref().unwrap().styles;
        if id == 0 {
            let mut retreat = Fight::new(Mode::Solo, styles.clone(), Rules { button_guard: true, ..Rules::default() });
            for _ in 0..1200 {
                if matches!(retreat.tick(&pads(button::LEFT, 0)), Event::Finish(_)) {
                    break;
                }
            }
            assert!(retreat.ring_out());
            assert_eq!(retreat.wins, [0, 1]);
            assert!(retreat.players[0].hp > 0);
        }
        let mut demo = Fight::new(Mode::Demo, styles.clone(), Rules::default());
        let mut ended = false;
        for _ in 0..18000 {
            let event = demo.tick(&Input::default());
            for player in demo.players {
                assert!(player.pos.is_finite() && player.height.is_finite());
                assert!(player.pos.abs().max_element() <= EDGE);
            }
            if event == Event::Leave {
                ended = true;
                break;
            }
        }
        assert!(ended && demo.finished(), "demo stalled for fighter {id}");
        for attack in [1, 2, 4, 8, button::DOWN | 4, button::DOWN | 2, button::RIGHT | 2] {
            let mut f = Fight::new(Mode::Practice, styles.clone(), Rules::default());
            f.players[0].pos.x = f.players[1].pos.x - 1.02;
            let mut hits = 0;
            for tick in 0..220 {
                if f.tick(&pads(if tick == 0 { attack } else { 0 }, 0)) == Event::Hit {
                    hits += 1;
                }
            }
            assert_eq!(hits, 1, "fighter {id} ground input {attack}");
        }
        for attack in [1, 4] {
            for press in [0, styles[0].jumps[1].heights.len() / 2] {
                let mut f = Fight::new(Mode::Practice, styles.clone(), Rules::default());
                let mut hits = 0;
                for tick in 0..100 {
                    let pad = if tick == 0 { button::UP | button::RIGHT } else { 0 };
                    if f.tick(&pads(pad | if tick == press { attack } else { 0 }, 0)) == Event::Hit {
                        hits += 1;
                    }
                }
                assert_eq!(hits, 1, "fighter {id} jumping attack {attack} at {press}");
            }
        }
        g.go(Page::Ending);
        g.music();
        g.draw(size)?;
    }
    assert_eq!(count, 3424);
    g.arena = COUNT;
    g.start(Mode::Versus)?;
    assert!(!g.game.as_ref().unwrap().ring_outs);
    g.draw(size)?;
    g.go(Page::Title);
    g.cursor = 0;
    for _ in 0..4 {
        g.tick(&key(Key::Down))?;
    }
    g.tick(&key(Key::Start))?;
    assert_eq!(g.page, Page::Options);
    g.draw(size)?;
    for k in [Key::Down, Key::Right, Key::Down, Key::Right, Key::Down, Key::Left, Key::Back] {
        g.tick(&key(k))?;
    }
    assert_eq!(g.page, Page::Title);
    for k in [Key::Up, Key::Up, Key::Start] {
        g.tick(&key(k))?;
    }
    assert_eq!(g.choice(), Choice::Versus);
    g.tick(&Input { keys: vec![(0, Key::Left), (1, Key::Down)], ..Default::default() })?;
    assert_eq!(g.picks.map(|p| p.id), [COUNT, 5]);
    g.draw(size)?;
    g.tick(&Input { keys: vec![(1, Key::Button(1)), (0, Key::Button(2))], ..Default::default() })?;
    assert_eq!(g.page, Page::Battle);
    assert!(g.picks[0].id < COUNT);
    assert_eq!(g.picks.map(|p| p.costume), [2, 1]);
    let f = g.game.as_ref().unwrap();
    assert_eq!((f.time, f.rules.wins, f.players[0].hp), (99 * 60, 3, 75));
    assert_eq!(f.mode, Mode::Versus);
    g.draw(size)?;
    g.options = Default::default();
    g.tick(&key(Key::Back))?;
    for k in [Key::Up, Key::Start, Key::Start] {
        g.tick(&key(k))?;
    }
    assert_eq!(g.choice(), Choice::Gauntlet);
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
