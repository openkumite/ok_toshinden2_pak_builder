//! The 3D picture of a fight of up to four: an arena of the disc, the fighters, what they throw, and the camera.
use crate::{
    arena::{Arena, BRIGHT, Lights},
    hud::{Hud, MARKS, Tim, paste},
    melee::{MOST, Melee, Phase},
    read,
};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3, Vec4};
use kumite_sdk::scene::{self, Filter, Light, Scene, Shadow, Surface, Vertex};
use ok_toshinden2_fight::{
    Fighter, Manifest,
    model::{Blend, Model, Point},
};

const WALLS: u32 = 1;
const SKY: u32 = 2;
const EFFECTS: u32 = 3;
/// The tiles of the arena that move.
const TILES: u32 = 4;
const CLOTH: u32 = 10;
const ARENA: u32 = 100;
const MIST: u32 = 90;
const BODIES: u32 = 1000;
/// The sides of an arena's and its sky's pieces.
const PIECE: f32 = 6.;
const SKIES: f32 = 40.;
/// Where the shadows fall from.
const LIGHT: [f32; 3] = [-0.35, 0.84, 0.42];
/// Up and down, in radians.
const FOV: f32 = 0.64;
/// What the display leaves free of the picture, from its middle to an edge as 1, and that room's own middle.
const TOP: f32 = 0.34;
const LOW: f32 = -0.74;
const SHIFT: f32 = (TOP + LOW) / 2.;
/// The most of what stays where it was made and does not shine, and the width of the picture with all effects.
const PUFFS: usize = 96;
const WIDE: usize = 1024;

fn png(data: &[u8]) -> Result<image::RgbaImage> {
    Ok(image::load_from_memory_with_format(data, image::ImageFormat::Png)?.into_rgba8())
}
fn paint(id: u32, filter: Filter, p: &image::RgbaImage) -> Result<()> {
    ensure!(scene::material(id, [p.width(), p.height()], filter, p), "A texture was refused");
    Ok(())
}
fn vertex(p: &Point, pos: Vec3, normal: Vec3, material: [f32; 4]) -> Vertex {
    let [r, g, b, a] = p.colour;
    let [r, g, b] = [r, g, b].map(|c| c.powf(1. / 2.2));
    Vertex { pos: pos.into(), uv: p.uv, color: [r, g, b, a], material, normal: [normal.x, normal.y, normal.z, 0.] }
}

/// Whether a point has no picture: the converter gives those the white corner of its image. Their light is not doubled.
fn plain(uv: [f32; 2], p: &image::RgbaImage) -> bool {
    uv[0] * (p.width() as f32) < 8. && uv[1] * (p.height() as f32) < 8.
}
/// A color under the lights.
fn lit(color: [f32; 3], lights: &Lights, normal: [f32; 4]) -> [f32; 3] {
    (Vec3::from(color) * lights.on(Vec3::new(normal[0], normal[1], normal[2])) * BRIGHT).into()
}

/// A part of a fighter: the points on their joints.
struct Part {
    mesh: u32,
    points: Vec<(usize, Vec3, Vec3)>,
    posed: Vec<Vertex>,
    /// The points' own colors, if the engine does not light it (what is seen through).
    colors: Option<Vec<[f32; 3]>>,
}
/// A piece of the arena that does not stay as it is.
struct Live {
    mesh: u32,
    points: Vec<Vertex>,
    /// The points' own colors, if the arena's lights fall on them.
    colors: Option<Vec<[f32; 3]>>,
    /// Where the points are on the tile that moves, if they are on one.
    tiles: Option<Vec<(usize, [f32; 2])>>,
}
impl Live {
    fn light(&mut self, lights: &Lights) {
        for (p, own) in self.points.iter_mut().zip(self.colors.iter().flatten()) {
            [p.color[0], p.color[1], p.color[2]] = lit(*own, lights, p.normal);
        }
    }
    fn turn(&mut self, arena: &Arena) {
        for (p, (tile, at)) in self.points.iter_mut().zip(self.tiles.iter().flatten()) {
            p.uv = arena.now(*tile, *at);
        }
    }
}
struct Body {
    parts: Vec<Part>,
    /// Where in the effects' picture each of their sprites is, and whether it shines.
    sprites: Vec<Option<([f32; 4], bool)>>,
}

