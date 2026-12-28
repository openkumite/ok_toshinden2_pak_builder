//! Use the disc's two-part logo and portrait atlas. All overlays are drawn in
//! 640 x 480 safe coordinates, with bars extending to the viewport edges.
use crate::{
    COUNT, Choice, MENU, Page, Toshinden,
    fight::{Mode, Phase},
    menu::SETTINGS,
};
use Align::{Center, Left, Right};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec3};
use kumite_sdk::{self as sdk, Align, Draw, Row, scene::Scene};

type Color = [u8; 4];
const GOLD: Color = [255, 206, 77, 255];
const INK: Color = [5, 9, 27, 225];
const WHITE: Color = [255; 4];
const BLUE: Color = [98, 201, 255, 255];
const RED: Color = [255, 108, 85, 255];
const DIM: Color = [186, 199, 225, 255];

pub fn load() -> Result<()> {
    for (id, file) in ["tback", "balogo", "pselect", "effect0"].iter().enumerate() {
        let img = crate::png(&crate::read(&format!("textures/sheets/{file}.png"))?)?;
        ensure!(sdk::texture(id as u32 + 1, [img.width(), img.height()], false, &img), "Cannot load {file}");
    }
    Ok(())
}

struct Screen {
    out: Vec<Draw>,
    scale: f32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}
