//! The skeleton: the stiff parts, as the disc's bones change their meaning from motion to motion and the parts do not.
use crate::{
    common,
    model::{Clip, Model, Place},
};
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec2, Vec3, Vec3Swizzles};
use ok_pak_common::rig::{Joint, Rig};

/// The parts that mean the same for everybody: what each is, and the one it hangs on.
const PARTS: [(usize, Option<Joint>, usize); 17] = {
    use Joint::*;
    [
        (4, Some(Hips), 4),
        (3, Some(Waist), 4),
        (2, Some(Chest), 3),
        (1, None, 2),
        (0, Some(Head), 1),
        (20, Some(ArmL), 2),
        (21, Some(ElbowL), 20),
        (22, Some(HandL), 21),
        (11, Some(ArmR), 2),
        (12, Some(ElbowR), 11),
        (13, Some(HandR), 12),
        (8, Some(ThighL), 4),
        (9, Some(KneeL), 8),
        (10, Some(FootL), 9),
        (5, Some(ThighR), 4),
        (6, Some(KneeR), 5),
        (7, Some(FootR), 6),
    ]
};
pub const HEAD: usize = 4;
const FEET: [usize; 2] = [13, 16];
/// The leg whose joints the upright pose shows rightly, and the other, their first joints.
const LEGS: [usize; 2] = [11, 14];

/// A joint: the part that turns about it.
#[derive(Clone)]
struct Turn {
    node: usize,
    /// Its place in the part's own space.
    pivot: Vec3,
    /// Cloth and hair, on which joint and how.
    on: Option<(usize, Mat4)>,
}

pub struct Body {
    turns: Vec<Turn>,
    bind: Vec<Mat4>,
    parent: Vec<Option<usize>>,
    /// The joint of each node that has any points.
    pub joint: Vec<Option<usize>>,
    /// All that goes with the head.
    head: Vec<usize>,
    pub root: usize,
    pelvis: usize,
    /// From between the feet to the pelvis, as they stand.
    stand: Vec2,
}

fn matrix(p: &Place) -> Mat4 {
    Mat4::from_rotation_translation(p.1, p.0)
}