pub struct Ring {
    arena: Arena,
    live: Vec<Live>,
    /// The program's ticks that the arena has made.
    ticks: u32,
    bodies: Vec<Body>,
    meshes: Vec<u32>,
    /// Where the camera looks and from how far, which follows the fighters not at once.
    seen: Option<(Vec3, f32)>,
    camera: Option<(Mat4, [f32; 2])>,
    size: [f32; 2],
    /// The tick the bodies are at.
    posed: Option<u32>,
    /// The height of 32 dots in the effects' picture.
    tall: f32,
}

impl Drop for Ring {
    fn drop(&mut self) {
        scene::show(None);
        for id in self.meshes.iter().chain(self.bodies.iter().flat_map(|b| b.parts.iter().map(|p| &p.mesh))) {
            scene::mesh(*id, 0, Surface::Scenery, false, &[], &[]);
        }
        for id in [WALLS, SKY, EFFECTS, TILES].into_iter().chain((0..MOST as u32).map(|i| CLOTH + i)) {
            scene::material(id, [0; 2], Filter::Sharp, &[]);
        }
    }
}

/// Whether nothing of a picture can be seen through in a triangle: most of them, though every picture has clear places.
/// The engine draws those faster, and no other.
fn solid(p: &image::RgbaImage, uv: [[f32; 2]; 3]) -> bool {
    let size = [p.width(), p.height()];
    let [a, b, c] = uv.map(|uv| glam::Vec2::new(uv[0] * size[0] as f32, uv[1] * size[1] as f32));
    let (lo, hi) = (a.min(b).min(c).floor(), a.max(b).max(c).ceil());
    let side = |a: glam::Vec2, b: glam::Vec2, p: glam::Vec2| (b - a).perp_dot(p - a);
    (lo.y as i32..hi.y as i32).all(|y| {
        (lo.x as i32..hi.x as i32).all(|x| {
            let at = glam::Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let s = [side(a, b, at), side(b, c, at), side(c, a, at)];
            let within = s.iter().all(|s| *s >= 0.) || s.iter().all(|s| *s <= 0.);
            let [x, y] = [(x, size[0]), (y, size[1])].map(|(v, size)| v.rem_euclid(size as i32) as u32);
            !within || p.get_pixel(x, y)[3] == 255
        })
    })
}
struct Piece<K> {
    key: K,
    /// By their numbers in the whole.
    points: Vec<usize>,
    faces: Vec<u32>,
}
/// Each piece that `key` tells apart, in the order they are first met.
fn pieces<K: PartialEq>(faces: &[u32], key: impl Fn([usize; 3]) -> K) -> Vec<Piece<K>> {
    let mut all: Vec<Piece<K>> = vec![];
    let mut known = std::collections::HashMap::new();
    for t in faces.as_chunks::<3>().0 {
        let t = t.map(|i| i as usize);
        let key = key(t);
        let at = all.iter().position(|p| p.key == key).unwrap_or_else(|| {
            all.push(Piece { key, points: vec![], faces: vec![] });
            all.len() - 1
        });
        let Piece { points, faces, .. } = &mut all[at];
        faces.extend(t.map(|i| {
            *known.entry((at, i)).or_insert_with(|| {
                points.push(i);
                points.len() as u32 - 1
            })
        }));
    }
    all
}

/// Closes a sky overhead and underfoot: it ends 25 degrees off the horizon.
fn lids(points: &mut Vec<Vertex>, faces: &mut Vec<u32>) {
    let ends = points.iter().fold([f32::MAX, f32::MIN], |[a, b], p| [a.min(p.pos[1]), b.max(p.pos[1])]);
    let mut more = vec![];
    for t in faces.as_chunks::<3>().0 {
        for (end, up) in ends.into_iter().zip([-1., 1.]) {
            let edge: Vec<_> = t.iter().copied().filter(|&i| (points[i as usize].pos[1] - end).abs() < 0.01).collect();
            if let [a, b] = edge[..] {
                let n = points.len() as u32;
                points.push(Vertex { pos: [0., end + up * 30., 0.], ..points[a as usize] });
                more.extend([a, b, n, b, a, n]);
            }
        }
    }
    faces.extend(more);
}

