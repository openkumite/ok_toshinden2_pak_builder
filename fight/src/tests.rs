use super::*;
use crate::{
    Manifest,
    moves::{Class, DESPERATE},
};
use ok_pak_common::{
    rig::Joint,
    versus::{body_overlap, contacts},
};

fn step(g: &mut [Guest; 2], pads: [Pad; 2]) {
    let seen = [g[0].view(), g[1].view()];
    for i in 0..2 {
        g[i].step(pads[i], &seen[1 - i], Vec3::X, Phase::Fight);
    }
    let seen = [g[0].view(), g[1].view()];
    for h in contacts([&seen[0], &seen[1]]) {
        g[h.attacker].connected(&h);
        g[1 - h.attacker].hit(&h, &seen[h.attacker]);
    }
    // (from the first to the other, as in a match)
    let to = flat(g[1].at - g[0].at).normalize_or(Vec3::X);
    let by = to * body_overlap(&g[0].body(), &g[1].body(), to) / 2.;
    g[0].shift(-by);
    g[1].shift(by);
}
fn place(g: &mut [Guest; 2], apart: f32) {
    let at = [Vec3::X * -apart / 2., Vec3::X * apart / 2.];
    (0..2).for_each(|i| g[i].reset(at[i], at[1 - i]));
    step(g, [pad(0); 2]);
}
fn pad(buttons: u8) -> Pad {
    Pad { buttons, ..Pad::default() }
}
/// Lets a throw go on to its end; how it left the other.
fn throws(g: &mut [Guest; 2], escape: bool, who: &str) -> View {
    let other = g[1].view();
    g[0].begin_grab(&other);
    let long = (0..900).find(|_| {
        let over = g[0].step_grab(escape);
        assert!(g[0].partner_pose().iter().chain(&g[0].matrices()).all(|m| m.is_finite()), "{who}");
        over
    });
    assert!(long.is_some(), "{who}: a throw without an end");
    let v = g[0].victim();
    g[1].release(&v);
    v
}

