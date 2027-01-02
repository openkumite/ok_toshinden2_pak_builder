//! The disc's own game played through, by its pads only: every fighter, every arena, every way a fight, a match and a
//! game can end. TESTING.md lists the cases. (All need `OK_TOSHINDEN2_PAK`.)
use super::*;

/// The program's numbers for a fight.
const SEATS: [u32; 2] = [0x1f80_0174, 0x1f80_025c];
const WHO: u32 = 3;
const DAMAGE: u32 = 0xa0;
const ARENA: u32 = 0x1f80_003c;
const TIME: usize = 2;
const LIFE: usize = 3;

/// Its modes.
const SELECT: u16 = 0x110;
const SOLO: u16 = 0x4200;
const DUEL: u16 = 0x4220;
/// Who won a round of a duel, and who won it all; nobody.
const ROUND: [u16; 2] = [0x6320, 0x6330];
const WON: [u16; 2] = [0x6420, 0x6430];
const DRAW: u16 = 0x6380;
/// A game is over.
const ENDS: u16 = 0x6600;

struct Play {
    c: Console,
    beat: u32,
    /// The modes one after the other, with the beat each began at.
    modes: Vec<(u32, u16)>,
    tunes: Vec<Tune>,
    loud: f32,
}
impl Play {
    /// At the title, with every fighter there. `options`: what is set on that page.
    fn open(options: &[(usize, u16)]) -> Option<Self> {
        let path = std::env::var_os("OK_TOSHINDEN2_PAK")?;
        let mut pak = Pak::open(BufReader::new(File::open(path).unwrap())).unwrap();
        let data: Catalog = serde_json::from_slice(&pak.read("assets/manifest.json").unwrap()).unwrap();
        let program = pak.read("assets/disc/SLUS_00.220").unwrap();
        let c = Console::new(&program, Box::new(PakDisc(Files::new(&data), RefCell::new(pak))), 0).unwrap();
        let mut p = Self { c, beat: 0, modes: vec![], tunes: vec![], loud: 0. };
        assert!(p.until(2000, |p| p.mode() == mode::TITLE && p.c.cpu().u16(mode::STEP) == mode::MENU), "no title");
        p.c.unlock();
        let mut set = p.c.options();
        options.iter().for_each(|(i, v)| set[*i] = *v);
        p.c.set_options(&set).unwrap();
        assert_eq!(p.c.options(), set);
        Some(p)
    }
    fn mode(&self) -> u16 {
        self.c.cpu().u16(mode::AT)
    }
    fn beat(&mut self, pads: [u16; 2]) {
        let mut sound = [[0f32; 2]; 735];
        self.c.beat(pads, &mut sound).unwrap_or_else(|e| panic!("{e:#} at {:?}", self.modes));
        self.beat += 1;
        self.loud = sound.iter().flatten().fold(self.loud, |a, s| a.max(s.abs()));
        assert!(self.loud.is_finite());
        if self.modes.last().map(|m| m.1) != Some(self.mode()) {
            self.modes.push((self.beat, self.mode()));
        }
        if let Some((tune, _)) = self.c.tune()
            && self.tunes.last() != Some(&tune)
        {
            self.tunes.push(tune);
        }
    }
    fn wait(&mut self, beats: u32) {
        (0..beats).for_each(|_| self.beat([0; 2]));
    }
    fn press(&mut self, seat: usize, button: u16) {
        let mut pads = [0; 2];
        pads[seat] = button;
        (0..4).for_each(|_| self.beat(pads));
        self.wait(16);
    }
    fn until(&mut self, most: u32, mut done: impl FnMut(&Self) -> bool) -> bool {
        for _ in 0..most {
            if done(self) {
                return true;
            }
            self.beat([0; 2]);
        }
        done(self)
    }
    fn passed(&self, mode: u16) -> usize {
        self.modes.iter().filter(|m| m.1 == mode).count()
    }
    /// From the title by one of its lines.
    fn line(&mut self, line: u8, to: u16) {
        self.c.choose_line(line);
        self.press(0, pad::CROSS);
        assert!(self.until(600, |p| p.mode() == to), "line {line}: {:x?}", self.modes);
        self.wait(150);
    }
    fn damage(&self, seat: usize) -> u16 {
        self.c.cpu().u16(SEATS[seat] + DAMAGE)
    }
    fn who(&self, seat: usize) -> usize {
        self.c.cpu().u8(SEATS[seat] + WHO).into()
    }
    /// These two meet by VS HUMAN, up to the first blow.
    fn versus(&mut self, who: [usize; 2], costumes: [u16; 2]) {
        self.line(2, mode::VERSUS);
        for (seat, who) in who.into_iter().enumerate() {
            self.c.poke(SEATS[seat] + WHO, who as u8);
        }
        self.press(0, costumes[0]);
        self.press(1, costumes[1]);
        assert!(self.until(900, |p| p.mode() == DUEL), "{:x?}", self.modes);
        assert_eq!([self.who(0), self.who(1)], who);
        assert!(self.until(400, |p| p.c.tune().is_some()), "no music");
    }
}