impl Ring {
    pub fn load(data: &Manifest, arena: usize, seats: &[(&Fighter, usize)]) -> Result<Self> {
        let own = data.arenas.get(arena).context("no such arena")?;
        let textures = ["F0", "F1"].map(|f| read(&format!("disc/{0}/{0}_{f}.TIM", own.id)));
        let textures = textures.into_iter().collect::<Result<Vec<_>>>()?;
        let mut ring = Self {
            arena: Arena::new(&read("disc/SLUS_00.220")?, arena, &textures, &own.tiles)?,
            live: vec![],
            ticks: 0,
            bodies: vec![],
            meshes: vec![],
            seen: None,
            camera: None,
            size: [1.; 2],
            posed: None,
            tall: 0.,
        };
        ring.walls(data, arena)?;
        // the bursts of two colors first
        let bursts = Tim::read("EFFECT0.TIM")?;
        let mut all = vec![];
        let grow = |all: &mut Vec<u8>, high: usize| all.resize(4 * WIDE * high, 0);
        let mut high = bursts.size[1];
        grow(&mut all, high);
        for (i, p) in bursts.palettes.iter().take(2).enumerate() {
            paste(&mut all, WIDE, [i * bursts.size[0], 0], &bursts.rgba(Some(p)), bursts.size[0]);
        }
        let mut places = vec![];
        for (fighter, _) in seats {
            let mut own = vec![];
            for s in &fighter.person.sprites {
                let Some(s) = s else {
                    own.push(None);
                    continue;
                };
                let p = png(&read(&s.file)?)?;
                let [w, h] = [p.width(), p.height()].map(|v| v as usize);
                ensure!(w <= WIDE, "A wide effect");
                grow(&mut all, high + h);
                paste(&mut all, WIDE, [0, high], &p, w);
                own.push(Some(([0, high, w, h], s.add)));
                high += h;
            }
            places.push(own);
        }
        // (a clear row under the last)
        high += 1;
        grow(&mut all, high);
        ring.tall = 32. / high as f32;
        ensure!(scene::material(EFFECTS, [WIDE as u32, high as u32], Filter::Smooth, &all), "The effects were refused");
        for (i, ((fighter, costume), own)) in seats.iter().zip(places).enumerate() {
            let cloth = fighter.person.textures.get(*costume).context("no such costume")?;
            let cloth = png(&read(cloth)?)?;
            paint(CLOTH + i as u32, Filter::Sharp, &cloth)?;
            let part = |[x, y, w, h]: [usize; 4]| {
                [x as f32 / WIDE as f32, y as f32 / high as f32, w as f32 / WIDE as f32, h as f32 / high as f32]
            };
            let sprites = own.into_iter().map(|s| s.map(|(at, add)| (part(at), add))).collect();
            ring.bodies.push(Body { parts: Self::body(i, fighter, &cloth)?, sprites });
        }
        let none = vec![Vertex::default(); 4 * PUFFS];
        let faces: Vec<_> = (0..PUFFS as u32).flat_map(|n| [0, 1, 2, 0, 2, 3].map(|k| 4 * n + k)).collect();
        ensure!(scene::mesh(MIST, EFFECTS, Surface::Translucent, true, &none, &faces), "A mesh was refused");
        ring.meshes.push(MIST);
        Ok(ring)
    }
    fn walls(&mut self, data: &Manifest, which: usize) -> Result<()> {
        let arena = data.arenas.get(which).context("no such arena")?;
        let model = Model::read(&read(&arena.file)?)?;
        let walls = png(&read(&arena.texture)?)?;
        let sky = png(model.sky.as_ref().context("an arena without a sky")?)?;
        paint(WALLS, Filter::Smooth, &walls)?;
        paint(SKY, Filter::Smooth, &sky)?;
        if let Some(p) = self.arena.picture() {
            paint(TILES, Filter::Smooth, p)?;
        }
        let mut groups: Vec<_> = model.groups.iter().collect();
        // (what is seen through goes over the rest)
        groups.sort_by_key(|g| matches!(g.blend, Blend::Half | Blend::Add));
        for g in groups {
            let (far, clear) = (g.blend == Blend::Backdrop, matches!(g.blend, Blend::Half | Blend::Add));
            let material = if clear { [1.; 4] } else { [0.; 4] };
            let mut points: Vec<_> = g.points.iter().map(|p| vertex(p, p.pos, p.normal, material)).collect();
            let mut faces = g.faces.clone();
            if far {
                lids(&mut points, &mut faces);
            }
            if g.blend == Blend::Half {
                points.iter_mut().for_each(|p| p.color[3] = 0.5);
            }
            let surface = match g.blend {
                Blend::Half => Surface::Translucent,
                Blend::Add => Surface::Additive,
                Blend::Solid | Blend::Backdrop => Surface::Scenery,
            };
            let (paint, picture, piece) = if far { (SKY, &sky, SKIES) } else { (WALLS, &walls, PIECE) };
            // where the points are in the picture of what moves
            let mut moved = vec![None; points.len()];
            for t in faces.as_chunks::<3>().0.iter().filter(|_| !far) {
                let t = t.map(|i| i as usize);
                if let Some((tile, at)) = self.arena.moved(t.map(|i| points[i].uv), [walls.width(), walls.height()]) {
                    t.into_iter().zip(at).for_each(|(i, at)| moved[i] = Some((tile, at)));
                }
            }
            let shone = |i: usize| g.points.get(i).is_some_and(|p| p.lit);
            // what is seen through stays whole, in its order
            let key = |t: [usize; 3]| {
                let p = t.map(|i| Vec3::from(points[i].pos));
                let at = (p[0] + p[1] + p[2]) / 3. / piece;
                let moves = t.iter().all(|i| moved[*i].is_some());
                let full = || match (t.map(|i| moved[i]), self.arena.picture()) {
                    ([Some((tile, a)), Some((_, b)), Some((_, c))], Some(p)) => {
                        self.arena.looks(tile, [a, b, c]).all(|uv| solid(p, uv))
                    }
                    _ => solid(picture, t.map(|i| points[i].uv)),
                };
                let place = (!clear).then(|| (full(), at.x.floor() as i32, at.z.floor() as i32));
                (moves, shone(t[0]), place)
            };
            for Piece { key: (tiles, shone, place), points: of, faces } in pieces(&faces, key) {
                let mut own: Vec<_> = of.iter().map(|i| points[*i]).collect();
                if place.is_some_and(|p| p.0) {
                    own.iter_mut().for_each(|p| p.material[2] = 1.);
                }
                let colors = shone.then(|| {
                    let half = |p: &Vertex| if plain(p.uv, &walls) { 1. / BRIGHT } else { 1. };
                    own.iter().map(|p| [0, 1, 2].map(|k| p.color[k] * half(p))).collect()
                });
                let tiles = tiles.then(|| of.iter().filter_map(|i| moved[*i]).collect::<Vec<_>>());
                let id = ARENA + self.meshes.len() as u32;
                ensure!(id < BODIES, "An arena of too many pieces");
                if tiles.is_some() || shone {
                    let paint = if tiles.is_some() { TILES } else { paint };
                    let mut live = Live { mesh: id, points: own, colors, tiles };
                    live.light(&self.arena.walls);
                    live.turn(&self.arena);
                    ensure!(scene::mesh(id, paint, surface, true, &live.points, &faces), "An arena's mesh was refused");
                    self.live.push(live);
                } else {
                    ensure!(scene::mesh(id, paint, surface, false, &own, &faces), "An arena's mesh was refused");
                }
                self.meshes.push(id);
            }
        }
        Ok(())
    }
    /// The arena goes on.
    fn live(&mut self, m: &Melee) -> Result<()> {
        let now = m.ticks / 2;
        // (a room that catches up does not show what was between)
        self.ticks = self.ticks.max(now.saturating_sub(4));
        let (mut tiles, before) = (false, self.arena.walls);
        while self.ticks < now {
            self.ticks += 1;
            tiles |= self.arena.tick(m.round.max(1))?;
        }
        let lights = self.arena.walls;
        for live in &mut self.live {
            let (lit, turned) = (lights != before && live.colors.is_some(), tiles && live.tiles.is_some());
            if lit {
                live.light(&lights);
            }
            if turned {
                live.turn(&self.arena);
            }
            if lit || turned {
                ensure!(scene::mesh_move(live.mesh, &live.points), "An arena cannot change");
            }
        }
        Ok(())
    }
    fn body(seat: usize, data: &Fighter, cloth: &image::RgbaImage) -> Result<Vec<Part>> {
        let mut parts = vec![];
        for g in &data.model.groups {
            let whole = g.blend == Blend::Solid;
            let material = if whole { [0., 22., 0., 1.] } else { [1.; 4] };
            let surface = match g.blend {
                Blend::Solid | Blend::Backdrop => Surface::Actor,
                Blend::Half => Surface::Translucent,
                Blend::Add => Surface::Additive,
            };
            let key = |t: [usize; 3]| whole && solid(cloth, t.map(|i| g.points[i].uv));
            for Piece { key: solid, points: own, faces } in pieces(&g.faces, key) {
                let own: Vec<_> = own.iter().map(|i| &g.points[*i]).collect();
                let mut posed: Vec<_> = own.iter().map(|p| vertex(p, p.pos, p.normal, material)).collect();
                posed.iter_mut().filter(|p| plain(p.uv, cloth)).for_each(|p| {
                    [0, 1, 2].into_iter().for_each(|k| p.color[k] /= BRIGHT);
                });
                let colors = (!whole).then(|| posed.iter().map(|p| [p.color[0], p.color[1], p.color[2]]).collect());
                if solid {
                    posed.iter_mut().for_each(|p| p.material[2] = 1.);
                }
                if g.blend == Blend::Half {
                    posed.iter_mut().for_each(|p| p.color[3] = 0.5);
                }
                let points = own.iter().map(|p| {
                    let (joint, at) = data.body.local(p.node, p.pos);
                    let normal = data.body.local(p.node, p.pos + p.normal).1 - at;
                    (joint, at, normal.normalize_or(Vec3::Y))
                });
                let mesh = BODIES + (16 * seat + parts.len()) as u32;
                ensure!(parts.len() < 16, "Too many parts");
                ensure!(
                    scene::mesh(mesh, CLOTH + seat as u32, surface, true, &posed, &faces),
                    "A fighter's mesh was refused"
                );
                parts.push(Part { mesh, points: points.collect(), posed, colors });
            }
        }
        Ok(parts)
    }

