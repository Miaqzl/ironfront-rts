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

/// High-capacity ring-buffer VFX manager for:
/// - Ground decals (footprints, tire/tank treads, snow tracks, naval wakes, explosion craters)
/// - Airborne particles (dust/snow/sand plumes, water spray, exhaust smoke, explosions, shockwaves)
/// - Point-Defense interception lasers & beams
pub struct VfxSystem {
    pub decals: Vec<Particle>,
    pub particles: Vec<Particle>,
    pub beams: Vec<Beam>,
    decal_cursor: usize,
    particle_cursor: usize,
    max_decals: usize,
    max_particles: usize,
    rng: FastRng,
    emitter_clock: f32,
    trail_clock: f32,
}

impl VfxSystem {
    pub fn new(max_decals: usize, max_particles: usize) -> Self {
        Self {
            decals: Vec::with_capacity(max_decals),
            particles: Vec::with_capacity(max_particles),
            beams: Vec::with_capacity(1024),
            decal_cursor: 0,
            particle_cursor: 0,
            max_decals,
            max_particles,
            rng: FastRng::new(0xDEAD_BEEF_CAFE_BABEu64),
            emitter_clock: 0.0,
            trail_clock: 0.0,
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
                    let (col, base_len, base_w) = match kind {
                        ProjectileKind::Laser | ProjectileKind::Railgun => {
                            ([0.35, 0.95, 1.0, 0.95], 18.0, 7.0)
                        }
                        ProjectileKind::Plasma => ([0.40, 0.85, 1.0, 0.95], 16.0, 8.5),
                        ProjectileKind::Missile => ([1.0, 0.65, 0.22, 0.90], 14.0, 7.5),
                        ProjectileKind::Shell => ([1.0, 0.82, 0.32, 0.98], 16.0, 8.5),
                        _ => ([1.0, 0.90, 0.45, 0.95], 10.0, 4.5),
                    };
                    let fwd = angle_to_vec2(angle);
                    let len = base_len * scale;
                    let wid = base_w * scale;
                    // Directional tapered flame cone shooting forward out of the barrel!
                    self.push_particle(Particle {
                        pos: pos + fwd * (len * 0.45),
                        vel: fwd * 12.0,
                        angle,
                        size: Vec2::new(len, wid),
                        grow: -18.0 * scale,
                        color: col,
                        life: 0.085,
                        max_life: 0.085,
                        shape: 4,
                    });
                    // Subtle gunsmoke puff for ballistic cannons & rifles
                    if matches!(
                        kind,
                        ProjectileKind::Bullet | ProjectileKind::Shell | ProjectileKind::Missile
                    ) {
                        self.push_particle(Particle {
                            pos: pos + fwd * (len * 0.25),
                            vel: fwd * 22.0,
                            angle,
                            size: Vec2::splat(3.5 * scale),
                            grow: 10.0 * scale,
                            color: [0.68, 0.68, 0.66, 0.36],
                            life: 0.28,
                            max_life: 0.28,
                            shape: 0,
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
                VfxEvent::Explosion {
                    pos,
                    radius,
                    on_water,
                } => {
                    // Scorch crater on land, water plume on sea
                    if !on_water {
                        let ang = self.rng.range_f32(0.0, 6.28);
                        self.push_decal(Particle {
                            pos,
                            vel: Vec2::ZERO,
                            angle: ang,
                            size: Vec2::splat((radius * 1.15).clamp(10.0, 44.0)),
                            grow: 0.0,
                            color: [0.08, 0.07, 0.06, 0.55],
                            life: 16.0,
                            max_life: 16.0,
                            shape: 0,
                        });
                    }
                    // Shockwave ring
                    self.push_particle(Particle {
                        pos,
                        vel: Vec2::ZERO,
                        angle: 0.0,
                        size: Vec2::splat(radius * 0.6),
                        grow: radius * 3.8,
                        color: if on_water {
                            [0.75, 0.92, 1.0, 0.85]
                        } else {
                            [1.0, 0.72, 0.28, 0.85]
                        },
                        life: 0.30,
                        max_life: 0.30,
                        shape: 1,
                    });
                    // Core fireball / water geyser
                    self.push_particle(Particle {
                        pos,
                        vel: Vec2::ZERO,
                        angle: 0.0,
                        size: Vec2::splat(radius * 0.95),
                        grow: radius * 1.4,
                        color: if on_water {
                            [0.85, 0.96, 1.0, 0.90]
                        } else {
                            [1.0, 0.48, 0.14, 0.95]
                        },
                        life: 0.36,
                        max_life: 0.36,
                        shape: 0,
                    });
                    // Debris / smoke puffs
                    let puffs = if radius > 25.0 { 6 } else { 3 };
                    for _ in 0..puffs {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(18.0, 65.0);
                        let sz = self.rng.range_f32(4.0, 9.0);
                        let life = self.rng.range_f32(0.45, 0.85);
                        self.push_particle(Particle {
                            pos,
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::splat(sz),
                            grow: 8.0,
                            color: if on_water {
                                [0.70, 0.88, 0.98, 0.65]
                            } else {
                                [0.22, 0.20, 0.20, 0.65]
                            },
                            life,
                            max_life: 0.85,
                            shape: 0,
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
        for b in &mut self.beams {
            b.life -= dt;
        }
        self.beams.retain(|b| b.life > 0.0);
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
