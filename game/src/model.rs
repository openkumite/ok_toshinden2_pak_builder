//! The converter's GLBs have rigid mesh nodes. Keep vertices in their local
//! coordinates, including parts hidden by zero scale in the standing pose.
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec2, Vec3};
use gltf::animation::util::ReadOutputs;
use kumite_sdk::scene::{self, Filter, Surface, Vertex};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Transform {
    t: Vec3,
    r: Quat,
    s: Vec3,
}
enum Keys {
    Move(Vec<Vec3>),
    Turn(Vec<Quat>),
    Show(Vec<Vec3>),
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Events {
    loop_start: Option<f32>,
    sounds: Vec<(u32, i32)>,
}
struct Motion {
    channels: Vec<(usize, Keys)>,
    origin: Vec2,
    frames: u32,
    repeat: Option<u32>,
    sounds: Vec<(u32, i32)>,
}

impl Motion {
    // Clips contain either a single key or one key per 30 Hz frame.
    fn sample(&self, tick: u32, looping: bool) -> (usize, f32) {
        let mut frame = tick / 2;
        if frame >= self.frames {
            let first = if looping { Some(self.repeat.unwrap_or(0)) } else { self.repeat };
            frame = first.map_or(self.frames - 1, |start| start + (frame - start) % (self.frames - start));
        }
        (frame as usize, (tick % 2) as f32 * 0.5)
    }
    fn apply(&self, local: &mut [Transform], frame: usize, f: f32) {
        for (i, keys) in &self.channels {
            let n = &mut local[*i];
            let pair = |len: usize| (frame.min(len - 1), (frame + 1).min(len - 1));
            match keys {
                Keys::Move(v) => {
                    let (a, b) = pair(v.len());
                    n.t = v[a].lerp(v[b], f);
                }
                Keys::Turn(v) => {
                    let (a, b) = pair(v.len());
                    n.r = v[a].slerp(v[b], f);
                }
                // Visibility is STEP. Interpolating would briefly shrink weapons.
                Keys::Show(v) => n.s = v[pair(v.len()).0],
            }
        }
    }
}

#[derive(Default)]
struct Batch {
    points: Vec<Vertex>,
    owners: Vec<usize>,
    indices: Vec<u32>,
}
pub struct Model {
    pub file: String,
    pub costume: usize,
    pub meshes: Vec<u32>,
    rest: Vec<Transform>,
    order: Vec<(usize, Option<usize>)>,
    clips: Vec<Motion>,
    local: Batch,
    posed: Vec<Vertex>,
}

impl Drop for Model {
    fn drop(&mut self) {
        for &id in &self.meshes {
            scene::mesh(id, 0, Surface::Scenery, false, &[], &[]);
            scene::material(id, [0, 0], Filter::Sharp, &[]);
        }
    }
}

impl Model {
    pub fn load(path: &str, slot: u32, costume: usize, clips: &[crate::Clip]) -> Result<Self> {
        let actor = !clips.is_empty();
        let g = gltf::Gltf::from_slice(&crate::read(path)?)?;
        let blob = g.blob.as_deref().context("Missing GLB buffer")?;
        let buffer = |b: gltf::Buffer| (b.index() == 0).then_some(blob);
        let mut rest = vec![];
        let mut parent = vec![None; g.nodes().len()];
        let mut batches = BTreeMap::<usize, Batch>::new();
        for n in g.nodes() {
            let (t, r, s) = n.transform().decomposed();
            rest.push(Transform { t: t.into(), r: Quat::from_array(r).normalize(), s: s.into() });
            for c in n.children() {
                ensure!(parent[c.index()].replace(n.index()).is_none(), "Multiple parents");
            }
            let Some(mesh) = n.mesh() else { continue };
            for p in mesh.primitives() {
                let mat = p
                    .mappings()
                    .find(|m| m.variants().contains(&(costume as u32)))
                    .map_or_else(|| p.material(), |m| m.material());
                let tex = mat.pbr_metallic_roughness().base_color_texture().context("Missing atlas")?;
                let batch = batches.entry(tex.texture().source().index()).or_default();
                let reader = p.reader(buffer);
                let pos = reader.read_positions().context("Missing positions")?;
                let mut uv = reader.read_tex_coords(0).context("Missing UV")?.into_f32();
                let mut color = reader.read_colors(0).map(|v| v.into_rgba_f32());
                let mut normals = reader.read_normals();
                let base = batch.points.len() as u32;
                for xyz in pos {
                    let normal = normals.as_mut().and_then(Iterator::next).unwrap_or([0., 1., 0.]);
                    let color = color.as_mut().and_then(Iterator::next).unwrap_or([1.; 4]);
                    batch.points.push(Vertex {
                        pos: xyz,
                        uv: uv.next().context("Short UV array")?,
                        color,
                        material: [0., 0., 0., 1.],
                        normal: [normal[0], normal[1], normal[2], 0.],
                    });
                    batch.owners.push(n.index());
                }
                for i in reader.read_indices().context("Missing indices")?.into_u32() {
                    ensure!((i as usize) < batch.points.len() - base as usize, "Bad mesh index");
                    batch.indices.push(base + i);
                }
            }
        }
        // Bone numbers need not be in parent-first order.
        let mut order = vec![];
        let mut done = vec![false; rest.len()];
        while order.len() < rest.len() {
            let before = order.len();
            for (i, &p) in parent.iter().enumerate() {
                if !done[i] && p.is_none_or(|j| done[j]) {
                    order.push((i, p));
                    done[i] = true;
                }
            }
            ensure!(order.len() > before, "Cycle in skeleton");
        }
        ensure!(g.animations().len() == clips.len(), "Animation count mismatch");
        let mut animations = vec![];
        for (a, c) in g.animations().zip(clips) {
            ensure!(a.name() == Some(c.name.as_str()) && c.frames > 0, "Animation order mismatch");
            let events: Events = serde_json::from_str(a.extras().as_ref().context("Missing events")?.get())?;
            let repeat = events.loop_start.map(|t| (t * 30.).round() as u32).filter(|&t| t < c.frames);
            let mut channels = vec![];
            for channel in a.channels() {
                let length = channel.sampler().output().count();
                ensure!(length == 1 || length == c.frames as usize, "Unexpected key count");
                let keys = match channel.reader(buffer).read_outputs().context("Missing keyframes")? {
                    ReadOutputs::Translations(v) => Keys::Move(v.map(Vec3::from).collect()),
                    ReadOutputs::Rotations(v) => {
                        Keys::Turn(v.into_f32().map(|q| Quat::from_array(q).normalize()).collect())
                    }
                    ReadOutputs::Scales(v) => Keys::Show(v.map(Vec3::from).collect()),
                    _ => anyhow::bail!("Unsupported animation channel"),
                };
                channels.push((channel.target().node().index(), keys));
            }
            animations.push(Motion { frames: c.frames, channels, origin: Vec2::ZERO, repeat, sounds: events.sounds });
        }
        ensure!(!batches.is_empty() && batches.len() <= 2 && (!actor || batches.len() == 1), "Invalid atlas count");
        let mut model = Self {
            file: path.into(),
            costume,
            meshes: vec![],
            rest,
            order,
            clips: animations,
            local: Batch::default(),
            posed: vec![],
        };
        for (image, batch) in batches {
            let source = g.images().nth(image).context("Invalid texture")?;
            let gltf::image::Source::View { view, .. } = source.source() else {
                anyhow::bail!("Expected embedded PNG")
            };
            let bytes = blob.get(view.offset()..).and_then(|b| b.get(..view.length())).context("Invalid PNG offset")?;
            let png = crate::png(bytes)?;
            let id = slot * 4 + model.meshes.len() as u32;
            ensure!(scene::material(id, [png.width(), png.height()], Filter::Sharp, &png), "Texture rejected");
            model.meshes.push(id);
            let surface = if actor { Surface::Actor } else { Surface::Scenery };
            ensure!(scene::mesh(id, id, surface, actor, &batch.points, &batch.indices), "Mesh rejected");
            if actor {
                model.posed = batch.points.clone();
                model.local = batch;
            }
        }
        if let Some(idle) = clips.iter().position(|c| c.group == "Stand") {
            model.center_stance(idle);
        }
        Ok(model)
    }