    pub fn draw(&mut self, m: &Melee, size: [f32; 2]) -> Result<()> {
        self.size = size;
        self.live(m)?;
        // (while it is paused all stand as they did)
        let still = self.posed.replace(m.ticks) == Some(m.ticks);
        let mut shown = vec![];
        for (i, body) in self.bodies.iter_mut().enumerate() {
            let s = &m.seats[i];
            if s.out.is_some_and(|t| t > 100) {
                continue;
            }
            let pose = match s.held {
                _ if still => vec![],
                // both play the thrower's motion, each on their own bones
                Some(by) => s.guest.rig().map(&m.seats[by].guest.rig(), &m.seats[by].guest.partner_pose()),
                None => s.guest.matrices(),
            };
            for part in &mut body.parts {
                shown.push(part.mesh);
                if still {
                    continue;
                }
                for (v, (joint, at, normal)) in part.posed.iter_mut().zip(&part.points) {
                    let Some(m) = pose.get(*joint) else { continue };
                    v.pos = m.transform_point3(*at).into();
                    let n = m.transform_vector3(*normal).normalize_or(Vec3::Y);
                    (v.normal[0], v.normal[1], v.normal[2]) = (n.x, n.y, n.z);
                }
                for (v, own) in part.posed.iter_mut().zip(part.colors.iter().flatten()) {
                    [v.color[0], v.color[1], v.color[2]] = lit(*own, &self.arena.fighters, v.normal);
                }
                ensure!(scene::mesh_move(part.mesh, &part.posed), "A fighter cannot move");
            }
        }
        let (eye, target) = self.look(m);
        let mut scene = Scene::new(eye.into(), target.into(), FOV);
        scene.tick = m.ticks;
        scene.background = Some([0; 3]);
        // (a color of the surroundings would fall on the arena too, which has its own)
        let Lights { ambient, lights } = self.arena.fighters;
        scene.ambient = [ambient.element_sum() / 3. * BRIGHT; 3];
        // (the engine's first is the one that the shadow stops: here the second, which is the weaker)
        for (to, (toward, color)) in scene.lights.iter_mut().zip([lights[1], lights[0], lights[2]]) {
            *to = Light { toward: toward.normalize_or(Vec3::Y).into(), color: (color * BRIGHT).into() };
        }
        let at: Vec<_> = m.seats.iter().filter(|s| s.out.is_none()).map(|s| s.guest.position()).collect();
        if let (Some(a), Some(b)) = (at.iter().copied().reduce(Vec3::min), at.iter().copied().reduce(Vec3::max)) {
            scene.shadow =
                Some(Shadow { toward: LIGHT, floor: 0., alpha: 0.5, around: [a, b].map(|p| [p.x, 0., p.z]) });
        }
        scene.sparks = self.effects(m, eye, target)?;
        scene.meshes = self.meshes.iter().copied().filter(|id| *id != MIST).chain(shown).chain([MIST]).collect();
        scene::show(Some(scene));
        let view = glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let wide = size[0] / size[1].max(1.);
        self.camera = Some((view, [1. / ((FOV / 2.).tan() * wide), 1. / (FOV / 2.).tan()]));
        Ok(())
    }
    /// From the front, a little from above to tell who stands behind whom.
    fn look(&mut self, m: &Melee) -> (Vec3, Vec3) {
        let mut all: Vec<_> = m.seats.iter().filter(|s| s.alive()).map(|s| s.guest.position()).collect();
        if all.is_empty() {
            all.push(Vec3::ZERO);
        }
        let (across, front) = (m.axis, m.axis.cross(Vec3::Y));
        let range = |v: Vec3| {
            let along = all.iter().map(|p| p.dot(v));
            (along.clone().fold(f32::MAX, f32::min), along.fold(f32::MIN, f32::max))
        };
        let ((left, right), (far, near)) = (range(across), range(front));
        let rise = all.iter().fold(0f32, |h, p| h.max(p.y));
        let wide = (self.size[0] / self.size[1].max(1.)).clamp(1., 2.4);
        let middle = across * (left + right) * 0.5 + front * (far + near) * 0.5;
        let lots = m.seats.len() > 2 && all.len() > 1;
        let high: f32 = if lots { 0.3 } else { 0.1 };
        let center = 1. + rise * 0.4;
        // as near as all of them are seen between the bars and the gauges
        let tall = (FOV / 2.).tan();
        let fits = |far: f32| {
            let eye = front * far + Vec3::Y * (far * high);
            let ahead = -eye.normalize_or(Vec3::NEG_Z);
            let up = across.cross(ahead);
            all.iter().flat_map(|p| [*p, *p + Vec3::Y * 1.9]).all(|p| {
                let p = p - middle - Vec3::Y * center - eye;
                let deep = p.dot(ahead).max(0.1) * tall;
                let (x, y) = (p.dot(across).abs() + 0.8, p.dot(up));
                x < deep * wide * 0.95 && y < deep * (TOP - SHIFT) && y > deep * (LOW - SHIFT)
            })
        };
        let need = (0..60).map(|n| 4.6 + 0.25 * n as f32).find(|f| fits(*f)).unwrap_or(19.6);
        let (middle, far) = match self.seen {
            // (sooner back than nearer: nobody is to leave the picture)
            Some((m, f)) => (m.lerp(middle, 0.1), f + (need - f) * if need > f { 0.2 } else { 0.05 }),
            None => (middle, need),
        };
        self.seen = Some((middle, far));
        // the entrance goes once round to the front
        let start = if let Phase::Ready(t) = m.phase { 1. - (t as f32 / 120.).min(1.) } else { 0. };
        let way = glam::Quat::from_rotation_y(start * start * 1.2) * front;
        let far = far * (1. + start * 0.3);
        // (their middle is a little under the picture's)
        let center = center - SHIFT * far * tall;
        (middle + way * far + Vec3::Y * (center + far * high), middle + Vec3::Y * center)
    }
    /// What shines; what does not goes into its mesh.
    fn effects(&self, m: &Melee, eye: Vec3, target: Vec3) -> Result<Option<(u32, Vec<u8>)>> {
        let ahead = (target - eye).normalize_or(Vec3::NEG_Z);
        let side = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = side.cross(ahead);
        // half a dot, by which a picture ends before its edge: what is next to it in the sheet would shine through
        let edge = [0.5 / WIDE as f32, self.tall / 64.];
        let quad = |at: Vec3, wide: f32, [x, y, w, h]: [f32; 4]| {
            let [x, y, w, h] = [x + edge[0], y + edge[1], w - 2. * edge[0], h - 2. * edge[1]];
            [(-1., 1.), (1., 1.), (1., -1.), (-1., -1.)].map(|(a, b)| Vertex {
                pos: (at + (side * a + up * b) * wide / 2.).into(),
                uv: [x + w * (a + 1.) / 2., y + h * (1. - b) / 2.],
                color: [1.; 4],
                material: [1.; 4],
                normal: [0.; 4],
            })
        };
        let (mut lights, mut mist) = (vec![], vec![]);
        // each burst is in 32 dots, two rows of four of which two and two follow each other
        let dots = |n: u32| n as f32 * 32. / WIDE as f32;
        let tall = self.tall;
        let burst = |at: Vec3, wide: f32, [x, y]: [u32; 2], frame: u32| {
            let cell = [x + frame / 4 * 2 + frame % 2, y + frame / 2 % 2];
            quad(at - ahead * 0.3, wide, [dots(cell[0]), cell[1] as f32 * tall, dots(1), tall])
        };
        for (body, s) in self.bodies.iter().zip(&m.seats) {
            for p in s.guest.puffs() {
                let Some(([x, y, w, h], add)) = body.sprites.get(p.sprite).copied().flatten() else { continue };
                let q = quad(p.at, p.size, [x + w * p.cell as f32 / 8., y, w / 8., h]);
                if add {
                    lights.extend([0, 1, 2, 0, 2, 3].map(|k: usize| q[k]));
                } else if mist.len() < 4 * PUFFS {
                    mist.extend(q);
                }
            }
            if let Some(s) = s.guest.spark() {
                let (from, wide) = match (s.blocked, s.weight) {
                    (true, _) => ([12, 2], 0.7),
                    (_, 0) => ([0, 0], 0.7),
                    (_, 1) => ([0, 0], 1.),
                    _ => ([0, 4], 1.3),
                };
                let q = burst(s.at, wide, from, s.age / 2);
                lights.extend([0, 1, 2, 0, 2, 3].map(|k: usize| q[k]));
            }
            if let Some(age) = s.guest.flash() {
                let q = burst(s.guest.middle(), 2.4, [4, 4], age / 3);
                lights.extend([0, 1, 2, 0, 2, 3].map(|k: usize| q[k]));
            }
        }
        mist.resize(4 * PUFFS, Vertex::default());
        ensure!(scene::mesh_move(MIST, &mist), "The effects cannot move");
        let bytes = |v: &Vertex| [&v.pos[..], &v.uv, &v.color, &v.material, &v.normal].concat();
        let bytes: Vec<u8> = lights.iter().flat_map(bytes).flat_map(f32::to_le_bytes).collect();
        Ok((!bytes.is_empty()).then_some((EFFECTS, bytes)))
    }
    /// Where a place is on the screen, in points.
    fn place(&self, at: Vec3) -> Option<[f32; 2]> {
        let (view, [x, y]) = self.camera?;
        let p = view * Vec4::from((at, 1.));
        (p.z < -0.1).then(|| [(1. + p.x * x / -p.z) / 2. * self.size[0], (1. - p.y * y / -p.z) / 2. * self.size[1]])
    }
    /// Who is who, over their heads, and whom the player of this seat is after.
    pub fn marks(&self, hud: &mut Hud, m: &Melee, humans: usize, seat: Option<usize>) {
        if matches!(m.phase, Phase::Result(..) | Phase::Over) {
            return;
        }
        for (i, s) in m.seats.iter().enumerate().filter(|s| s.1.alive()) {
            let aimed = seat.is_some_and(|me| me != i && m.seats[me].target == i && m.seats[me].alive());
            if i >= humans && !aimed {
                continue;
            }
            let head = s.guest.view().head.unwrap_or(s.guest.position() + Vec3::Y * 1.7);
            let Some(at) = self.place(head + Vec3::Y * 0.3) else { continue };
            let [x, y] = hud.place(at);
            if aimed {
                hud.arrow([x, y], MARKS[seat.unwrap_or(0)]);
            }
            if i < humans {
                hud.text([x - 8., y - if aimed { 24. } else { 10. }], [8.; 2], MARKS[i], &format!("{}P", i + 1));
            }
        }
    }
}
