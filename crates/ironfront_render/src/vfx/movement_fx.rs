use glam::Vec2;
use ironfront_core::{angle_to_vec2, TerrainType};
use ironfront_data::MovementVfxKind;

use super::{Particle, VfxSystem};

impl VfxSystem {
    pub(super) fn spawn_movement_vfx(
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
}

pub(super) fn terrain_vfx_colors(terrain: TerrainType) -> ([f32; 4], [f32; 4]) {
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
