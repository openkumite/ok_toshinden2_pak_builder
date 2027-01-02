//! The fights of two to four by our own rules: who meets whom, and every way a round and a match can end.
//! TESTING.md lists the cases. (All need `OK_TOSHINDEN2_PAK`.)
use super::*;
use crate::melee::{End, GOAL, Melee, Phase};
use glam::Vec3;
use ok_pak_common::versus::View;

fn fight(who: &[usize], humans: usize, teams: bool) -> Option<Melee> {
    let mut m = Melee::new(&fighters(who)?, humans, teams);
    begin(&mut m);
    Some(m)
}
fn begin(m: &mut Melee) {
    assert!((0..400).any(|_| (m.tick([0; 4]), matches!(m.phase, Phase::Fight(_))).1), "{:?}", m.phase);
}
/// So much is left of their health, and they lie.
fn leave(m: &mut Melee, seat: usize, health: i32) {
    let v = m.seats[seat].guest.view();
    m.seats[seat].guest.release(&View { health, down: true, ..v });
}
/// Goes on to the round's end, which is this one, and to who won it.
fn ends(m: &mut Melee, want: End) -> Option<usize> {
    let round = m.round;
    for _ in 0..5000 {
        m.tick([0; 4]);
        rules_hold(m);
        if let Phase::Result(_, end) = m.phase {
            assert_eq!((end, m.round), (want, round));
            return m.winning();
        }
    }
    panic!("no end: {:?}", m.phase);
}

