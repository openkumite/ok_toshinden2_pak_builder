//! The converter's GLB files: rigid parts on a tree of nodes, and the clips that move them.
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec3};
use gltf::animation::util::ReadOutputs;
use serde::Deserialize;
use std::collections::HashMap;

/// How the triangles cover what is behind them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Solid,
    Half,
    Add,
    /// The arena's picture of what is far off, which has a file of its own.
    Backdrop,
}

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub pos: Vec3,
    pub normal: Vec3,
    /// The lights fall on it: else its colour is all its light.
    pub lit: bool,
    pub uv: [f32; 2],
    pub colour: [f32; 4],
    pub node: usize,
}

pub struct Group {
    pub blend: Blend,
    pub points: Vec<Point>,
    pub faces: Vec<u32>,
}

/// Where a node is, how it is turned, and whether it is seen.
pub type Place = (Vec3, Quat, bool);

enum Keys {
    Move(Vec<Vec3>),
    Turn(Vec<Quat>),
    Show(Vec<bool>),
}

/// Frames during which some of the spheres hit, once between them.
#[derive(Clone, Debug, Deserialize)]
pub struct Strike {
    pub from: usize,
    pub to: usize,
    pub spheres: Vec<usize>,
    /// Also who is down.
    pub ground: bool,
    /// Goes on from the one before.
    pub same: bool,
    pub damage: i32,
    pub flags: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Extras {
    loop_start: Option<f32>,
    #[serde(default)]
    sounds: Vec<(usize, i32)>,
    /// Frame, bone, which of the fighter's shots.
    #[serde(default)]
    shots: Vec<(usize, i32, i32)>,
    #[serde(default)]
    attacks: Vec<Strike>,
    /// Frame, damage.
    #[serde(default)]
    harm: Vec<(usize, i32)>,
}

pub struct Clip {
    pub frames: usize,
    /// Where it goes on from its end.
    pub round: Option<usize>,
    pub sounds: Vec<(usize, i32)>,
    pub shots: Vec<(usize, i32, i32)>,
    pub strikes: Vec<Strike>,
    pub harm: Vec<(usize, i32)>,
    keys: Vec<(usize, Keys)>,
}

#[derive(Default, Deserialize)]
pub struct Spheres {
    pub attack: Vec<(String, f32)>,
    pub upper: Vec<(String, f32)>,
    pub lower: Vec<(String, f32)>,
    pub body: Vec<(String, f32)>,
}

pub struct Model {
    pub names: HashMap<String, usize>,
    pub parent: Vec<Option<usize>>,
    /// Every node after the one it hangs on.
    order: Vec<usize>,
    rest: Vec<Place>,
    pub groups: Vec<Group>,
    /// By the number their names begin with; those that follow a hit, by that and [`AFTER`].
    pub clips: HashMap<usize, Clip>,
    pub spheres: Spheres,
    /// The picture of an arena's backdrop.
    pub sky: Option<Vec<u8>>,
}
pub const AFTER: usize = 1000;

impl Model {
    pub fn read(file: &[u8]) -> Result<Self> {
        let g = gltf::Gltf::from_slice(file)?;
        let blob = g.blob.as_deref().context("no data in the GLB")?;
        let buffer = |b: gltf::Buffer| (b.index() == 0).then_some(blob);
        let mut names = HashMap::new();
        let mut parent = vec![None; g.nodes().len()];
        let (mut rest, mut groups) = (vec![], Vec::<Group>::new());
        for n in g.nodes() {
            let (t, r, s) = n.transform().decomposed();
            rest.push((Vec3::from(t), Quat::from_array(r).normalize(), s[0] > 0.5));
            for c in n.children() {
                ensure!(parent[c.index()].replace(n.index()).is_none(), "a node on two others");
            }
            let name = n.name().unwrap_or_default();
            names.insert(name.to_owned(), n.index());
            for p in n.mesh().iter().flat_map(|m| m.primitives()) {
                let extras = p.material().extras().as_ref().map_or("", |e| e.get());
                let blend = match extras {
                    _ if name == "backdrop" => Blend::Backdrop,
                    e if e.contains("\"add\"") => Blend::Add,
                    e if e.contains("\"half\"") => Blend::Half,
                    _ => Blend::Solid,
                };
                let k = groups.iter().position(|g| g.blend == blend).unwrap_or_else(|| {
                    groups.push(Group { blend, points: vec![], faces: vec![] });
                    groups.len() - 1
                });
                let group = &mut groups[k];
                let reader = p.reader(buffer);
                let base = group.points.len();
                let mut uv = reader.read_tex_coords(0).context("no texture coordinates")?.into_f32();
                let mut colour = reader.read_colors(0).map(|c| c.into_rgba_f32());
                let mut normal = reader.read_normals();
                let lit = normal.is_some();
                // (no light reaches those, only what surrounds them)
                let dim = extras.contains("\"psxAmbient\"");
                for pos in reader.read_positions().context("no positions")? {
                    group.points.push(Point {
                        pos: pos.into(),
                        normal: match normal.as_mut().and_then(Iterator::next) {
                            Some(_) if dim => Vec3::ZERO,
                            n => n.unwrap_or([0., 1., 0.]).into(),
                        },
                        lit,
                        uv: uv.next().context("too few texture coordinates")?,
                        colour: colour.as_mut().and_then(Iterator::next).unwrap_or([1.; 4]),
                        node: n.index(),
                    });
                }
                for i in reader.read_indices().context("no triangles")?.into_u32() {
                    ensure!((i as usize) < group.points.len() - base, "a triangle of points that are not there");
                    group.faces.push(base as u32 + i);
                }
            }
        }
        let mut order = Vec::<usize>::new();
        let mut placed = vec![false; rest.len()];
        while order.len() < rest.len() {
            let before = order.len();
            for (i, p) in parent.iter().enumerate() {
                if !placed[i] && p.is_none_or(|p| placed[p]) {
                    order.push(i);
                    placed[i] = true;
                }
            }
            ensure!(order.len() > before, "nodes that hang on each other");
        }
        let mut clips = HashMap::new();
        for a in g.animations() {
            let name = a.name().context("a clip without a name")?;
            let number: usize =
                name.split(' ').next().unwrap_or_default().parse().context("a clip without a number")?;
            let extras: Extras = serde_json::from_str(a.extras().as_ref().context("a clip without extras")?.get())?;
            let mut keys = vec![];
            for c in a.channels() {
                keys.push((
                    c.target().node().index(),
                    match c.reader(buffer).read_outputs().context("no keys")? {
                        ReadOutputs::Translations(v) => Keys::Move(v.map(Vec3::from).collect()),
                        ReadOutputs::Rotations(v) => {
                            Keys::Turn(v.into_f32().map(|q| Quat::from_array(q).normalize()).collect())
                        }
                        ReadOutputs::Scales(v) => Keys::Show(v.map(|s| s[0] > 0.5).collect()),
                        ReadOutputs::MorphTargetWeights(_) => continue,
                    },
                ));
            }
            // a track has one key, or one for each frame
            let long = |k: &(usize, Keys)| match &k.1 {
                Keys::Move(v) => v.len(),
                Keys::Turn(v) => v.len(),
                Keys::Show(v) => v.len(),
            };
            let frames = keys.iter().map(long).max().unwrap_or(1).max(1);
            ensure!(keys.iter().all(|k| [1, frames].contains(&long(k))), "{name}: keys missing");
            let clip = Clip {
                frames,
                round: extras.loop_start.map(|t| (t * 30.).round() as usize).filter(|t| *t < frames),
                sounds: extras.sounds,
                shots: extras.shots,
                strikes: extras.attacks,
                harm: extras.harm,
                keys,
            };
            clips.insert(number + if name.ends_with("after a hit") { AFTER } else { 0 }, clip);
        }
        #[derive(Default, Deserialize)]
        struct Scene {
            #[serde(default)]
            spheres: Spheres,
        }
        let scene = g.scenes().next().context("no scene")?;
        let spheres = scene.extras().as_ref().and_then(|e| serde_json::from_str::<Scene>(e.get()).ok());
        let backdrop = g.materials().find(|m| m.name() == Some("backdrop"));
        let sky =
            backdrop.and_then(|m| match m.pbr_metallic_roughness().base_color_texture()?.texture().source().source() {
                gltf::image::Source::View { view, .. } => {
                    blob.get(view.offset()..view.offset() + view.length()).map(<[u8]>::to_vec)
                }
                gltf::image::Source::Uri { .. } => None,
            });
        let spheres = spheres.unwrap_or_default().spheres;
        Ok(Self { names, parent, order, rest, groups, clips, spheres, sky })
    }