/// `TOSHINDEN2_ASSETS`: the pack's folder. Everybody stands, strikes, throws, falls and wins.
#[test]
fn everybody_fights() {
    let Some(root) = std::env::var_os("TOSHINDEN2_ASSETS") else { return };
    everybody(root.as_ref(), fights);
}
/// Every command, pressed on a pad as a player does, and from either side.
#[test]
fn everybody_obeys_the_pad() {
    let Some(root) = std::env::var_os("TOSHINDEN2_ASSETS") else { return };
    everybody(root.as_ref(), obeys);
}
fn everybody(root: &std::path::Path, run: fn(&std::path::Path, &Manifest, usize) -> Vec<String>) {
    let all: &Manifest = &serde_json::from_slice(&std::fs::read(root.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(all.fighters.len(), 15);
    let bad: Vec<String> = std::thread::scope(|scope| {
        let each: Vec<_> = (0..15).map(|n| scope.spawn(move || run(root, all, n))).collect();
        each.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// A direction of the numbers' block, as it is for who looks to the right, or else to the left.
fn way(dir: u8, right: bool) -> Pad {
    let (ahead, back) = (matches!(dir, 3 | 6 | 9), matches!(dir, 1 | 4 | 7));
    let (right, left) = if right { (ahead, back) } else { (back, ahead) };
    Pad { left, right, up: dir > 6, down: dir < 4, ..pad(0) }
}
fn obeys(root: &std::path::Path, all: &Manifest, n: usize) -> Vec<String> {
    let mut bad = vec![];
    let id = all.fighters[n].id.as_str();
    let file = std::fs::read(root.join(&all.fighters[n].file)).unwrap();
    let data = Arc::new(Fighter::read(all, n, &file).unwrap());
    let me = Guest::load(Arc::clone(&data));
    for right in [true, false] {
        // (the one who is told is the first; the other stands to their right, or to their left)
        let far = |apart: f32| {
            let mut g = [me.clone(), me.clone()];
            place(&mut g, if right { apart } else { -apart });
            (0..20).for_each(|_| step(&mut g, [pad(0); 2]));
            g
        };
        let side = if right { "to the right" } else { "to the left" };
        for m in &data.book.moves {
            for (strong, pace) in [(false, 3), (true, 3), (false, 2), (true, 5)] {
                let mut g = far(2.4);
                match m.class {
                    Class::Super => g[0].power = 1.,
                    Class::Desperate => g[0].health = DESPERATE,
                    Class::Special => {}
                }
                if m.air {
                    // (a jump straight up, and the command in the air)
                    (0..4).for_each(|_| step(&mut g, [way(8, right), pad(0)]));
                    (0..60).find(|_| (step(&mut g, [pad(0); 2]), g[0].flight.is_some()).1);
                }
                for dir in m.way {
                    (0..pace).for_each(|_| step(&mut g, [way(*dir, right), pad(0)]));
                }
                let button = 1 << (2 * u8::from(m.kick) + u8::from(strong));
                let last = way(*m.way.last().unwrap(), right);
                step(&mut g, [Pad { buttons: button, ..last }, pad(0)]);
                let want = m.clips[usize::from(strong)];
                if g[0].clip != want {
                    bad.push(format!(
                        "{id} {side}: {:?}{} at {pace} in the air {} is {} and not {want}",
                        m.way,
                        if m.kick { "K" } else { "W" },
                        m.air,
                        g[0].motion()
                    ));
                }
                if m.class == Class::Super && g[0].power > 0. {
                    bad.push(format!("{id}: {want} costs nothing"));
                }
            }
        }
        // the great ones only when they may
        for m in data.book.moves.iter().filter(|m| m.class != Class::Special) {
            let mut g = far(2.4);
            for dir in m.way {
                (0..3).for_each(|_| step(&mut g, [way(*dir, right), pad(0)]));
            }
            step(&mut g, [pad(1 << (2 * u8::from(m.kick))), pad(0)]);
            if m.clips.contains(&g[0].clip) {
                bad.push(format!("{id}: {} without what it needs", g[0].motion()));
            }
        }
        // each button, near and far, standing and crouching
        for (gap, far_off) in [(0.8, false), (3., true)] {
            for button in 0..4 {
                for low in [false, true] {
                    let mut g = far(gap);
                    (0..8).for_each(|_| step(&mut g, [way(if low { 2 } else { 5 }, right), pad(0)]));
                    step(&mut g, [Pad { buttons: 1 << button, ..way(if low { 2 } else { 5 }, right) }, pad(0)]);
                    // (two as broad as Chaos do not come near)
                    let far_off = far_off || id == "CHAOS";
                    let slot = 2 * button + usize::from(far_off) + if low { 8 } else { 0 };
                    if data.book.blow(slot) != Some(g[0].clip) {
                        bad.push(format!("{id} {side}: button {button} low {low} at {gap} is {}", g[0].motion()));
                    }
                }
            }
        }
        // steps: to them, away, a dash each way, aside
        let sign = if right { 1. } else { -1. };
        let went = |g: &[Guest; 2], from: Vec3| (g[0].at - from).x * sign;
        for (dir, tap, least) in [(6, false, 0.5), (4, false, 0.5), (6, true, 1.), (4, true, 0.5)] {
            let mut g = far(9.);
            let from = g[0].at;
            if tap {
                (0..3).for_each(|_| step(&mut g, [way(dir, right), pad(0)]));
                (0..3).for_each(|_| step(&mut g, [pad(0); 2]));
            }
            // (as long as it is held they go on, and never stand still in a motion that is over)
            let mut still = (g[0].at, 0, 0);
            for _ in 0..240 {
                step(&mut g, [way(dir, right), pad(0)]);
                still = if g[0].at.distance(still.0) > 0.001 {
                    (g[0].at, 0, still.2)
                } else {
                    (still.0, still.1 + 1, still.2.max(still.1 + 1))
                };
            }
            if still.2 > 30 {
                bad.push(format!("{id} {side}: {dir} twice {tap} stands still for {} ticks", still.2));
            }
            let went = went(&g, from) * if dir == 6 { 1. } else { -1. };
            if went < least {
                bad.push(format!("{id} {side}: {dir} twice {tap} goes {went} m in {}", g[0].motion()));
            }
        }
        for left in [false, true] {
            let mut g = far(2.);
            let from = g[0].at;
            g[0].sidestep(left);
            (0..90).for_each(|_| step(&mut g, [pad(0); 2]));
            let aside = (g[0].at - from).z * sign * if left { -1. } else { 1. };
            if aside < 0.2 || !g[0].free() {
                bad.push(format!("{id} {side}: aside to the left {left} by {aside} m, {}", g[0].motion()));
            }
        }
        // a jump up, to them, and back, and down again
        for (dir, least, most) in [(8, -0.3, 0.3), (9, 0.5, 4.), (7, -4., -0.5)] {
            let mut g = far(5.);
            let from = g[0].at;
            let mut high = 0f32;
            for t in 0..120 {
                step(&mut g, [if t < 6 { way(dir, right) } else { pad(0) }, pad(0)]);
                high = high.max(g[0].at.y);
            }
            let went = went(&g, from);
            if high < 0.5 || g[0].at.y != 0. || !(least..=most).contains(&went) || !g[0].free() {
                bad.push(format!("{id} {side}: a jump to {dir} {high} m high by {went} m, {}", g[0].motion()));
            }
        }
        // both hands take hold of them only from near
        for (gap, holds) in [(0.9, true), (3., false)] {
            let mut g = far(gap);
            let mut held = false;
            for t in 0..12 {
                step(&mut g, [pad(if t == 0 { 3 } else { 0 }), pad(0)]);
                let other = g[1].view();
                held |= g[0].grab(&other).is_some_and(|x| x.touches(&other));
            }
            if held != holds {
                bad.push(format!("{id} {side}: takes hold at {gap} m: {held}"));
            }
        }
        // one blow goes on into the next when it meets
        let mut g = far(0.8);
        let mut blows = 0;
        for t in 0..60 {
            step(&mut g, [pad([1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0][t % 16]), pad(0)]);
            blows = blows.max(g[0].combo);
        }
        println!("{id} {side}: {blows} in a string, {} left", g[1].health);
    }
    // whoever is down gets up, and who has no health left does not
    for left in [10000, 1] {
        let mut g = [me.clone(), me.clone()];
        place(&mut g, 0.9);
        g[1].health = left;
        g[0].reach();
        throws(&mut g, false, id);
        let up = (0..600).any(|_| (step(&mut g, [pad(0); 2]), g[1].free()).1);
        if up != (left > 1) {
            bad.push(format!("{id}: with {left} up again {up}: {}", g[1].motion()));
        }
    }
    bad
}
fn fights(root: &std::path::Path, all: &Manifest, n: usize) -> Vec<String> {
    let mut bad = vec![];
    let id = all.fighters[n].id.as_str();
    let file = std::fs::read(root.join(&all.fighters[n].file)).unwrap();
    let data = Arc::new(Fighter::read(all, n, &file).unwrap_or_else(|e| panic!("{id}: {e:#}")));
    let me = Guest::load(Arc::clone(&data));
    let rig = me.rig();
    let bone = |j| rig.bind[rig.slot(j).unwrap()].w_axis.truncate();
    assert!(bone(Joint::HandL).x < -0.3 && bone(Joint::HandR).x > 0.3 && bone(Joint::Head).y > 0.9, "{id}");
    assert!(data.body.len() <= 160, "{id}: {} joints", data.body.len());
    // the limbs stay as long as they are in the bind pose, in every motion
    let limbs = [
        [Joint::ArmL, Joint::ElbowL],
        [Joint::ElbowL, Joint::HandL],
        [Joint::ArmR, Joint::ElbowR],
        [Joint::ElbowR, Joint::HandR],
        [Joint::ThighL, Joint::KneeL],
        [Joint::KneeL, Joint::FootL],
        [Joint::ThighR, Joint::KneeR],
        [Joint::KneeR, Joint::FootR],
    ];
    let limbs = limbs.map(|l| l.map(|j| rig.slot(j).unwrap()));
    let mut worst = [(0f32, 0); 8];
    for (clip, c) in &data.model.clips {
        for f in (0..c.frames).step_by(3) {
            let pose = data.body.joints(&data.body.pose(&data.model, c, f as f32, true));
            for (w, [a, b]) in worst.iter_mut().zip(limbs) {
                let long = |m: &[Mat4]| m[a].w_axis.distance(m[b].w_axis);
                let off = (long(&pose) - long(&rig.bind)).abs();
                if off > w.0 {
                    *w = (off, *clip);
                }
            }
        }
    }
    println!("{id} limbs off by {worst:.3?}");
    let mut g = [me.clone(), me];
    place(&mut g, 2.4);
    (0..40).for_each(|_| step(&mut g, [pad(0); 2]));
    let feet = [Joint::FootL, Joint::FootR].map(|j| g[0].matrices()[rig.slot(j).unwrap()].w_axis.y);
    if !feet.iter().all(|y| (-0.01..0.4).contains(y)) {
        bad.push(format!("{id}: feet at {feet:?}"));
    }
    assert!(g[0].view().forward.x > 0.99 && g[1].view().forward.x < -0.99);
    // each blow that stands or crouches hits from near, and does not when it is guarded
    for slot in 0..16 {
        let Some(clip) = data.book.blow(slot) else {
            bad.push(format!("{id}: no blow {slot}"));
            continue;
        };
        let mut hurt = false;
        for (guard, gap) in [(false, 0.6), (false, 0.9), (false, 1.4), (true, 0.9)] {
            place(&mut g, gap);
            g[0].strike(clip, Some(slot));
            for _ in 0..90 {
                // (some go low after they went high)
                let v = g[0].view();
                let next = v.attack.or(v.windup.map(|w| w.0)).map(|a| a.level);
                let down = guard && next == Some(Level::Low);
                step(&mut g, [pad(0), Pad { right: guard, down, ..pad(0) }]);
            }
            hurt |= !guard && g[1].health < 10000;
            // (one goes past them, and strikes a little from behind)
            if guard && g[1].health < 9400 && g[0].at.x < g[1].at.x {
                bad.push(format!("{id}: blow {slot} ({clip}) guarded: {}", g[1].health));
            }
        }
        if !hurt {
            bad.push(format!("{id}: blow {slot} ({clip}) misses"));
        }
    }
    let air = (0..4u8).filter(|button| {
        (0..15).any(|k| {
            let when = 18 + k % 5 * 6;
            place(&mut g, [1.2, 1.7, 2.2][k as usize / 5]);
            let on = |t: i32| if (0..2).contains(&(t - when)) { 1 << button } else { 0 };
            let jump = |t: i32| Pad { up: t < 6, right: t < 6, ..pad(on(t)) };
            (0..100).for_each(|t| step(&mut g, [jump(t), pad(0)]));
            assert!(g[0].at.y == 0., "{id} stays at {} in {}", g[0].at.y, g[0].motion());
            g[1].health < 10000
        })
    });
    if air.count() == 0 {
        bad.push(format!("{id}: blows from the air miss"));
    }
    // the throw ends on the floor, or is broken
    for escape in [false, true] {
        place(&mut g, 0.9);
        step(&mut g, [pad(3), pad(0)]);
        let other = g[1].view();
        assert!(g[0].grab(&other).is_some_and(|x| x.touches(&other)), "{id} takes hold of nobody");
        let v = throws(&mut g, escape, id);
        let far = v.position.distance(g[0].position());
        println!("{id} throw: {} {far:.2} m", v.health);
        assert!(if escape { v.health == 10000 && !v.down } else { v.health < 9900 && v.down }, "{id}: {v:?}");
        if !(0.1..6.).contains(&far) {
            bad.push(format!("{id}: a throw leaves them {far} m apart"));
        }
    }
    // each move hurts somebody near or farther off, and ends
    for m in &data.book.moves {
        for clip in m.clips {
            let (mut most, mut told) = (0, String::new());
            for (gap, jumps) in [(0.8, false), (1.6, false), (2.6, false), (1.2, true), (0.4, false), (0.8, true)] {
                place(&mut g, gap);
                if m.air {
                    g[0].start(Jump, JUMP + 1);
                    let when = if gap < 0.9 { 6. } else { 16. };
                    (g[0].frame, g[0].flight) = (when, Some((JUMP + 1, when)));
                    g[0].at.y = g[0].nodes(JUMP + 1, when).1.y;
                }
                if jumps {
                    g[1].start(Jump, JUMP);
                    g[1].flight = Some((JUMP, 0.));
                }
                g[0].strike(clip, None);
                let mut high = 0f32;
                let long = (0..600).find(|_| {
                    step(&mut g, [pad(0); 2]);
                    high = high.max(g[0].at.y);
                    g[0].free() && !g[0].shots.iter().any(|s| data.launch(s.kind).unwrap().hurts())
                });
                most = most.max(10000 - g[1].health);
                told += &format!(" {gap}m:{}/{}t/{high:.1}h", 10000 - g[1].health, long.unwrap_or(999));
                if long.is_none() {
                    bad.push(format!("{id}: move {clip} does not end, {}", g[0].motion()));
                }
            }
            println!("{id} {clip} {:?}{} {:?} air {}:{told}", m.way, if m.kick { "K" } else { "W" }, m.class, m.air);
            // (some are only to get away)
            let c = &data.model.clips[&clip];
            let hurts = !c.strikes.is_empty() || c.shots.iter().any(|s| data.launch(s.2).unwrap().hurts());
            if most == 0 && hurts {
                bad.push(format!("{id}: move {clip} hurts nobody"));
            }
            if most > if m.class == Class::Special { 5000 } else { 7500 } {
                bad.push(format!("{id}: move {clip} takes {most}"));
            }
        }
    }
    assert!(g[0].win(Vec3::ZERO, Vec3::Z) > 60);
    (0..200).for_each(|_| step(&mut g, [pad(0); 2]));
    assert!(g[0].matrices().iter().all(|m| m.is_finite()));
    // two who play by themselves hit each other
    place(&mut g, 2.4);
    g.iter_mut().for_each(|g| g.set_cpu(true));
    for _ in 0..3600 {
        step(&mut g, [pad(0); 2]);
        let other = g[1].view();
        if g[0].grab(&other).is_some_and(|x| x.touches(&other)) {
            throws(&mut g, false, id);
        }
    }
    println!("{id}: by themselves {} {}", g[0].health, g[1].health);
    if g.iter().all(|g| g.health == 10000) {
        bad.push(format!("{id}: nobody hits by themselves"));
    }
    bad
}