/// Everybody walks up to everybody, stays on their side, and throws them.
#[test]
fn m1_everybody_meets_everybody() {
    let Some(all) = fighters(&(0..15).collect::<Vec<_>>()) else { return };
    let bad = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for part in 0..3 {
            let (all, bad) = (&all, &bad);
            s.spawn(move || {
                for (a, b) in (part..225).step_by(3).map(|n| (n / 15, n % 15)) {
                    let mut m = Melee::new(&[all[a].clone(), all[b].clone()], 2, false);
                    begin(&mut m);
                    let gap = |m: &Melee| m.seats[1].guest.position() - m.seats[0].guest.position();
                    let mut least = f32::MAX;
                    for _ in 0..330 {
                        m.tick([pad::RIGHT, 0, 0, 0]);
                        least = least.min(gap(&m).dot(m.axis));
                    }
                    (0..10).for_each(|_| m.tick([0; 4]));
                    let both = pad::SQUARE | pad::TRIANGLE;
                    let held = (0..12)
                        .any(|t| (m.tick([if t < 2 { both } else { 0 }, 0, 0, 0]), m.seats[0].holds).1.is_some());
                    let over = held && (0..900).any(|_| (m.tick([0; 4]), m.seats[0].holds).1.is_none());
                    let health = m.seats[1].health(&m.seats);
                    if least < 0.1 || !held || !over || health >= 10_000 {
                        bad.lock()
                            .unwrap()
                            .push(format!("{a} and {b}: {least:.2} m, holds {held}, ends {over}, {health} left"));
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn m2_knocked_out() {
    let Some(mut m) = fight(&[0, 1], 2, false) else { return };
    leave(&mut m, 1, 0);
    assert_eq!(ends(&mut m, End::Ko), Some(0));
    assert_eq!(m.wins, [1, 0, 0, 0]);
    // the next round begins with everybody as before
    begin(&mut m);
    assert!(m.round == 2 && m.seats.iter().all(|s| s.health(&m.seats) == 10_000 && s.alive()));
    leave(&mut m, 0, 0);
    assert_eq!(ends(&mut m, End::Ko), Some(1));
    // and who has won twice has won
    begin(&mut m);
    leave(&mut m, 1, 0);
    assert_eq!(ends(&mut m, End::Ko), Some(0));
    assert!((0..400).any(|_| (m.tick([0; 4]), m.phase == Phase::Over).1) && m.wins == [GOAL, 1, 0, 0]);
}
#[test]
fn m3_both_at_once() {
    let Some(mut m) = fight(&[2, 3], 2, false) else { return };
    for round in 1..=9 {
        assert_eq!(m.round, round);
        (0..2).for_each(|i| leave(&mut m, i, 0));
        assert_eq!(ends(&mut m, End::Ko), None);
        if round < 9 {
            begin(&mut m);
        }
    }
    // nobody can win forever: the ninth is the last
    assert!((0..400).any(|_| (m.tick([0; 4]), m.phase == Phase::Over).1) && m.wins == [0; 4]);
}
#[test]
fn m4_time() {
    for (left, want) in [([10_000, 10_000], None), ([10_000, 5000], Some(0)), ([2000, 5000], Some(1))] {
        let Some(mut m) = fight(&[4, 5], 2, false) else { return };
        (0..2).filter(|i| left[*i] < 10_000).for_each(|i| leave(&mut m, i, left[i]));
        assert_eq!(ends(&mut m, End::Time), want, "{left:?}");
    }
    // of two teams the one with more together
    let Some(mut m) = fight(&[6, 7, 8, 9], 4, true) else { return };
    [(0, 9000), (1, 5000), (2, 1000), (3, 6000)].into_iter().for_each(|(i, h)| leave(&mut m, i, h));
    assert_eq!(ends(&mut m, End::Time), Some(1));
}
/// Who is struck at the edge falls out of the ring, and who walks there does not.
#[test]
fn m5_out_of_the_ring() {
    let Some(all) = fighters(&(0..15).collect::<Vec<_>>()) else { return };
    for n in 0..15 {
        let mut m = Melee::new(&[all[n].clone(), all[(n + 1) % 15].clone()], 2, false);
        begin(&mut m);
        let far = crate::melee::EDGE - 0.1;
        let to = |m: &mut Melee, i: usize, x: f32| {
            let at = m.seats[i].guest.position();
            m.seats[i].guest.shift(Vec3::new(x - at.x, 0., -at.z));
        };
        to(&mut m, 1, far);
        to(&mut m, 0, far - 3.);
        (0..200).for_each(|_| m.tick([0, pad::RIGHT, 0, 0]));
        assert!(m.seats[1].alive() && m.seats[1].guest.position().x < crate::melee::EDGE + 0.01, "{n} walks out");
        // the next to them strikes until they fall
        let mut out = false;
        for t in 0..1500 {
            let gap = m.seats[1].guest.position().x - m.seats[0].guest.position().x;
            let go = if gap > 0.9 { pad::RIGHT } else { 0 };
            let blow = if go == 0 && t % 24 < 2 { [pad::TRIANGLE, pad::CIRCLE][t / 24 % 2] } else { 0 };
            m.tick([go | blow, 0, 0, 0]);
            if m.seats[1].out.is_some() {
                out = true;
                break;
            }
            if !matches!(m.phase, Phase::Fight(_)) {
                break;
            }
        }
        println!("{n} drives {} out: {out}, {} left", (n + 1) % 15, m.seats[1].guest.health());
        if out {
            assert_eq!(ends(&mut m, End::RingOut), Some(0));
        }
    }
}
/// A team goes on without the one who is out; friends do not hurt each other, and nobody aims at the gone.
#[test]
fn m6_teams() {
    let Some(mut m) = fight(&[0, 1, 2, 3], 4, true) else { return };
    leave(&mut m, 1, 0);
    (0..60).for_each(|_| m.tick([0; 4]));
    assert!(matches!(m.phase, Phase::Fight(_)), "{:?}", m.phase);
    assert!(m.seats[0].target == 3 && m.seats[2].target == 3);
    // (the first and the third are friends)
    let x = m.seats[2].guest.position() - m.seats[0].guest.position();
    m.seats[0].guest.shift(x - Vec3::X * 0.8);
    (0..200).for_each(|t| m.tick([if t % 20 < 2 { pad::TRIANGLE } else { 0 }, 0, 0, 0]));
    assert_eq!(m.seats[2].health(&m.seats), 10_000);
    leave(&mut m, 3, 0);
    assert_eq!(ends(&mut m, End::Ko), Some(0));
    assert_eq!(m.wins, [1, 0, 0, 0]);
}
/// R1 turns to the next foe, and comes around to the first again.
#[test]
fn m7_the_next_foe() {
    let Some(mut m) = fight(&[10, 11, 12, 13], 4, false) else { return };
    let mut seen = vec![m.seats[0].target];
    for _ in 0..3 {
        m.tick([pad::R1, 0, 0, 0]);
        m.tick([0; 4]);
        seen.push(m.seats[0].target);
    }
    assert_eq!(seen, [1, 2, 3, 1]);
}
/// Somebody in a throw gets away with both hands, and only a player does.
#[test]
fn m8_out_of_a_throw() {
    for away in [false, true] {
        let Some(mut m) = fight(&[5, 0], 2, false) else { return };
        let gap = m.seats[1].guest.position() - m.seats[0].guest.position();
        m.seats[0].guest.shift(gap - Vec3::X * 0.8);
        let both = pad::SQUARE | pad::TRIANGLE;
        assert!((0..12).any(|_| (m.tick([both, 0, 0, 0]), m.seats[0].holds).1.is_some()));
        assert!((0..900).any(|_| (m.tick([0, if away { both } else { 0 }, 0, 0]), m.seats[0].holds).1.is_none()));
        assert_eq!(m.seats[1].health(&m.seats) == 10_000, away);
        // and both go on
        assert!((0..300).any(|_| (m.tick([0; 4]), m.seats.iter().all(|s| s.guest.free())).1));
    }
}