impl Body {
    pub fn new(model: &Model) -> Result<Self> {
        let node = |name: String| model.names.get(&name).copied().with_context(|| format!("{name} is missing"));
        let stand = model.places(model.clips.get(&common::STAND).map(|c| (c, 0)));
        let upright = model.upright();
        let mut turns = vec![];
        for (part, ..) in PARTS {
            let node = node(format!("part_{part:02}"))?;
            let bone = model.parent[node].context("a part without a bone")?;
            let pivot = stand[node].1.inverse() * (stand[bone].0 - stand[node].0);
            turns.push(Turn { node, pivot, on: None });
        }
        let mirror = |v: Vec3, x: f32| Vec3::new(2. * x - v.x, v.y, v.z);
        // the right leg is the left one's mirror picture
        for k in 0..3 {
            let of = &turns[LEGS[0] + k];
            let pivot = mirror(of.pivot, 0.);
            turns[LEGS[1] + k].pivot = pivot;
        }
        let place = |t: &Turn| Mat4::from_translation(upright[t.node].0 + t.pivot);
        let mut bind: Vec<Mat4> = turns.iter().map(place).collect();
        let middle = bind[2].w_axis.x;
        for k in 0..3 {
            let of = bind[LEGS[0] + k].w_axis.truncate();
            bind[LEGS[1] + k] = Mat4::from_translation(mirror(of, middle));
        }
        // arms out to the sides, as other games' fighters have them
        for (first, turn) in [(5, -1.), (8, 1.)] {
            let at = bind[first].w_axis.truncate();
            let turn = Quat::from_rotation_z(turn * std::f32::consts::FRAC_PI_2);
            let out = Mat4::from_translation(at) * Mat4::from_quat(turn) * Mat4::from_translation(-at);
            (0..3).for_each(|k| bind[first + k] = out * bind[first + k]);
        }
        let which = |part: usize| PARTS.iter().position(|p| p.0 == part);
        let mut parent: Vec<_> = PARTS.iter().map(|p| which(p.2).filter(|_| p.0 != p.2)).collect();
        // everything else is on the nearest of these
        let mut joint = vec![None; model.parent.len()];
        turns.iter().enumerate().for_each(|(j, t)| joint[t.node] = Some(j));
        let on: Vec<_> = turns.iter().map(|t| model.parent[t.node]).collect();
        let mut seen = vec![false; joint.len()];
        model.groups.iter().flat_map(|g| &g.points).for_each(|p| seen[p.node] = true);
        let mut more: Vec<usize> = (0..joint.len()).filter(|n| seen[*n] && joint[*n].is_none()).collect();
        more.sort_unstable();
        for n in more {
            let mut bone = model.parent[n];
            let of = loop {
                match bone {
                    // (weapons are in the hand, not on the forearm that may be on the same bone)
                    Some(b) => match on.iter().rposition(|o| *o == Some(b)) {
                        Some(j) => break j,
                        None => bone = model.parent[b],
                    },
                    None => break 0,
                }
            };
            let way = matrix(&stand[turns[of].node]).inverse() * matrix(&stand[n]);
            let held = Mat4::from_translation(turns[of].pivot);
            joint[n] = Some(turns.len());
            bind.push(bind[of] * held.inverse() * way);
            parent.push(Some(of));
            let cloth = model.names.iter().any(|(name, i)| *i == n && !name.starts_with("part_"));
            turns.push(Turn { node: n, pivot: Vec3::ZERO, on: cloth.then_some((of, way)) });
        }
        // on the floor, over the middle
        let sole = |p: &&crate::model::Point| FEET.iter().any(|f| joint[p.node] == Some(*f));
        let points = model.groups.iter().flat_map(|g| &g.points);
        let low = points.filter(sole).fold(f32::MAX, |low, p| {
            let j = joint[p.node].unwrap_or(0);
            low.min(bind[j].transform_point3(p.pos - turns[j].pivot).y)
        });
        bind.iter_mut().for_each(|b| b.w_axis -= Vec3::new(middle, low, 0.).extend(0.));
        let head = (0..turns.len()).filter(|j| *j == HEAD || parent[*j] == Some(HEAD)).map(|j| turns[j].node).collect();
        let (pelvis, root) = (turns[0].node, node("bone_00".into())?);
        let feet = FEET.map(|f| stand[turns[f].node].0 + stand[turns[f].node].1 * turns[f].pivot);
        let stand = stand[pelvis].0.xz() - feet[0].midpoint(feet[1]).xz();
        Ok(Self { turns, bind, parent, joint, head, root, pelvis, stand })
    }
    pub fn rig(&self) -> Rig {
        let kinds = (0..self.turns.len()).map(|j| PARTS.get(j).and_then(|p| p.1)).collect();
        Rig::new(self.bind.clone(), self.parent.clone(), kinds, 1., None)
    }
    pub fn len(&self) -> usize {
        self.turns.len()
    }
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }
    /// A point of the model, as on its joint.
    pub fn local(&self, node: usize, p: Vec3) -> (usize, Vec3) {
        let j = self.joint[node].unwrap_or(0);
        (j, p - self.turns[j].pivot)
    }
    /// The joints of a pose. What is not seen is too small to see.
    pub fn joints(&self, pose: &[Place]) -> Vec<Mat4> {
        let one = |t: &Turn| {
            let p = &pose[t.node];
            let at = p.0 + p.1 * t.pivot;
            Mat4::from_scale_rotation_translation(Vec3::splat(if p.2 { 1. } else { 1e-4 }), p.1, at)
        };
        self.turns.iter().map(one).collect()
    }
    pub fn head(&self, pose: &[Place]) -> Vec3 {
        // (the joint is under the skull)
        let p = &pose[self.turns[HEAD].node];
        p.0 + p.1 * (self.turns[HEAD].pivot + Vec3::Y * 0.1)
    }
    pub fn hips(&self, pose: &[Place]) -> Vec3 {
        pose[self.pelvis].0
    }
    /// Whether they look up as they lie.
    pub fn upwards(&self, pose: &[Place]) -> bool {
        (pose[self.turns[2].node].1 * Vec3::Z).y > 0.
    }
    pub fn gaze(&self, pose: &mut [Place], turn: Quat) {
        let p = &pose[self.turns[HEAD].node];
        let at = p.0 + p.1 * self.turns[HEAD].pivot;
        for n in &self.head {
            let p = &mut pose[*n];
            (p.0, p.1) = (at + turn * (p.0 - at), turn * p.1);
        }
    }
    /// What the motion does to where they stand: along the floor, and how high.
    pub fn path(&self, pose: &[Place]) -> Vec3 {
        let at = pose[self.pelvis].0.xz() - self.stand;
        Vec3::new(at.x, pose[self.root].0.y, at.y)
    }
    /// The nodes in a motion's own space. The disc's own places for cloth are of its standing skeleton.
    pub fn pose(&self, model: &Model, clip: &Clip, frame: f32, on: bool) -> Vec<Place> {
        let mut pose = model.pose(clip, frame, on);
        for t in &self.turns {
            if let Some((of, way)) = &t.on {
                let m = matrix(&pose[self.turns[*of].node]) * *way;
                (pose[t.node].0, pose[t.node].1) = (m.w_axis.truncate(), Quat::from_mat4(&m).normalize());
            }
        }
        pose
    }
}
