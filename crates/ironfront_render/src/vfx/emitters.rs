use glam::Vec2;
use ironfront_core::{angle_to_vec2, visual_vertical_lift, FactionId, FlightState, TerrainType};
use ironfront_data::{DataRegistry, EffectTemplate, EmitterTrigger, TrailStyle};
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
            let ground_tier = world.map.tier_at_world(pos);
            let draw_pos = pos + Vec2::new(0.0, -visual_vertical_lift(alt, ground_tier));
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

        // 2. Projectile In-Flight Smoke / Tracer / Mach Ring / Bubble Trails (frustum + FoW + load-capped!)
        let prev_t = self.trail_clock;
        self.trail_clock += dt;
        let trail_interval = if world.projectiles.len() > 220 { 0.065 } else { 0.036 };
        if (self.trail_clock / trail_interval).floor() > (prev_t / trail_interval).floor() {
            let mut trail_emitted = 0usize;
            for p in &world.projectiles {
                if trail_emitted >= 110 {
                    break;
                }
                if !p.alive || !in_view(p.pos) || !fog_visible(p.pos) {
                    continue;
                }
                let draw_p = p.pos - Vec2::new(0.0, p.height);
                let fwd_ang = p.vel.to_angle();
                let back_ang = fwd_ang + std::f32::consts::PI;

                // Optional custom TOML trail template takes priority if configured on the weapon
                let custom_tpl = registry
                    .get(p.source_def)
                    .weapons
                    .get(p.weapon_idx as usize)
                    .and_then(|w| w.trail_effect.as_deref())
                    .and_then(|k| registry.effect(k));
                if let Some(tpl) = custom_tpl {
                    self.spawn_from_template(tpl, draw_p, back_ang, 1.0, TerrainType::Grass);
                    trail_emitted += 1;
                    continue;
                }

                // Built-in caliber-graded flight trail choreography (`TrailStyle`)!
                match p.trail_style {
                    TrailStyle::None => {}
                    TrailStyle::LightTracer => {
                        self.push_particle(Particle {
                            pos: draw_p - p.vel.normalize_or_zero() * 4.0,
                            vel: Vec2::ZERO,
                            angle: fwd_ang,
                            size: Vec2::new(7.5, 1.1),
                            grow: -10.0,
                            color: [1.0, 0.90, 0.56, 0.55],
                            life: 0.07,
                            max_life: 0.07,
                            shape: 2,
                        });
                        trail_emitted += 1;
                    }
                    TrailStyle::ShellWisp => {
                        let sv = (self.rng.next_f32() * 3.0) as u8;
                        let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let rspin = self.rng.range_f32(-1.0, 1.0);
                        self.push_sprite_fx(SpriteEffect {
                            pos: draw_p,
                            vel: angle_to_vec2(back_ang) * 10.0,
                            drag: 3.0,
                            angle: rang,
                            spin: rspin,
                            size: Vec2::splat(4.5),
                            grow: 9.0,
                            tint: [0.82, 0.80, 0.76, 0.36],
                            life: 0.24,
                            max_life: 0.24,
                            anim: SpriteAnimKind::SmokePuff(sv),
                            custom_key: None,
                            fade_out: true,
                        });
                        trail_emitted += 1;
                    }
                    TrailStyle::HeavySmoke | TrailStyle::ArtillerySmoke => {
                        let sv = (self.rng.next_f32() * 3.0) as u8;
                        let sz = if p.trail_style == TrailStyle::HeavySmoke { 7.5 } else { 6.2 };
                        let v_ang = back_ang + self.rng.range_f32(-0.25, 0.25);
                        let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let rspin = self.rng.range_f32(-1.4, 1.4);
                        self.push_sprite_fx(SpriteEffect {
                            pos: draw_p,
                            vel: angle_to_vec2(v_ang) * 14.0,
                            drag: 2.2,
                            angle: rang,
                            spin: rspin,
                            size: Vec2::splat(sz),
                            grow: 15.0,
                            tint: [0.78, 0.76, 0.72, 0.56],
                            life: 0.52,
                            max_life: 0.52,
                            anim: SpriteAnimKind::SmokePuff(sv),
                            custom_key: None,
                            fade_out: true,
                        });
                        trail_emitted += 1;
                    }
                    TrailStyle::RailgunIon => {
                        // Iconic hypervelocity Mach condensation ring + ionized cyan streak!
                        self.push_sprite_fx(SpriteEffect {
                            pos: draw_p,
                            vel: Vec2::ZERO,
                            drag: 0.0,
                            angle: fwd_ang,
                            spin: 0.0,
                            size: Vec2::splat(16.0),
                            grow: 32.0,
                            tint: [0.58, 0.96, 1.0, 0.78],
                            life: 0.16,
                            max_life: 0.16,
                            anim: SpriteAnimKind::Static("fx_mach_ring"),
                            custom_key: None,
                            fade_out: true,
                        });
                        let v_ang = back_ang + self.rng.range_f32(-0.3, 0.3);
                        self.push_particle(Particle {
                            pos: draw_p,
                            vel: angle_to_vec2(v_ang) * 22.0,
                            angle: fwd_ang,
                            size: Vec2::new(10.0, 1.6),
                            grow: -6.0,
                            color: [0.55, 0.98, 1.0, 0.85],
                            life: 0.15,
                            max_life: 0.15,
                            shape: 2,
                        });
                        trail_emitted += 1;
                    }
                    TrailStyle::MissilePlume => {
                        let sv = (self.rng.next_f32() * 3.0) as u8;
                        let fv = (self.rng.next_f32() * 3.0) as u8;
                        let pdir = p.vel.normalize_or_zero();
                        // Crisp pixel-art Mach-diamond rocket thruster flame (NO plain orange circle!)
                        self.push_sprite_fx(SpriteEffect {
                            pos: draw_p - pdir * 7.0,
                            vel: angle_to_vec2(back_ang) * 26.0,
                            drag: 2.5,
                            angle: fwd_ang,
                            spin: 0.0,
                            size: Vec2::new(11.0, 6.0),
                            grow: -14.0,
                            tint: [1.0, 0.95, 0.85, 0.95],
                            life: 0.08,
                            max_life: 0.08,
                            anim: SpriteAnimKind::JetFlame(fv),
                            custom_key: None,
                            fade_out: true,
                        });
                        let v_ang = back_ang + self.rng.range_f32(-0.3, 0.3);
                        let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let rspin = self.rng.range_f32(-1.8, 1.8);
                        self.push_sprite_fx(SpriteEffect {
                            pos: draw_p - pdir * 7.5,
                            vel: angle_to_vec2(v_ang) * 18.0,
                            drag: 2.5,
                            angle: rang,
                            spin: rspin,
                            size: Vec2::splat(6.5),
                            grow: 15.0,
                            tint: [0.92, 0.92, 0.90, 0.68],
                            life: 0.62,
                            max_life: 0.62,
                            anim: SpriteAnimKind::SmokePuff(sv),
                            custom_key: None,
                            fade_out: true,
                        });
                        trail_emitted += 1;
                    }
                    TrailStyle::TorpedoBubbles => {
                        // Crisp pixel-art subsurface rising bubble cluster stream (NO geometric ring!)
                        let ox = self.rng.range_f32(-2.0, 2.0);
                        let oy = self.rng.range_f32(-2.0, 2.0);
                        let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        self.push_sprite_decal(SpriteEffect {
                            pos: draw_p + Vec2::new(ox, oy),
                            vel: angle_to_vec2(back_ang) * 12.0,
                            drag: 1.8,
                            angle: rang,
                            spin: 0.5,
                            size: Vec2::splat(7.5),
                            grow: 4.5,
                            tint: [0.88, 0.98, 1.0, 0.70],
                            life: 0.65,
                            max_life: 0.65,
                            anim: SpriteAnimKind::Static("fx_bubble_cluster"),
                            custom_key: None,
                            fade_out: true,
                        });
                        trail_emitted += 1;
                    }
                }
            }
        }
    }

}