impl Screen {
    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [self.x + x * self.scale, self.y + y * self.scale, w * self.scale, h * self.scale]
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.out.push(Draw::Rect { at: self.at(x, y, w, h), round: 0., color });
    }
    fn strip(&mut self, y: f32, h: f32, color: Color) {
        self.rect(-self.x / self.scale, y, self.width / self.scale, h, color)
    }
    fn text(&mut self, x: f32, y: f32, size: f32, align: Align, color: Color, s: impl Into<String>) {
        let [x, y, ..] = self.at(x, y, 0., 0.);
        let text = s.into();
        for (d, c) in [(self.scale * 1.5, [0, 0, 0, 215]), (0., color)] {
            self.out.push(Draw::Text {
                text: text.clone(),
                at: [x + d, y + d],
                size: self.scale * size,
                align,
                row: Row::Middle,
                mono: false,
                color: c,
            });
        }
    }
    fn center(&mut self, y: f32, size: f32, c: Color, s: impl Into<String>) {
        self.text(320., y, size, Center, c, s)
    }
    fn portrait(&mut self, id: usize, x: f32, y: f32, w: f32) {
        self.out.push(Draw::Image {
            texture: 3,
            from: [(id % 2) as f32 * 0.5, (id / 2) as f32 / 8., 0.5, 0.125],
            at: self.at(x, y, w, w / 2.),
            tint: WHITE,
        });
    }
    fn footer(&mut self, s: &str) {
        self.strip(443., 37., INK);
        self.center(461., 14., WHITE, s);
    }
    fn title(&mut self, g: &Toshinden) {
        self.out.push(Draw::Image {
            texture: 1,
            from: [0., 0., 1., 1.],
            at: [0., 0., self.width, self.height],
            tint: WHITE,
        });
        self.strip(0., 480., [3, 5, 23, 68]);
        if g.page == Page::Options {
            self.center(50., 32., GOLD, "MATCH OPTIONS");
            self.rect(89., 84., 462., 333., INK);
            for (i, label) in SETTINGS.iter().enumerate() {
                let y = 110. + i as f32 * 35.;
                let active = i == g.options.row;
                if active {
                    self.highlight(96., y, 448.);
                }
                let color = if active { GOLD } else { WHITE };
                if i < 7 {
                    self.text(118., y, 17., Left, color, *label);
                    let value = g.options.value(i);
                    self.text(521., y, 17., Right, color, if active { format!("<  {value}  >") } else { value });
                } else {
                    self.center(y, 17., color, *label);
                }
            }
            self.footer("Up / Down   Choose      Left / Right   Change      Esc   Done");
            return;
        }
        let w = 240.;
        for i in [0., 1.] {
            self.out.push(Draw::Image {
                texture: 2,
                from: [0., i * 0.5, 1., 0.5],
                at: self.at(320. + (i - 1.) * w, 16., w, w * 120. / 230.),
                tint: WHITE,
            });
        }
        self.rect(171., 154., 298., 237., [7, 11, 35, 187]);
        for (i, choice) in MENU.iter().enumerate() {
            let y = 174. + i as f32 * 32.5;
            let active = g.cursor == i;
            if active {
                self.highlight(174., y, 292.);
            }
            self.center(y, 19., if active { GOLD } else { WHITE }, choice.label());
        }
        self.center(417., 14., WHITE, "K   Quick fight          J   Watch demo");
        self.footer("Arrows   Choose        Enter   Confirm        Esc   Quit");
    }
    fn highlight(&mut self, x: f32, y: f32, w: f32) {
        self.rect(x, y - 15., w, 30., [120, 21, 40, 243]);
        self.rect(x, y - 15., w, 1.5, GOLD);
        self.rect(x, y + 13.5, w, 1.5, GOLD);
        self.rect(x, y - 15., 4., 30., GOLD);
        self.rect(x + w - 4., y - 15., 4., 30., GOLD);
    }
    fn select(&mut self, g: &Toshinden, side: usize) {
        let choice = g.choice();
        let pair = choice.pair();
        let dual = choice == Choice::Versus;
        self.strip(0., 50., INK);
        for i in 0..if pair { 2 } else { 1 } {
            let color = if i == 0 { RED } else { BLUE };
            let player = if i == 0 {
                "P1"
            } else if dual {
                "P2"
            } else if choice == Choice::Practice {
                "DUMMY"
            } else {
                "CPU"
            };
            let active = (dual || side == i) && !g.ready[i];
            let x = if !pair {
                320.
            } else if i == 0 {
                160.
            } else {
                480.
            };
            let p = g.picks[i];
            let name = if p.id == COUNT { "RANDOM".into() } else { g.data.fighters[p.id].name.to_uppercase() };
            let state = if g.ready[i] {
                "READY"
            } else if active {
                "CHOOSE"
            } else {
                "WAITING"
            };
            self.text(x, 13., 12., Center, color, format!("{player}    {state}"));
            self.text(x, 32., 19., Center, if active { GOLD } else { WHITE }, name);
        }
        self.strip(291., 152., [4, 8, 31, 187]);
        for id in 0..=COUNT {
            let x = 166. + (id % 4) as f32 * 77.;
            let y = 295. + (id / 4) as f32 * 37.;
            let a = g.picks[0].id == id;
            let b = pair && g.picks[1].id == id;
            self.rect(
                x,
                y,
                74.,
                35.,
                if a {
                    RED
                } else if b {
                    BLUE
                } else {
                    [68, 75, 108, 255]
                },
            );
            if a && b {
                self.rect(x + 37., y, 37., 35., BLUE);
            }
            if id == COUNT {
                self.rect(x + 2., y + 2., 70., 31., INK);
                self.text(x + 37., y + 17., 25., Center, GOLD, "?");
            } else {
                self.portrait(id, x + 3., y + 1., 68.);
            }
            if a {
                self.rect(x, y, 19., 13., [170, 22, 41, 255]);
                self.text(x + 9., y + 6., 10., Center, WHITE, "1P");
            }
            if b {
                self.rect(x + 55., y + 22., 19., 13., [25, 85, 191, 255]);
                self.text(x + 65., y + 28., 10., Center, WHITE, if dual { "2P" } else { "C" });
            }
        }
        self.footer(if dual {
            "P1   WASD + F / G / V / B        P2   Arrows + attack        Esc   Back"
        } else {
            "Arrows   Fighter       U / I / J / K   Pick costume       Enter   Confirm       Esc   Back"
        });
    }
    fn battle(&mut self, g: &Toshinden, f: &crate::fight::Fight) {
        self.strip(0., 73., [6, 10, 27, 174]);
        for (i, p) in f.players.iter().enumerate() {
            let left = i == 0;
            let color = if left { RED } else { BLUE };
            let x = if left { 18. } else { 358. };
            let pick = g.picks[i];
            self.portrait(pick.id, if left { 18. } else { 566. }, 6., 56.);
            self.text(
                if left { 81. } else { 559. },
                20.,
                17.,
                if left { Left } else { Right },
                WHITE,
                g.data.fighters[pick.id].name.to_uppercase(),
            );
            self.rect(x, 37., 264., 15., [10, 11, 20, 255]);
            self.rect(x + 2., 39., 260., 11., [100, 25, 31, 255]);
            let unit = 260. / f32::from(f.rules.life[i]);
            let trail = f32::from(p.health_trail) * unit;
            self.rect(if left { x + 2. } else { x + 262. - trail }, 39., trail, 11., [240, 74, 49, 255]);
            let w = p.hp as f32 * unit;
            let start = if left { x + 2. } else { x + 262. - w };
            self.rect(start, 39., w, 11., if p.hp > 23 { [244, 181, 46, 255] } else { RED });
            self.rect(start, 39., w, 3., [255, 242, 160, 255]);
            for win in 0..f.rules.wins {
                self.rect(
                    if left { x + 244. - win as f32 * 22. } else { x + win as f32 * 22. },
                    56.,
                    20.,
                    6.,
                    if win < f.wins[i] { color } else { [78, 82, 108, 255] },
                );
            }
            if f.ring_outs && p.near_edge() && f.phase == Phase::Play {
                self.text(if left { 18. } else { 622. }, 60., 12., if left { Left } else { Right }, GOLD, "EDGE");
            }
            if p.combo > 1 {
                self.text(
                    if left { 24. } else { 616. },
                    110.,
                    23.,
                    if left { Left } else { Right },
                    GOLD,
                    format!("{} HIT", p.combo),
                );
            }
        }
        self.center(
            33.,
            36.,
            GOLD,
            if f.mode == Mode::Practice || f.rules.seconds == 0 {
                "--".into()
            } else {
                format!("{:02}", f.time.div_ceil(60))
            },
        );
        let label = match f.mode {
            Mode::Arcade => format!("{}   {} / {}", g.choice().label(), g.bout + 1, g.course_len()),
            Mode::Solo => "VS CPU".into(),
            Mode::Versus => "VS PLAYER".into(),
            Mode::Practice => "PRACTICE".into(),
            Mode::Demo => "DEMO    /    Enter to play".into(),
        };
        self.center(460., 14., WHITE, label);
        match f.phase {
            Phase::Ready(n) if !f.paused => {
                self.center(208., 37., GOLD, if n < 26 { "FIGHT".into() } else { format!("ROUND {}", f.round) })
            }
            Phase::Result(n) if !f.paused => {
                let verdict = if n < 42 {
                    if f.ring_out() {
                        "RING OUT".into()
                    } else if f.players.iter().any(|p| p.hp == 0) {
                        "K.O.".into()
                    } else {
                        "TIME UP".into()
                    }
                } else if let Some(i) = f.winner() {
                    format!("{} WINS", g.data.fighters[g.picks[i].id].name.to_uppercase())
                } else {
                    "DRAW".into()
                };
                self.center(185., 33., GOLD, verdict);
                if f.finished() && n >= 45 {
                    self.center(229., 18., WHITE, "PRESS START TO CONTINUE")
                }
            }
            _ => {}
        }
        if f.paused {
            self.strip(0., 480., [0, 0, 12, 156]);
            self.rect(170., 130., 300., 205., INK);
            self.rect(170., 130., 300., 2., GOLD);
            self.center(164., 24., GOLD, "PAUSED");
            for (i, item) in ["RESUME", "FIGHTER SELECT", "TITLE"].iter().enumerate() {
                self.center(209. + i as f32 * 34., 18., if i == g.pause_choice { GOLD } else { WHITE }, *item);
            }
            if f.mode != Mode::Versus {
                self.center(368., 15., WHITE, "Up   Jump      Down   Crouch      L / O   Sidestep");
                self.center(
                    392.,
                    15.,
                    WHITE,
                    if f.rules.button_guard {
                        "U   Strike      I   Kick      J   Guard      K   Heavy"
                    } else {
                        "U / I   Weapons     J / K   Kicks     Hold back to guard"
                    },
                );
            }
            self.footer("Enter   Confirm        J   Restart match        Esc   Title");
        }
    }
    fn impact(&mut self, scene: &Scene, h: crate::fight::Impact) {
        let eye = Vec3::from(scene.eye);
        let forward = (Vec3::from(scene.target) - eye).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let spot = Vec3::new(h.point.x, h.height, h.point.y) - eye;
        let pt = Vec2::new(spot.dot(right), -spot.dot(right.cross(forward))) * self.height * 0.5
            / (spot.dot(forward) * (scene.fov * 0.5).tan())
            + Vec2::new(self.width, self.height) * 0.5;
        // The first two palette panels contain orange and blue impact bursts.
        let frame = u32::from(h.age) / 2;
        let x = (frame % 4) + if h.blocked { 8 } else { 0 };
        let r = self.scale * (56. - h.age as f32 * 1.5);
        self.out.push(Draw::Light {
            texture: 4,
            from: [x as f32 / 32., (frame / 4) as f32 / 32., 1. / 32., 1. / 32.],
            at: [pt.x - r, pt.y - r, 2. * r, 2. * r],
            tint: [255; 3],
        });
    }
}