/// Runs the cases on a few threads at once.
fn each<T: Send>(cases: impl IntoIterator<Item = T>, run: impl Fn(T) + Sync) {
    let all = Mutex::new(cases.into_iter().collect::<Vec<_>>());
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                while let Some(case) = { all.lock().unwrap().pop() } {
                    run(case);
                }
            });
        }
    });
}

/// Every fighter, in both their colors, in every arena with its own music, up to the end of a match.
#[test]
fn o1_everybody_fights_in_every_arena() {
    if std::env::var_os("OK_TOSHINDEN2_PAK").is_none() {
        return;
    }
    each(0..15usize, |n| {
        let mut p = Play::open(&[(LIFE, 1), (LIFE + 1, 1)]).unwrap();
        let who = [n, (n + 7) % 15];
        p.versus(who, [pad::CROSS, pad::SQUARE]);
        // (the second's arena, and the music that belongs to it)
        assert_eq!((usize::from(p.c.cpu().u16(ARENA)), p.tunes[0]), (who[1], Tune::Track(who[1] + 2)));
        let (mut dice, mut held, mut most) = (Dice(n as u32 + 1), [0; 2], [0; 2]);
        while !p.modes.iter().any(|m| WON.contains(&m.1)) {
            if p.beat % 5 == 0 {
                held = [0; 2].map(|_: u16| (dice.roll(0x1000) & dice.roll(0x1000)) as u16).map(|h| h << 4);
            }
            p.beat(held);
            (0..2).for_each(|i| most[i] = most[i].max(p.damage(i)));
            assert!(p.beat < 12_000, "{who:?}: no end: {:x?}", p.modes);
        }
        assert!(most.iter().all(|m| *m > 0) && p.loud > 0.2, "{who:?}: {most:?} {}", p.loud);
        let rounds = p.passed(ROUND[0]) + p.passed(ROUND[1]);
        assert!((1..=2).contains(&rounds), "{who:?}: {:x?}", p.modes);
    });
}

/// From the first opponent to the credits and back to the title, and what belongs to each.
#[test]
fn o2_a_game_won() {
    // (one from the first row, and two who are behind "?")
    each([0u8, 12, 13], |n| {
        let Some(mut p) = Play::open(&[]) else { return };
        p.line(0, SELECT);
        p.c.poke(SEATS[0] + WHO, n);
        p.press(0, pad::CROSS);
        let mut met = vec![];
        while p.passed(ENDS) == 0 {
            if p.mode() == SOLO && p.beat % 30 == 0 {
                p.c.poke(SEATS[1] + 0x9a, 0x60);
                assert_eq!(p.who(0), usize::from(n));
                if met.last() != Some(&p.who(1)) {
                    met.push(p.who(1));
                }
            }
            // (blows now and then, and through all that follows)
            let b = [pad::SQUARE, pad::TRIANGLE, pad::CROSS, pad::CIRCLE][p.beat as usize / 20 % 4];
            p.beat([if p.beat % 20 < 4 { b } else { 0 }, 0]);
            assert!(p.beat < 40_000, "{n}: {met:?} {:x?}", p.modes);
        }
        println!("{n} meets {met:?}");
        assert!(met.len() >= 8 && [0x2900, 0x6920, 0x6800].iter().all(|m| p.passed(*m) == 1), "{n}: {:x?}", p.modes);
        assert!(p.until(900, |p| mode::TITLES.contains(&p.mode())), "{n}: {:x?}", p.modes);
    });
}

/// Who loses is asked whether they go on: with Start the same opponent comes again, without it the game is over.
#[test]
fn o3_a_game_lost() {
    each([true, false], |go_on| {
        let Some(mut p) = Play::open(&[]) else { return };
        p.line(0, SELECT);
        p.press(0, pad::CROSS);
        assert!(p.until(900, |p| p.mode() == SOLO));
        let foe = p.who(1);
        while p.passed(0x6500) == 0 {
            if p.beat % 30 == 0 && p.mode() == SOLO {
                p.c.poke(SEATS[0] + 0x9a, 0x60);
            }
            p.wait(1);
            assert!(p.beat < 12_000, "{:x?}", p.modes);
        }
        let fights = p.passed(SOLO);
        p.wait(200);
        if go_on {
            // (the first brings up the question)
            p.press(0, pad::START);
            p.wait(60);
            p.press(0, pad::START);
        }
        println!("{go_on} {foe}");
        let on = p.until(2400, |p| p.passed(SOLO) > fights || mode::TITLES.contains(&p.mode()));
        assert!(on && (p.passed(SOLO) > fights) == go_on, "{go_on}: {:x?}", p.modes);
        assert!(!go_on || p.who(1) == foe);
    });
}