    // The root pivot often sits in front of the feet. Use the midpoint of
    // the standing sole bounds for the simulation origin. Preserve each
    // clip's initial offset so a new pose doesn't move the fighter sideways.
    fn center_stance(&mut self, idle: usize) {
        let (world, root) = self.transforms(idle, 0, false, Mat4::IDENTITY);
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for (v, &i) in self.local.points.iter().zip(&self.local.owners) {
            let p = world[i].transform_point3(v.pos.into());
            let point = Vec2::new(p.z, -p.x);
            if p.y < 0.13 && point.length_squared() < 1.44 && world[i].x_axis.length_squared() > 0. {
                lo = lo.min(point);
                hi = hi.max(point);
            }
        }
        if !lo.is_finite() {
            return;
        }
        let center = root + (lo + hi) * 0.5;
        for motion in &mut self.clips {
            let initial = motion
                .channels
                .iter()
                .find_map(|(node, keys)| match keys {
                    Keys::Move(v) if *node == 0 => v.first().copied(),
                    _ => None,
                })
                .unwrap_or(self.rest[0].t);
            motion.origin = (Vec2::new(initial.z, -initial.x) - center).clamp_length_max(0.7);
        }
    }
    pub fn origin(&self, clip: usize) -> Vec2 {
        self.clips[clip].origin
    }

