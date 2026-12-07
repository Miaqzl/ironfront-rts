use glam::Vec2;
use ironfront_core::{angle_to_vec2, FactionId, FastRng, FlightState, TerrainType};
use ironfront_data::{DataRegistry, EffectTemplate, EmitterTrigger, MovementVfxKind, ProjectileKind};
use ironfront_sim::{NamedEffectSlot, SimWorld, VfxEvent};

use crate::camera::Camera2D;

#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub pos: Vec2,
    pub vel: Vec2,
    pub angle: f32,
    pub size: Vec2,
    pub grow: f32,
    pub color: [f32; 4],
    pub life: f32,
    pub max_life: f32,
    /// 0 = circle, 1 = ring, 2 = oriented rect
    pub shape: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Beam {
    pub from: Vec2,
    pub to: Vec2,
    pub width: f32,
    pub color: [f32; 4],
    pub life: f32,
    pub max_life: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteAnimKind {
    Static(&'static str),
    HeExplosion,
    WaterSplash,
    MetalSparks,
    EnergyImpact,
    SmokePuff(u8),
}

impl SpriteAnimKind {
    #[inline]
    pub fn resolve_key(self, progress: f32) -> &'static str {
        let p = progress.clamp(0.0, 0.999);
        match self {
            Self::Static(k) => k,
            Self::HeExplosion => match (p * 6.0) as usize {
                0 => "fx_exp_he_0",
                1 => "fx_exp_he_1",
                2 => "fx_exp_he_2",
                3 => "fx_exp_he_3",
                4 => "fx_exp_he_4",
                _ => "fx_exp_he_5",
            },
            Self::WaterSplash => match (p * 5.0) as usize {
                0 => "fx_exp_water_0",
                1 => "fx_exp_water_1",
                2 => "fx_exp_water_2",
                3 => "fx_exp_water_3",
                _ => "fx_exp_water_4",
            },
            Self::MetalSparks => match (p * 4.0) as usize {
                0 => "fx_hit_spark_0",
                1 => "fx_hit_spark_1",
                2 => "fx_hit_spark_2",
                _ => "fx_hit_spark_3",
            },
            Self::EnergyImpact => match (p * 4.0) as usize {
                0 => "fx_hit_energy_0",
                1 => "fx_hit_energy_1",
                2 => "fx_hit_energy_2",
                _ => "fx_hit_energy_3",
            },
            Self::SmokePuff(v) => match v % 3 {
                0 => "fx_smoke_0",
                1 => "fx_smoke_1",
                _ => "fx_smoke_2",
            },
        }
    }
}

/// Textured / animated pixel-art VFX sprite (explosions, craters, muzzle blasts, volumetric smoke, ricochet sparks).
#[derive(Debug, Clone)]
pub struct SpriteEffect {
    pub pos: Vec2,
    pub vel: Vec2,
    pub drag: f32,
    pub angle: f32,
    pub spin: f32,
    pub size: Vec2,
    pub grow: f32,
    pub tint: [f32; 4],
    pub life: f32,
    pub max_life: f32,
    pub anim: SpriteAnimKind,
    pub custom_key: Option<String>,
    pub fade_out: bool,
}

impl SpriteEffect {
    #[inline]
    pub fn sprite_key(&self) -> &str {
        if let Some(ref k) = self.custom_key {
            return k.as_str();
        }
        let progress = 1.0 - (self.life / self.max_life.max(0.001)).clamp(0.0, 1.0);
        self.anim.resolve_key(progress)
    }
}

/// High-capacity ring-buffer VFX manager for:
/// - Ground decals (footprints, tire/tank treads, snow tracks, naval wakes, pixel blast craters)
/// - Animated pixel-art sprite VFX (multi-frame HE explosions, water geysers, ricochet sparks, volumetric smoke)
/// - Airborne particles (brass casings, shrapnel streaks, dust/spray, shockwaves)
/// - Point-Defense interception lasers & beams
pub struct VfxSystem {
    pub decals: Vec<Particle>,
    pub particles: Vec<Particle>,
    pub sprite_decals: Vec<SpriteEffect>,
    pub sprite_effects: Vec<SpriteEffect>,
    pub beams: Vec<Beam>,
    decal_cursor: usize,
    particle_cursor: usize,
    sprite_decal_cursor: usize,
    sprite_fx_cursor: usize,
    max_decals: usize,
    max_particles: usize,
    max_sprite_decals: usize,
    max_sprite_fx: usize,
    rng: FastRng,
    emitter_clock: f32,
    trail_clock: f32,
}

impl VfxSystem {
    pub fn new(max_decals: usize, max_particles: usize) -> Self {
        let max_sprite_decals = 1500;
        let max_sprite_fx = 3000;
        Self {
            decals: Vec::with_capacity(max_decals),
            particles: Vec::with_capacity(max_particles),
            sprite_decals: Vec::with_capacity(max_sprite_decals),
            sprite_effects: Vec::with_capacity(max_sprite_fx),
            beams: Vec::with_capacity(1024),
            decal_cursor: 0,
            particle_cursor: 0,
            sprite_decal_cursor: 0,
            sprite_fx_cursor: 0,
            max_decals,
            max_particles,
            max_sprite_decals,
            max_sprite_fx,
            rng: FastRng::new(0xDEAD_BEEF_CAFE_BABEu64),
            emitter_clock: 0.0,
            trail_clock: 0.0,
        }
    }

    #[inline]
    fn push_sprite_decal(&mut self, fx: SpriteEffect) {
        if self.sprite_decals.len() < self.max_sprite_decals {
            self.sprite_decals.push(fx);
        } else {
            self.sprite_decals[self.sprite_decal_cursor] = fx;
            self.sprite_decal_cursor = (self.sprite_decal_cursor + 1) % self.max_sprite_decals;
        }
    }

    #[inline]
    fn push_sprite_fx(&mut self, fx: SpriteEffect) {
        if self.sprite_effects.len() < self.max_sprite_fx {
            self.sprite_effects.push(fx);
        } else {
            self.sprite_effects[self.sprite_fx_cursor] = fx;
            self.sprite_fx_cursor = (self.sprite_fx_cursor + 1) % self.max_sprite_fx;
        }
    }

    #[inline]
    fn push_decal(&mut self, p: Particle) {
        if self.decals.len() < self.max_decals {
            self.decals.push(p);
        } else {
            self.decals[self.decal_cursor] = p;
            self.decal_cursor = (self.decal_cursor + 1) % self.max_decals;
        }
    }

    #[inline]
    fn push_particle(&mut self, p: Particle) {
        if self.particles.len() < self.max_particles {
            self.particles.push(p);
        } else {
            self.particles[self.particle_cursor] = p;
            self.particle_cursor = (self.particle_cursor + 1) % self.max_particles;
        }
    }

    pub fn consume_events(&mut self, events: &[VfxEvent], registry: &DataRegistry) {
        for &ev in events {
            match ev {
                VfxEvent::MovementTrail {
                    pos,
                    heading,
                    vfx_kind,
                    terrain,
                    size,
                } => self.spawn_movement_vfx(pos, heading, vfx_kind, terrain, size),
                VfxEvent::NamedEffect {
                    pos,
                    angle,
                    def_id,
                    weapon_idx,
                    slot,
                    scale,
                } => {
                    let def = registry.get(def_id);
                    let effect_name = match slot {
                        NamedEffectSlot::Casing => def
                            .weapons
                            .get(weapon_idx as usize)
                            .and_then(|w| w.casing_effect.as_deref())
                            .unwrap_or("brass_casing"),
                        NamedEffectSlot::Impact => {
                            let Some(name) = def
                                .weapons
                                .get(weapon_idx as usize)
                                .and_then(|w| w.impact_effect.as_deref())
                            else {
                                continue;
                            };
                            name
                        }
                        NamedEffectSlot::WeldSparks => "weld_sparks",
                    };
                    if let Some(tpl) = registry.effect(effect_name) {
                        self.spawn_from_template(tpl, pos, angle, scale, TerrainType::Grass);
                    }
                }
                VfxEvent::CustomSfx { .. } => {}
                VfxEvent::MuzzleFlash {
                    pos,
                    angle,
                    kind,
                    scale,
                    ..
                } => {
                    let fwd = angle_to_vec2(angle);
                    let (tint, base_sz) = match kind {
                        ProjectileKind::Laser | ProjectileKind::Railgun => {
                            ([0.45, 0.96, 1.0, 0.95], 20.0)
                        }
                        ProjectileKind::Plasma => ([0.50, 0.88, 1.0, 0.95], 19.0),
                        ProjectileKind::Missile => ([1.0, 0.85, 0.65, 0.92], 17.0),
                        ProjectileKind::Shell => ([1.0, 0.96, 0.88, 1.0], 22.0),
                        _ => ([1.0, 0.95, 0.80, 0.92], 12.0),
                    };
                    let sz = base_sz * scale;
                    let key = if self.rng.next_f32() < 0.5 {
                        "fx_muzzle_0"
                    } else {
                        "fx_muzzle_1"
                    };
                    // Crisp multi-petal pixel-art cannon muzzle blast!
                    self.push_sprite_fx(SpriteEffect {
                        pos: pos + fwd * (sz * 0.32),
                        vel: fwd * 10.0,
                        drag: 2.0,
                        angle,
                        spin: 0.0,
                        size: Vec2::new(sz, sz),
                        grow: -24.0 * scale,
                        tint,
                        life: 0.09,
                        max_life: 0.09,
                        anim: SpriteAnimKind::Static(key),
                        custom_key: None,
                        fade_out: true,
                    });
                    // Crisp volumetric pixel gunsmoke puff for cannons, rifles & rockets
                    if matches!(
                        kind,
                        ProjectileKind::Bullet | ProjectileKind::Shell | ProjectileKind::Missile
                    ) {
                        let sv = (self.rng.next_f32() * 3.0) as u8;
                        let smoke_spd = 20.0 + self.rng.range_f32(0.0, 14.0);
                        let smoke_ang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let smoke_spin = self.rng.range_f32(-1.4, 1.4);
                        self.push_sprite_fx(SpriteEffect {
                            pos: pos + fwd * (sz * 0.25),
                            vel: fwd * smoke_spd,
                            drag: 3.0,
                            angle: smoke_ang,
                            spin: smoke_spin,
                            size: Vec2::splat(6.5 * scale),
                            grow: 14.0 * scale,
                            tint: [0.76, 0.74, 0.70, 0.52],
                            life: 0.36,
                            max_life: 0.36,
                            anim: SpriteAnimKind::SmokePuff(sv),
                            custom_key: None,
                            fade_out: true,
                        });
                    }
                }
                VfxEvent::PointDefenseBeam { from, to, color } => {
                    self.beams.push(Beam {
                        from,
                        to,
                        width: 2.6,
                        color,
                        life: 0.14,
                        max_life: 0.14,
                    });
                }
                VfxEvent::InterceptionBurst { pos } => {
                    // Crisp cyan/white mid-air interception spark ring
                    self.push_particle(Particle {
                        pos,
                        vel: Vec2::ZERO,
                        angle: 0.0,
                        size: Vec2::splat(6.0),
                        grow: 75.0,
                        color: [0.45, 1.0, 0.95, 0.95],
                        life: 0.18,
                        max_life: 0.18,
                        shape: 1,
                    });
                    for _ in 0..4 {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(30.0, 90.0);
                        self.push_particle(Particle {
                            pos,
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::splat(3.5),
                            grow: -4.0,
                            color: [1.0, 0.95, 0.65, 1.0],
                            life: 0.22,
                            max_life: 0.22,
                            shape: 0,
                        });
                    }
                }
                VfxEvent::ShieldHit { pos, radius } => {
                    // Ultra-thin crisp energy shield impact ripple (shape: 3, never a solid ball!)
                    self.push_particle(Particle {
                        pos,
                        vel: Vec2::ZERO,
                        angle: 0.0,
                        size: Vec2::splat(radius * 2.15),
                        grow: 8.0,
                        color: [0.30, 0.92, 1.0, 0.65],
                        life: 0.16,
                        max_life: 0.16,
                        shape: 3,
                    });
                }
                VfxEvent::NanoBeam {
                    from,
                    to,
                    is_repair,
                } => {
                    let col = if is_repair {
                        [0.25, 0.96, 0.62, 0.82]
                    } else {
                        [1.0, 0.82, 0.25, 0.88]
                    };
                    self.beams.push(Beam {
                        from,
                        to,
                        width: 2.8,
                        color: col,
                        life: 0.06,
                        max_life: 0.06,
                    });
                }
                VfxEvent::HitImpact {
                    pos,
                    kind,
                    on_water,
                } => {
                    let ang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    match kind {
                        ProjectileKind::Laser | ProjectileKind::Plasma | ProjectileKind::Railgun => {
                            let sz = if kind == ProjectileKind::Railgun { 34.0 } else { 22.0 };
                            self.push_sprite_fx(SpriteEffect {
                                pos,
                                vel: Vec2::ZERO,
                                drag: 0.0,
                                angle: ang,
                                spin: 0.0,
                                size: Vec2::splat(sz),
                                grow: 10.0,
                                tint: [1.0, 1.0, 1.0, 1.0],
                                life: 0.24,
                                max_life: 0.24,
                                anim: SpriteAnimKind::EnergyImpact,
                                custom_key: None,
                                fade_out: false,
                            });
                        }
                        ProjectileKind::Bullet => {
                            // Crisp 4-frame metal ricochet spark burst + tiny hot spark streaks
                            self.push_sprite_fx(SpriteEffect {
                                pos,
                                vel: Vec2::ZERO,
                                drag: 0.0,
                                angle: ang,
                                spin: 0.0,
                                size: Vec2::splat(16.0),
                                grow: 4.0,
                                tint: [1.0, 1.0, 1.0, 0.96],
                                life: 0.18,
                                max_life: 0.18,
                                anim: SpriteAnimKind::MetalSparks,
                                custom_key: None,
                                fade_out: false,
                            });
                        }
                        _ => {
                            let anim = if on_water {
                                SpriteAnimKind::WaterSplash
                            } else {
                                SpriteAnimKind::HeExplosion
                            };
                            self.push_sprite_fx(SpriteEffect {
                                pos,
                                vel: Vec2::ZERO,
                                drag: 0.0,
                                angle: ang,
                                spin: 0.0,
                                size: Vec2::splat(26.0),
                                grow: 12.0,
                                tint: [1.0, 1.0, 1.0, 1.0],
                                life: 0.34,
                                max_life: 0.34,
                                anim,
                                custom_key: None,
                                fade_out: false,
                            });
                        }
                    }
                }
                VfxEvent::Explosion {
                    pos,
                    radius,
                    on_water,
                } => {
                    let ang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    if !on_water {
                        // 1) Crisp pixel-art ground blast crater decal (persists 22s!)
                        let crater_key = if self.rng.next_f32() < 0.5 {
                            "fx_crater_0"
                        } else {
                            "fx_crater_1"
                        };
                        let crater_sz = (radius * 1.45).clamp(14.0, 56.0);
                        self.push_sprite_decal(SpriteEffect {
                            pos,
                            vel: Vec2::ZERO,
                            drag: 0.0,
                            angle: ang,
                            spin: 0.0,
                            size: Vec2::splat(crater_sz),
                            grow: 0.0,
                            tint: [1.0, 1.0, 1.0, 0.85],
                            life: 22.0,
                            max_life: 22.0,
                            anim: SpriteAnimKind::Static(crater_key),
                            custom_key: None,
                            fade_out: true,
                        });

                        // 2) Main 6-frame pixel-art HE fireball!
                        let exp_sz = (radius * 2.25).clamp(24.0, 118.0);
                        let exp_life = (0.36 + radius * 0.004).clamp(0.36, 0.62);
                        self.push_sprite_fx(SpriteEffect {
                            pos,
                            vel: Vec2::ZERO,
                            drag: 0.0,
                            angle: ang,
                            spin: 0.0,
                            size: Vec2::splat(exp_sz),
                            grow: radius * 0.55,
                            tint: [1.0, 1.0, 1.0, 1.0],
                            life: exp_life,
                            max_life: exp_life,
                            anim: SpriteAnimKind::HeExplosion,
                            custom_key: None,
                            fade_out: false,
                        });

                        // 3) Secondary offset fireballs for heavy shells, bombs & capital deaths!
                        if radius >= 24.0 {
                            let subs = if radius >= 38.0 { 3 } else { 2 };
                            for s in 0..subs {
                                let sa = ang + s as f32 * 2.1 + self.rng.range_f32(-0.35, 0.35);
                                let off = angle_to_vec2(sa) * self.rng.range_f32(radius * 0.25, radius * 0.55);
                                let slife = exp_life * self.rng.range_f32(0.75, 1.12);
                                let sub_sz = exp_sz * self.rng.range_f32(0.55, 0.78);
                                self.push_sprite_fx(SpriteEffect {
                                    pos: pos + off,
                                    vel: angle_to_vec2(sa) * 14.0,
                                    drag: 2.5,
                                    angle: sa,
                                    spin: 0.0,
                                    size: Vec2::splat(sub_sz),
                                    grow: radius * 0.35,
                                    tint: [1.0, 1.0, 1.0, 0.96],
                                    life: slife,
                                    max_life: slife,
                                    anim: SpriteAnimKind::HeExplosion,
                                    custom_key: None,
                                    fade_out: false,
                                });
                            }
                        }

                        // 4) Billowing pixel-art dark smoke plumes drifting outward
                        let puffs = if radius > 28.0 { 5 } else { 3 };
                        for i in 0..puffs {
                            let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                            let spd = self.rng.range_f32(20.0, 58.0);
                            let sz = self.rng.range_f32(10.0, 18.0) * (radius / 26.0).clamp(0.7, 1.7);
                            let life = self.rng.range_f32(0.65, 1.25);
                            let pspin = self.rng.range_f32(-1.6, 1.6);
                            self.push_sprite_fx(SpriteEffect {
                                pos: pos + angle_to_vec2(a) * (radius * 0.2),
                                vel: angle_to_vec2(a) * spd,
                                drag: 2.2,
                                angle: a,
                                spin: pspin,
                                size: Vec2::splat(sz),
                                grow: 14.0,
                                tint: [0.26, 0.24, 0.23, 0.72],
                                life,
                                max_life: life,
                                anim: SpriteAnimKind::SmokePuff(i as u8),
                                custom_key: None,
                                fade_out: true,
                            });
                        }

                        // 5) Hot glowing metal shrapnel streaks shooting outward
                        let sparks = if radius > 26.0 { 9 } else { 5 };
                        for _ in 0..sparks {
                            let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                            let spd = self.rng.range_f32(65.0, 175.0);
                            let slife = self.rng.range_f32(0.18, 0.38);
                            let slen = self.rng.range_f32(4.0, 8.5);
                            self.push_particle(Particle {
                                pos,
                                vel: angle_to_vec2(a) * spd,
                                angle: a,
                                size: Vec2::new(slen, 1.5),
                                grow: -4.0,
                                color: [1.0, 0.80, 0.26, 0.96],
                                life: slife,
                                max_life: slife,
                                shape: 2,
                            });
                        }
                    } else {
                        // Naval water impact: 5-frame pixel-art foaming water geyser!
                        let wsp_sz = (radius * 2.4).clamp(26.0, 120.0);
                        let wsp_life = (0.42 + radius * 0.004).clamp(0.42, 0.65);
                        self.push_sprite_fx(SpriteEffect {
                            pos,
                            vel: Vec2::ZERO,
                            drag: 0.0,
                            angle: ang,
                            spin: 0.0,
                            size: Vec2::splat(wsp_sz),
                            grow: radius * 0.6,
                            tint: [1.0, 1.0, 1.0, 0.96],
                            life: wsp_life,
                            max_life: wsp_life,
                            anim: SpriteAnimKind::WaterSplash,
                            custom_key: None,
                            fade_out: false,
                        });
                    }
                    // Crisp thin shockwave ring for heavy blasts
                    if radius >= 22.0 {
                        self.push_particle(Particle {
                            pos,
                            vel: Vec2::ZERO,
                            angle: 0.0,
                            size: Vec2::splat(radius * 0.7),
                            grow: radius * 3.8,
                            color: if on_water {
                                [0.75, 0.94, 1.0, 0.65]
                            } else {
                                [1.0, 0.78, 0.38, 0.55]
                            },
                            life: 0.26,
                            max_life: 0.26,
                            shape: 5,
                        });
                    }
                }
            }
        }
    }

    fn spawn_movement_vfx(
        &mut self,
        pos: Vec2,
        heading: f32,
        kind: MovementVfxKind,
        terrain: TerrainType,
        size: f32,
    ) {
        let fwd = angle_to_vec2(heading);
        let right = Vec2::new(-fwd.y, fwd.x);
        let (dust_col, track_col) = terrain_vfx_colors(terrain);

        match kind {
            MovementVfxKind::InfantryFootsteps => {
                let side = if self.rng.next_f32() > 0.5 { 2.2 } else { -2.2 };
                let fp = pos + right * side;
                if terrain.is_water() {
                    // Shallow water wading ripple
                    self.push_decal(Particle {
                        pos: fp,
                        vel: Vec2::ZERO,
                        angle: 0.0,
                        size: Vec2::splat(4.0),
                        grow: 10.0,
                        color: [0.80, 0.95, 1.0, 0.34],
                        life: 0.55,
                        max_life: 0.55,
                        shape: 1,
                    });
                } else {
                    self.push_decal(Particle {
                        pos: fp,
                        vel: Vec2::ZERO,
                        angle: heading,
                        size: Vec2::new(2.2, 1.6),
                        grow: 0.0,
                        color: track_col,
                        life: 4.0,
                        max_life: 4.0,
                        shape: 0,
                    });
                    let drift = self.rng.range_f32(-3.0, 3.0);
                    let mut puff_col = dust_col;
                    puff_col[3] *= 0.45;
                    self.push_particle(Particle {
                        pos: fp,
                        vel: -fwd * 5.0 + right * drift,
                        angle: 0.0,
                        size: Vec2::splat(2.8),
                        grow: 4.0,
                        color: puff_col,
                        life: 0.32,
                        max_life: 0.32,
                        shape: 0,
                    });
                }
            }
            MovementVfxKind::WheeledTracks | MovementVfxKind::TankTreads => {
                let half_w = size * 0.27;
                let rear = pos - fwd * (size * 0.32);
                let tread_w = if kind == MovementVfxKind::TankTreads { 2.6 } else { 1.6 };
                let tread_l = if kind == MovementVfxKind::TankTreads { 3.8 } else { 3.0 };

                if terrain.is_water() {
                    // Wading/amphibious vehicle water ripples & fine spray
                    self.push_decal(Particle {
                        pos: rear,
                        vel: -fwd * 6.0,
                        angle: 0.0,
                        size: Vec2::splat(size * 0.42),
                        grow: 16.0,
                        color: [0.82, 0.96, 1.0, 0.30],
                        life: 0.70,
                        max_life: 0.70,
                        shape: 1,
                    });
                    for s in [-1.0f32, 1.0] {
                        let tp = rear + right * (half_w * s);
                        self.push_particle(Particle {
                            pos: tp,
                            vel: (-fwd * 10.0 + right * (s * 8.0)),
                            angle: 0.0,
                            size: Vec2::splat(4.5),
                            grow: 6.0,
                            color: [0.86, 0.96, 1.0, 0.38],
                            life: 0.45,
                            max_life: 0.45,
                            shape: 0,
                        });
                    }
                } else {
                    // Crisp, delicate terrain-specific twin tread marks + fine dust/sand/snow mist
                    let puff_intensity = match terrain {
                        TerrainType::Sand => 0.48,
                        TerrainType::Snow | TerrainType::HighlandSnow => 0.52,
                        TerrainType::Dirt | TerrainType::Ramp => 0.42,
                        _ => 0.28,
                    };
                    for s in [-1.0f32, 1.0] {
                        let tp = rear + right * (half_w * s);
                        self.push_decal(Particle {
                            pos: tp,
                            vel: Vec2::ZERO,
                            angle: heading,
                            size: Vec2::new(tread_l, tread_w),
                            grow: 0.0,
                            color: track_col,
                            life: 7.5,
                            max_life: 7.5,
                            shape: 2,
                        });
                        let mut wisp_col = dust_col;
                        wisp_col[3] *= puff_intensity;
                        let drift = self.rng.range_f32(-5.0, 5.0);
                        self.push_particle(Particle {
                            pos: tp - fwd * 2.5,
                            vel: -fwd * 9.0 + right * (s * 4.5 + drift),
                            angle: 0.0,
                            size: Vec2::splat(if kind == MovementVfxKind::TankTreads { 5.2 } else { 3.8 }),
                            grow: 8.5,
                            color: wisp_col,
                            life: 0.55,
                            max_life: 0.55,
                            shape: 0,
                        });
                    }
                }
            }
            MovementVfxKind::MechStomp => {
                let side = if self.rng.next_f32() > 0.5 { 1.0 } else { -1.0 };
                let foot = pos + right * (size * 0.25 * side);
                if terrain.is_water() {
                    self.push_decal(Particle {
                        pos: foot,
                        vel: Vec2::ZERO,
                        angle: 0.0,
                        size: Vec2::splat(8.0),
                        grow: 22.0,
                        color: [0.80, 0.95, 1.0, 0.42],
                        life: 0.70,
                        max_life: 0.70,
                        shape: 1,
                    });
                } else {
                    self.push_decal(Particle {
                        pos: foot,
                        vel: Vec2::ZERO,
                        angle: heading,
                        size: Vec2::new(5.5, 4.5),
                        grow: 0.0,
                        color: track_col,
                        life: 9.0,
                        max_life: 9.0,
                        shape: 0,
                    });
                    let mut col = dust_col;
                    col[3] *= 0.50;
                    self.push_particle(Particle {
                        pos: foot,
                        vel: Vec2::ZERO,
                        angle: 0.0,
                        size: Vec2::splat(6.5),
                        grow: 18.0,
                        color: col,
                        life: 0.48,
                        max_life: 0.48,
                        shape: 0,
                    });
                }
            }
            MovementVfxKind::NavalLightWake | MovementVfxKind::NavalHeavyWake => {
                let heavy = kind == MovementVfxKind::NavalHeavyWake;
                let bow = pos + fwd * (size * 0.38);
                let stern = pos - fwd * (size * 0.40);
                let spread = if heavy { 0.42 } else { 0.34 };
                // Soft feathered V-angle bow foam trails (shape 0 = radial feathered foam, ZERO blocky rects!)
                for s in [-1.0f32, 1.0] {
                    let wave_dir = (-fwd + right * (s * spread)).normalize();
                    let jitter = self.rng.range_f32(-1.5, 1.5);
                    self.push_decal(Particle {
                        pos: bow + right * (s * size * 0.14 + jitter),
                        vel: wave_dir * (if heavy { 14.0 } else { 18.0 }),
                        angle: 0.0,
                        size: Vec2::splat(if heavy { 7.5 } else { 4.8 }),
                        grow: if heavy { 7.5 } else { 5.0 },
                        color: [0.86, 0.96, 1.0, 0.34],
                        life: if heavy { 1.35 } else { 0.90 },
                        max_life: if heavy { 1.35 } else { 0.90 },
                        shape: 0,
                    });
                }
                // Delicate stern propeller churn foam
                self.push_decal(Particle {
                    pos: stern,
                    vel: -fwd * 6.0,
                    angle: 0.0,
                    size: Vec2::splat(if heavy { 8.5 } else { 5.2 }),
                    grow: if heavy { 8.5 } else { 5.5 },
                    color: [0.82, 0.95, 1.0, 0.30],
                    life: if heavy { 1.45 } else { 0.95 },
                    max_life: if heavy { 1.45 } else { 0.95 },
                    shape: 0,
                });
                // Subtle expanding water ripple ring around bow
                if self.rng.next_f32() > 0.45 {
                    self.push_decal(Particle {
                        pos: bow,
                        vel: -fwd * 3.0,
                        angle: 0.0,
                        size: Vec2::splat(size * 0.32),
                        grow: if heavy { 18.0 } else { 14.0 },
                        color: [0.84, 0.96, 1.0, 0.22],
                        life: 0.85,
                        max_life: 0.85,
                        shape: 1,
                    });
                }
            }
            MovementVfxKind::SubmarineBubbles => {
                let stern = pos - fwd * (size * 0.36);
                let lat = self.rng.range_f32(-3.5, 3.5);
                self.push_decal(Particle {
                    pos: stern + right * lat,
                    vel: -fwd * 4.5,
                    angle: 0.0,
                    size: Vec2::splat(3.2),
                    grow: 4.5,
                    color: [0.72, 0.93, 1.0, 0.34],
                    life: 1.15,
                    max_life: 1.15,
                    shape: 1,
                });
            }
            MovementVfxKind::JetContrail => {
                let tail = pos - fwd * (size * 0.40);
                let wing = size * 0.30;
                // Sleek glowing afterburner core + twin delicate wingtip vapor contrails
                self.push_particle(Particle {
                    pos: tail,
                    vel: -fwd * 28.0,
                    angle: heading,
                    size: Vec2::new(7.5, 3.2),
                    grow: -4.0,
                    color: [1.0, 0.76, 0.32, 0.72],
                    life: 0.12,
                    max_life: 0.12,
                    shape: 4,
                });
                for s in [-1.0f32, 1.0] {
                    self.push_particle(Particle {
                        pos: tail + right * (wing * s),
                        vel: -fwd * 4.0,
                        angle: 0.0,
                        size: Vec2::splat(2.4),
                        grow: 3.8,
                        color: [0.94, 0.97, 1.0, 0.30],
                        life: 0.65,
                        max_life: 0.65,
                        shape: 0,
                    });
                }
            }
            MovementVfxKind::RotorWash | MovementVfxKind::HoverGlow => {
                // Soft terrain-colored ground downwash ring + swirling mist beneath VTOL/hovercraft
                let mut col = if terrain.is_water() {
                    [0.82, 0.96, 1.0, 0.30]
                } else {
                    let mut c = dust_col;
                    c[3] *= 0.36;
                    c
                };
                self.push_decal(Particle {
                    pos,
                    vel: Vec2::ZERO,
                    angle: 0.0,
                    size: Vec2::splat(size * 0.48),
                    grow: 20.0,
                    color: col,
                    life: 0.42,
                    max_life: 0.42,
                    shape: 1,
                });
                let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                col[3] *= 0.85;
                self.push_particle(Particle {
                    pos: pos + angle_to_vec2(a) * (size * 0.22),
                    vel: angle_to_vec2(a) * 16.0,
                    angle: 0.0,
                    size: Vec2::splat(5.0),
                    grow: 9.0,
                    color: col,
                    life: 0.38,
                    max_life: 0.38,
                    shape: 0,
                });
            }
            MovementVfxKind::None => {}
        }
    }

    /// Spawn one burst from a data-driven `assets/effects/*.toml` template!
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
            let max_hp = world.units.effective_max_hp(idx, def).max(1.0);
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

    pub fn update(&mut self, dt: f32) {
        update_list(&mut self.decals, dt);
        update_list(&mut self.particles, dt);
        update_sprite_list(&mut self.sprite_decals, dt);
        update_sprite_list(&mut self.sprite_effects, dt);
        for b in &mut self.beams {
            b.life -= dt;
        }
        self.beams.retain(|b| b.life > 0.0);
    }
}

fn update_sprite_list(list: &mut Vec<SpriteEffect>, dt: f32) {
    let mut i = 0;
    while i < list.len() {
        let fx = &mut list[i];
        fx.life -= dt;
        if fx.life <= 0.0 {
            list.swap_remove(i);
            continue;
        }
        if fx.drag > 0.0 {
            let damp = (1.0 - fx.drag * dt).max(0.0);
            fx.vel *= damp;
        }
        fx.pos += fx.vel * dt;
        fx.angle += fx.spin * dt;
        fx.size = (fx.size + Vec2::splat(fx.grow * dt)).max(Vec2::splat(1.0));
        i += 1;
    }
}

fn update_list(list: &mut Vec<Particle>, dt: f32) {
    let mut i = 0;
    while i < list.len() {
        let p = &mut list[i];
        p.life -= dt;
        if p.life <= 0.0 {
            list.swap_remove(i);
            continue;
        }
        p.pos += p.vel * dt;
        p.size = (p.size + Vec2::splat(p.grow * dt)).max(Vec2::splat(0.5));
        i += 1;
    }
}

/// Terrain-aware dust/spray color and persistent track/footprint color.
fn terrain_vfx_colors(terrain: TerrainType) -> ([f32; 4], [f32; 4]) {
    match terrain {
        TerrainType::Grass | TerrainType::HighlandGrass => {
            ([0.52, 0.48, 0.34, 0.50], [0.22, 0.30, 0.16, 0.42])
        }
        TerrainType::Dirt | TerrainType::Ramp => {
            ([0.58, 0.44, 0.30, 0.58], [0.28, 0.20, 0.13, 0.50])
        }
        TerrainType::Sand => ([0.88, 0.78, 0.56, 0.62], [0.64, 0.54, 0.36, 0.48]),
        TerrainType::Snow | TerrainType::HighlandSnow => {
            ([0.92, 0.96, 1.00, 0.72], [0.62, 0.72, 0.84, 0.55])
        }
        TerrainType::ShallowWater | TerrainType::DeepWater => {
            ([0.78, 0.94, 1.00, 0.68], [0.70, 0.90, 1.00, 0.45])
        }
        TerrainType::Cliff => ([0.55, 0.55, 0.58, 0.45], [0.25, 0.25, 0.28, 0.35]),
    }
}
