//! Keep only the active arena and up to two fighters resident.
use crate::{Arena, Fighter, Pick, fight::Fight, model::Model, moves::Style};
use anyhow::{Context, Result};
use glam::{Vec2, Vec3};
use kumite_sdk::scene::{self, Light, Scene, Shadow};

#[derive(Default)]
pub struct View {
    slots: [Option<Model>; 3],
    previous_top: Option<(u32, f32)>,
}
fn world(p: Vec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, p.y)
}

impl View {
    fn model(&mut self, slot: usize, path: &str, costume: usize, clips: &[crate::Clip]) -> Result<&mut Model> {
        let entry = &mut self.slots[slot];
        if entry.as_ref().is_none_or(|m| m.file != path || m.costume != costume) {
            *entry = None;
            *entry = Some(Model::load(path, slot as u32, costume, clips).with_context(|| format!("Loading {path}"))?);
        }
        entry.as_mut().context("Missing model")
    }
    pub fn preview_actor(&mut self, fighter: &Fighter, pick: Pick) -> Result<()> {
        self.model(1, &fighter.file, pick.costume, &fighter.clips)?;
        Ok(())
    }
    pub fn prepare(&mut self, side: usize, fighter: &Fighter, pick: Pick) -> Result<Style> {
        self.previous_top = None;
        let model = self.model(side + 1, &fighter.file, pick.costume, &fighter.clips)?;
        Style::load(model, &fighter.clips)
    }
    pub fn cues(&self, side: usize, clip: usize, tick: u32, looping: bool, bank: &crate::Bank) {
        if let Some(m) = &self.slots[side + 1] {
            for id in m.cues(clip, tick, looping) {
                if let Some(item) = bank.ids.get(&id.to_string()) {
                    crate::play(&format!("sounds/{}/{item:03}.wav", bank.bank), 0.78);
                }
            }
        }
    }
    fn show(&self, eye: Vec3, aim: Vec3, positions: &[Vec2], tick: u32) -> Scene {
        let mut s = Scene::new(eye.into(), aim.into(), 0.61);
        s.background = Some([11, 16, 32]);
        s.tick = tick;
        s.ambient = [0.83, 0.83, 0.84];
        let dir = [0.4, 0.84, 0.36];
        s.lights[0] = Light { toward: dir, color: [0.34, 0.33, 0.32] };
        if let Some(p) = positions.first() {
            s.shadow = Some(Shadow {
                toward: dir,
                floor: 0.,
                alpha: 0.52,
                around: [*p, *positions.last().unwrap_or(p)].map(|p| world(p, 0.).to_array()),
            });
        }
        for m in self.slots.iter().take(1 + positions.len()).flatten() {
            s.meshes.extend_from_slice(&m.meshes);
        }
        scene::show(Some(s.clone()));
        s
    }
    pub fn battle(&mut self, arena: &Arena, f: &Fight, aspect: f32) -> Result<Scene> {
        self.model(0, &arena.file, 0, &[])?;
        let axis = f.axis();
        let at = f.players.map(|p| p.pos);
        let mut top = 0.0f32;
        for (i, p) in f.players.iter().enumerate() {
            let model = self.slots[i + 1].as_mut().context("Missing fighter")?;
            let (clip, repeat) = f.styles[i].motion(p.action);
            let facing = p.facing(if i == 0 { axis } else { -axis });
            top = top.max(model.pose(
                world(p.draw_pos() + facing.rotate(model.origin(clip)), p.lift()),
                facing,
                clip,
                p.motion_tick(),
                repeat,
            )?);
        }
        let mid = (at[0] + at[1]) * 0.5;
        let gap = at[0].distance(at[1]);
        // Open up immediately for high jumps. Ease back after a landing
        // or a raised weapon so the framing doesn't snap on clip changes.
        if let Some((then, old)) = self.previous_top
            && let Some(dt) = f.ticks.checked_sub(then)
        {
            top = top.max(old - 0.065 * dt as f32);
        }
        self.previous_top = Some((f.ticks, top));
        let (d, aim) = framing(gap, aspect, top);
        Ok(self.show(world(mid + axis.perp() * d, aim + 0.41 + d * 0.05), world(mid, aim), &at, f.ticks))
    }
    pub fn pair(&mut self, arena: &Arena, pair: [(&Fighter, Pick); 2], tick: u32) -> Result<()> {
        self.model(0, &arena.file, 0, &[])?;
        let at = [Vec2::new(-1.14, 0.), Vec2::new(1.14, 0.)];
        for (i, (actor, pick)) in pair.into_iter().enumerate() {
            let model = self.model(i + 1, &actor.file, pick.costume, &actor.clips)?;
            let angle = (0.40 + 0.25 * (tick as f32 * 0.024).sin()) * if i == 0 { 1. } else { -1. };
            let face = Vec2::new(angle.sin(), angle.cos());
            let clip = actor.clips.iter().position(|c| c.group == "Stand").unwrap_or(0);
            model.pose(world(at[i] + face.rotate(model.origin(clip)), 0.), face, clip, tick, true)?;
        }
        self.show(Vec3::new(0., 1.29, 6.32), Vec3::Y * 0.43, &at, tick);
        Ok(())
    }
    pub fn preview(
        &mut self,
        arena: &Arena,
        actor: Option<(&Fighter, Pick, usize)>,
        [yaw, distance, height]: [f32; 3],
        tick: u32,
    ) -> Result<()> {
        self.model(0, &arena.file, 0, &[])?;
        let mut actors = vec![];
        let mut lift = 0.;
        if let Some((fighter, pick, clip)) = actor {
            let model = self.model(1, &fighter.file, pick.costume, &fighter.clips)?;
            let top = model.pose(Vec3::ZERO, Vec2::Y, clip, tick, true)?;
            // Keep the gallery's manual zoom while following airborne moves.
            if height > 0.5 {
                lift = (top - 2.3).max(0.) * 0.8;
            }
            actors.push(Vec2::ZERO);
        }
        let eye = Vec2::new(yaw.sin(), yaw.cos()) * distance;
        self.show(
            world(eye, if actor.is_some() { 1.29 + lift } else { 2.65 }),
            Vec3::Y * (height + lift),
            &actors,
            tick,
        );
        Ok(())
    }
}

// At a vertical field of view of 0.61 radians, reserve the upper 15% for
// gauges and the bottom 7% for the mode label. Track the taller pose.
fn framing(gap: f32, aspect: f32, top: f32) -> (f32, f32) {
    let distance = ((gap + 2.45) / (aspect * 0.60)).max(4.35 + gap * 0.30).max(2.31 * top);
    (distance, (top * 0.56).max(0.91))
}

#[test]
fn jump_stays_below_gauges_with_floor_visible() {
    for top in [1.6, 2.1, 3.7, 5.2] {
        let (d, aim) = framing(1.25, 16. / 9., top);
        let eye = aim + 0.41 + d * 0.05;
        let angle = (eye - aim).atan2(d);
        let screen = |y: f32| 0.5 - 0.5 * (angle + (y - eye).atan2(d)).tan() / (0.61f32 * 0.5).tan();
        assert!(screen(top) > 0.15 && screen(0.) < 0.93);
    }
}
