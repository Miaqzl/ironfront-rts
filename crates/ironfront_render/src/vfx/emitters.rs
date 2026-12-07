use glam::Vec2;
use ironfront_core::{angle_to_vec2, FactionId, FlightState, TerrainType};
use ironfront_data::{DataRegistry, EffectTemplate, EmitterTrigger};
use ironfront_sim::SimWorld;

use crate::camera::Camera2D;

use super::movement_fx::terrain_vfx_colors;
use super::{Particle, SpriteAnimKind, SpriteEffect, VfxSystem};

impl VfxSystem {
    pub fn spawn_from_template(
        &mut self,
        tpl: &EffectTemplate,
        pos: Vec2,
        base_angle: f32,
        scale: f32,
        terrain: TerrainType,
    ) {
        let count = tpl.count.max(1);
        let spread_rad = tpl.spread_deg.to_radians();
        let (terrain_dust, _) = terrain_vfx_colors(terrain);
        let shape = tpl.shape.shape_id();

        for _ in 0..count {
            let a = base_angle + self.rng.range_f32(-spread_rad, spread_rad);
            let spd = (tpl.speed + self.rng.range_f32(-tpl.speed_jitter, tpl.speed_jitter))
                .max(0.0)
                * scale;
            let life = (tpl.life + self.rng.range_f32(-tpl.life_jitter, tpl.life_jitter))
                .max(0.05);
            let mut col = tpl.color_start;
            if tpl.terrain_tinted {
                col[0] = col[0] * 0.45 + terrain_dust[0] * 0.55;
                col[1] = col[1] * 0.45 + terrain_dust[1] * 0.55;
                col[2] = col[2] * 0.45 + terrain_dust[2] * 0.55;
            }
            if let Some(ref skey) = tpl.sprite_key {
                let fx = SpriteEffect {
                    pos,
                    vel: angle_to_vec2(a) * spd,
                    drag: 1.6,
                    angle: self.rng.range_f32(0.0, std::f32::consts::TAU),
                    spin: self.rng.range_f32(-1.4, 1.4),
                    size: Vec2::new(tpl.size[0] * scale, tpl.size[1] * scale),
                    grow: tpl.grow * scale,
                    tint: col,
                    life,
                    max_life: life,
                    anim: SpriteAnimKind::SmokePuff(0),
                    custom_key: Some(skey.clone()),
                    fade_out: true,
                };
                if tpl.decal {
                    self.push_sprite_decal(fx);
                } else {
                    self.push_sprite_fx(fx);
                }
            } else {
                let p = Particle {
                    pos,
                    vel: angle_to_vec2(a) * spd,
                    angle: a,
                    size: Vec2::new(tpl.size[0] * scale, tpl.size[1] * scale),
                    grow: tpl.grow * scale,
                    color: col,
                    life,
                    max_life: life,
                    shape,
                };
                if tpl.decal {
                    self.push_decal(p);
                } else {
                    self.push_particle(p);
                }
            }
        }
    }