/// The second player joins a game: the two fight, and who wins goes on.
#[test]
fn o4_somebody_joins() {
    let Some(mut p) = Play::open(&[]) else { return };
    p.line(0, SELECT);
    p.press(0, pad::CROSS);
    assert!(p.until(900, |p| p.mode() == SOLO));
    p.wait(300);
    p.press(1, pad::START);
    assert!(p.until(900, |p| p.mode() == mode::VERSUS), "{:x?}", p.modes);
    p.wait(150);
    p.press(0, pad::CROSS);
    p.press(1, pad::CROSS);
    assert!(p.until(1500, |p| p.mode() == DUEL), "{:x?}", p.modes);
}

/// The clock: nobody hurt is a draw, somebody hurt loses, and there is a longer one, and none.
#[test]
fn o5_time_runs_out() {
    // (the option, whether the second is hurt, the seconds, the page that follows)
    each([(0, false, 60, DRAW), (0, true, 60, ROUND[0]), (1, false, 99, DRAW), (2, false, 0, 0)], |case| {
        let (time, hurt, seconds, want) = case;
        let Some(mut p) = Play::open(&[(TIME, time)]) else { return };
        p.versus([0, 1], [pad::CROSS; 2]);
        if hurt {
            p.c.poke(SEATS[1] + DAMAGE, 20);
        }
        let from = p.beat;
        let over = p.until(6600, |p| p.mode() != DUEL);
        assert_eq!(over, want != 0, "{case:?}: {:x?}", p.modes);
        if over {
            assert!((seconds * 60..seconds * 60 + 240).contains(&(p.beat - from)), "{case:?}: {}", p.beat - from);
            assert_eq!(p.mode(), want, "{case:?}");
        }
    });
}

/// Full battle goes on against everybody, and VS COMPUTER lets one player choose both.
#[test]
fn o6_the_other_lines() {
    each([1u8, 3], |line| {
        let Some(mut p) = Play::open(&[]) else { return };
        p.line(line, SELECT);
        p.press(0, pad::CROSS);
        p.wait(150);
        p.press(0, pad::CROSS);
        assert!(p.until(900, |p| p.mode() == SOLO), "{line}: {:x?}", p.modes);
        let mut met = vec![p.who(1)];
        while met.len() < if line == 1 { 11 } else { 1 } {
            if p.mode() == SOLO && p.beat % 30 == 0 {
                p.c.poke(SEATS[1] + 0x9a, 0x60);
                if met.last() != Some(&p.who(1)) {
                    met.push(p.who(1));
                }
            }
            p.beat([if p.beat % 40 < 4 { pad::CROSS } else { 0 }, 0]);
            assert!(p.beat < 40_000, "{line}: {met:?} {:x?}", p.modes);
        }
        println!("{line} meets {met:?}");
        let mut all = met.clone();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), met.len(), "{met:?}");
    });
}

/// How many rounds a match has is what the option says.
#[test]
fn o7_bouts() {
    each(1..=3u16, |bouts| {
        let Some(mut p) = Play::open(&[(0, bouts)]) else { return };
        p.versus([2, 3], [pad::CROSS; 2]);
        while !p.modes.iter().any(|m| WON.contains(&m.1)) {
            if p.mode() == DUEL && p.beat % 30 == 0 {
                p.c.poke(SEATS[1] + DAMAGE, 0xf0);
                p.c.poke(SEATS[1] + DAMAGE + 1, 1);
            }
            p.beat([if p.beat % 20 < 4 { pad::TRIANGLE } else { pad::RIGHT }, 0]);
            assert!(p.beat < 12_000, "{bouts}: {:x?}", p.modes);
        }
        assert_eq!(p.passed(DUEL), usize::from(bouts), "{:x?}", p.modes);
    });
}

/// Each button above does what the options say, and the same as the others set to it.
#[test]
fn o8_the_buttons_above() {
    let hold = |action: u16, held: u16| {
        let mut p = Play::open(&[(10, action), (11, action), (12, action), (13, action)])?;
        p.versus([0, 1], [pad::CROSS; 2]);
        p.wait(100);
        (0..20).for_each(|_| p.beat([held, 0]));
        Some(p.c.gpu().picture(1))
    };
    let Some(still) = hold(4, 0) else { return };
    each(4..=10, |action| {
        let one = hold(action, pad::R1).unwrap();
        for b in [pad::R2, pad::L1, pad::L2] {
            assert!(hold(action, b).unwrap() == one, "{action}: {b:x}");
        }
        // (the last two are for what needs more than a press)
        assert_eq!(one != still, action < 9, "{action}");
    });
}

/// Nobody presses anything: every page where fighters are chosen goes on by itself.
#[test]
fn o9_nobody_chooses() {
    each([(0, SOLO), (1, SOLO), (2, DUEL), (3, SOLO)], |(line, to)| {
        let Some(mut p) = Play::open(&[]) else { return };
        p.c.choose_line(line);
        p.press(0, pad::CROSS);
        assert!(p.until(4000, |p| p.mode() == to), "{line}: {:x?}", p.modes);
    });
}