    pub fn cues(&self, clip: usize, tick: u32, looping: bool) -> impl Iterator<Item = i32> + '_ {
        let c = &self.clips[clip];
        let frame = c.sample(tick, looping).0 as u32;
        c.sounds.iter().filter_map(move |&(f, id)| {
            (tick.is_multiple_of(2) && f == frame && id >= 0 && (looping || c.repeat.is_some() || tick / 2 < c.frames))
                .then_some(id)
        })
    }

    // Remove horizontal travel from the mesh. The simulation applies that
    // displacement to the fighter and the camera together.
    fn transforms(&self, clip: usize, tick: u32, looping: bool, at: Mat4) -> (Vec<Mat4>, Vec2) {
        let mut local = self.rest.clone();
        let motion = &self.clips[clip];
        let (index, f) = motion.sample(tick, looping);
        motion.apply(&mut local, index, f);
        let path = Vec2::new(local[0].t.z, -local[0].t.x);
        local[0].t.x = 0.;
        local[0].t.z = 0.;
        let mut world = vec![Mat4::IDENTITY; local.len()];
        for &(i, parent) in &self.order {
            let Transform { t, r, s } = local[i];
            world[i] = parent.map_or(at, |p| world[p]) * Mat4::from_scale_rotation_translation(s, r, t);
        }
        (world, path)
    }

    /// Estimate strike timing and range from the posed mesh. Sample the middle
    /// of the swing so an outstretched sword at rest isn't an immediate hit.
    pub fn measure(&self, clip: usize) -> (Vec<Vec2>, u16, f32) {
        let n = self.clips[clip].frames * 2;
        let offset = self.origin(clip);
        let at = Mat4::from_translation(Vec3::new(-offset.y, 0., offset.x));
        let mut path = Vec::new();
        let mut best = (n as u16 / 3, 0.0f32);
        for tick in 0..n {
            let (world, root) = self.transforms(clip, tick, false, at);
            path.push(root);
            if tick % 2 == 0 && (n / 6..=n * 2 / 3).contains(&tick) {
                let mut reach = 0.0f32;
                for (v, &i) in self.local.points.iter().zip(&self.local.owners) {
                    let p = world[i].transform_point3(v.pos.into());
                    if p.x.abs() < 0.55 && (0.06..2.15).contains(&p.y) && world[i].x_axis.length_squared() > 0. {
                        reach = reach.max(p.z);
                    }
                }
                if reach > best.1 {
                    best = (tick as u16, reach)
                }
            }
        }
        (path, best.0, (best.1 + 0.30).clamp(1.15, 2.55))
    }

    /// The same vertical samples drive evasion and the airborne attack overlay.
    pub fn heights(&self, clip: usize) -> Vec<f32> {
        let motion = &self.clips[clip];
        let mut local = self.rest.clone();
        (0..motion.frames * 2)
            .map(|tick| {
                let (index, f) = motion.sample(tick, false);
                motion.apply(&mut local, index, f);
                local[0].t.y.max(0.)
            })
            .collect()
    }

    /// Pose the parts and report the highest visible point for the fight camera.
    pub fn pose(&mut self, pos: Vec3, face: Vec2, clip: usize, tick: u32, looping: bool) -> Result<f32> {
        let placement = Mat4::from_translation(pos) * Mat4::from_rotation_y(face.x.atan2(face.y));
        let (world, _) = self.transforms(clip, tick, looping, placement);
        let mut top = 0.0f32;
        for ((v, &i), out) in self.local.points.iter().zip(&self.local.owners).zip(&mut self.posed) {
            out.pos = world[i].transform_point3(v.pos.into()).to_array();
            if world[i].x_axis.length_squared() > 0. {
                top = top.max(out.pos[1]);
            }
            let normal = Vec3::new(v.normal[0], v.normal[1], v.normal[2]);
            out.normal = world[i].transform_vector3(normal).normalize_or_zero().extend(0.).to_array();
        }
        ensure!(scene::mesh_move(self.meshes[0], &self.posed), "Cannot pose {}", self.file);
        Ok(top)
    }
}