    /// Frustum-culled, Fog-of-War-culled, Zoom-LOD-culled render-side driver for:
    /// - Data-driven unit/building `[[emitters]]` (exhaust grilles, heat vents, damage smoke/sparks!)
    /// - Data-driven projectile in-flight trails (`weapon.trail_effect`: missiles, shells, torpedoes!)
    /// ZERO simulation cost and zero cost for off-screen / zoomed-out 10,000-unit armies!
    pub fn update_unit_emitters_and_trails(
        &mut self,
        world: &SimWorld,
        registry: &DataRegistry,
        camera: &Camera2D,
        fog_perspective: Option<FactionId>,
        dt: f32,
    ) {
        let prev_clock = self.emitter_clock;
        self.emitter_clock += dt;
        let (vmin, vmax) = camera.visible_bounds(90.0);
        let in_view = |p: Vec2| p.x >= vmin.x && p.x <= vmax.x && p.y >= vmin.y && p.y <= vmax.y;
        let fog_visible = |p: Vec2| match fog_perspective {
            None => true,
            Some(vf) => world.fog.is_visible(vf, p),
        };

        // 1. Unit & Building Mount-Point Emitters (frustum + FoW + zoom LOD!)
        let mut emitted = 0usize;
        let max_per_frame = 220usize;
        for idx in 0..world.units.len() {
            if emitted >= max_per_frame {
                break;
            }
            if !world.units.alive[idx] {
                continue;
            }
            let def = registry.get(world.units.def_id[idx]);
            if def.emitters.is_empty() {
                continue;
            }
            let pos = world.units.pos[idx];
            if !in_view(pos) {
                continue;
            }
            if let Some(vf) = fog_perspective {
                if !world.is_ally(world.units.faction[idx], vf) && !world.fog.is_visible(vf, pos) {
                    continue;
                }
            }

            let heading = world.units.heading[idx];
            let hull_fwd = angle_to_vec2(heading);
            let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
            let alt = world.units.altitude[idx];
            let draw_pos = pos + Vec2::new(0.0, -alt * 0.35);
            let comp = world.units.build_completion[idx];
            let max_hp = world.units.effective_max_hp(idx, def, registry).max(1.0);
            let hp_frac = world.units.hp[idx] / max_hp;
            let spd = world.units.vel[idx].length();
            let fstate = world.units.flight_state[idx];
            let charging = world.units.weapon_charge[idx] > 0.01;
            let terrain = world.map.terrain_at_world(pos);

            for (ei, em) in def.emitters.iter().enumerate() {
                if camera.zoom < em.min_zoom {
                    continue;
                }
                let active = match em.trigger {
                    EmitterTrigger::Always => comp >= 0.99,
                    EmitterTrigger::Moving => comp >= 0.99 && spd >= em.min_speed.max(6.0),
                    EmitterTrigger::Idle => comp >= 0.99 && spd < 6.0,
                    EmitterTrigger::DamagedBelow => comp >= 0.99 && hp_frac < em.hp_threshold,
                    EmitterTrigger::Charging => comp >= 0.99 && charging,
                    EmitterTrigger::TakingOffOrLanding => {
                        matches!(fstate, FlightState::TakingOff | FlightState::Landing)
                    }
                    EmitterTrigger::UnderConstruction => comp < 0.99,
                };
                if !active {
                    continue;
                }
                let interval = em.interval.max(0.04);
                // Deterministic staggered phase per unit+emitter so 50 tanks never puff in lockstep!
                let phase = ((idx.wrapping_mul(31) ^ ei.wrapping_mul(17)) % 97) as f32 * 0.013;
                let prev_step = ((prev_clock + phase) / interval).floor() as i64;
                let curr_step = ((self.emitter_clock + phase) / interval).floor() as i64;
                if curr_step <= prev_step {
                    continue;
                }
                let Some(tpl) = registry.effect(&em.effect) else {
                    continue;
                };

                let (base_pos, base_ang) = if let Some(ti) = em.attach_to_turret {
                    let m_off = def
                        .weapons
                        .get(ti)
                        .map_or([0.0, 0.0], |w| w.mount_offset);
                    let m_world = draw_pos + hull_fwd * m_off[0] + hull_right * m_off[1];
                    let tang = if ti == 0 {
                        world.units.turret_angle[idx]
                    } else {
                        world
                            .units
                            .extra_turrets[idx]
                            .get(ti - 1)
                            .map_or(heading, |e| e.angle)
                    };
                    let tf = angle_to_vec2(tang);
                    let tr = Vec2::new(-tf.y, tf.x);
                    (m_world + tf * em.offset[0] + tr * em.offset[1], tang)
                } else {
                    (
                        draw_pos + hull_fwd * em.offset[0] + hull_right * em.offset[1],
                        heading,
                    )
                };

                let emit_angle = base_ang + em.dir_angle_deg.to_radians();
                self.spawn_from_template(tpl, base_pos, emit_angle, em.scale, terrain);
                emitted += 1;
                if emitted >= max_per_frame {
                    break;
                }
            }
        }

        // 2. Projectile In-Flight Smoke / Bubble Trails (frustum + FoW culled!)
        let prev_t = self.trail_clock;
        self.trail_clock += dt;
        let trail_interval = 0.045;
        if (self.trail_clock / trail_interval).floor() > (prev_t / trail_interval).floor() {
            let mut trail_emitted = 0usize;
            for p in &world.projectiles {
                if trail_emitted >= 90 {
                    break;
                }
                if !p.alive || !in_view(p.pos) || !fog_visible(p.pos) {
                    continue;
                }
                let Some(w) = registry
                    .get(p.source_def)
                    .weapons
                    .get(p.weapon_idx as usize)
                else {
                    continue;
                };
                let Some(trail_key) = w.trail_effect.as_deref() else {
                    continue;
                };
                let Some(tpl) = registry.effect(trail_key) else {
                    continue;
                };
                let draw_p = p.pos - Vec2::new(0.0, p.height);
                let back_ang = p.vel.to_angle() + std::f32::consts::PI;
                self.spawn_from_template(tpl, draw_p, back_ang, 1.0, TerrainType::Grass);
                trail_emitted += 1;
            }
        }
    }

}