    /// Where every node is in this frame of a clip, or without one at rest.
    pub fn places(&self, at: Option<(&Clip, usize)>) -> Vec<Place> {
        let mut now = self.rest.clone();
        if let Some((clip, frame)) = at {
            for (node, keys) in &clip.keys {
                let n = &mut now[*node];
                match keys {
                    Keys::Move(v) => n.0 = v[frame.min(v.len() - 1)],
                    Keys::Turn(v) => n.1 = v[frame.min(v.len() - 1)],
                    Keys::Show(v) => n.2 = v[frame.min(v.len() - 1)],
                }
            }
        }
        self.hang(now)
    }
    /// The nodes when none is turned: every fighter upright, arms down.
    pub fn upright(&self) -> Vec<Place> {
        self.hang(self.rest.iter().map(|p| (p.0, Quat::IDENTITY, p.2)).collect())
    }
    fn hang(&self, mut now: Vec<Place>) -> Vec<Place> {
        for &i in &self.order {
            if let Some(p) = self.parent[i] {
                let (at, turn, _) = now[p];
                now[i] = (at + turn * now[i].0, (turn * now[i].1).normalize(), now[i].2);
            }
        }
        now
    }
    /// Between two frames of a clip; `on`: it goes round, if it can.
    pub fn pose(&self, clip: &Clip, frame: f32, on: bool) -> Vec<Place> {
        let last = clip.frames - 1;
        let whole = frame.max(0.) as usize;
        let (a, b) = match clip.round.filter(|_| on) {
            Some(r) => {
                let wrap = |f: usize| if f > last { r + (f - r) % (clip.frames - r) } else { f };
                (wrap(whole), wrap(whole + 1))
            }
            None => (whole.min(last), (whole + 1).min(last)),
        };
        let t = frame.max(0.).fract();
        let mut now = self.places(Some((clip, a)));
        if t > 0. && a != b {
            for (n, next) in now.iter_mut().zip(self.places(Some((clip, b)))) {
                (n.0, n.1) = (n.0.lerp(next.0, t), n.1.slerp(next.1, t));
            }
        }
        now
    }
}