pub fn draw(g: &Toshinden, [w, h]: [f32; 2], cam: Option<&Scene>) -> Vec<Draw> {
    let scale = (w / 640.).min(h / 480.).max(0.01);
    let mut s =
        Screen { out: vec![], scale, x: (w - 640. * scale) * 0.5, y: (h - 480. * scale) * 0.5, width: w, height: h };
    match g.page {
        Page::Title | Page::Options => s.title(g),
        Page::Select(i) => s.select(g, i),
        Page::Arena => {
            s.strip(0., 61., INK);
            s.center(30., 24., GOLD, g.data.arenas[g.arena].name.to_uppercase());
            s.footer("Arrows   Arena        Enter   Fight        Esc   Back");
        }
        Page::Battle => {
            if let Some(f) = &g.game {
                if let (Some(cam), Some(h)) = (cam, f.impact) {
                    s.impact(cam, h)
                }
                s.battle(g, f)
            }
        }
        Page::Gallery => {
            let f = &g.data.fighters[g.picks[0].id];
            let clip = &f.clips[g.clip];
            s.strip(0., 48., INK);
            s.text(15., 24., 18., Left, WHITE, &f.name);
            s.center(24., 18., GOLD, &clip.name);
            s.text(624., 24., 15., Right, DIM, format!("{} / {}", g.clip + 1, f.clips.len()));
            s.footer(if g.paused {
                "PAUSED       J   Play       U / I   Clip       Esc   Back"
            } else {
                "Arrows   Orbit / zoom      U / I   Clip      J   Pause      K   Arena      Esc   Back"
            });
        }
        Page::Ending => {
            s.center(72., 33., GOLD, "ARCADE COMPLETE");
            s.center(112., 20., WHITE, &g.data.fighters[g.picks[0].id].name);
            s.footer("Enter   Return to title");
        }
    }
    s.out
}
