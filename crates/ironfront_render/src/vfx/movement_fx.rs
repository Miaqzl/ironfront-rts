use glam::Vec2;
use ironfront_core::{angle_to_vec2, TerrainType};
use ironfront_data::MovementVfxKind;

use super::{SpriteAnimKind, SpriteEffect, VfxSystem};

impl VfxSystem {
    /// High-craft pixel-art movement, ground track, naval bow-wave/wake, and aircraft downwash VFX.
    /// Zero cheap flat circles (`shape: 0`) or hard geometric rings (`shape: 1`)!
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
        let (dust_col, track_col, track_life) = terrain_vfx_profile(terrain);

        match kind {
            MovementVfxKind::InfantryFootsteps => {
                let side = if self.rng.next_f32() > 0.5 { 2.2 } else { -2.2 };
                let fp = pos + right * side;
                if terrain.is_water() {
                    let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    self.push_sprite_decal(SpriteEffect {
                        pos: fp,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 0.0,
                        size: Vec2::splat(7.0),
                        grow: 9.0,
                        tint: [0.85, 0.96, 1.0, 0.55],
                        life: 0.50,
                        max_life: 0.50,
                        anim: SpriteAnimKind::WaterRipple,
                        custom_key: None,
                        fade_out: false,
                    });
                } else {
                    self.push_sprite_decal(SpriteEffect {
                        pos: fp,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: heading,
                        spin: 0.0,
                        size: Vec2::new(4.2, 3.6),
                        grow: 0.0,
                        tint: track_col,
                        life: (track_life * 0.55).max(3.5),
                        max_life: (track_life * 0.55).max(3.5),
                        anim: SpriteAnimKind::Static("fx_boot_print"),
                        custom_key: None,
                        fade_out: true,
                    });
                    if matches!(terrain, TerrainType::Sand | TerrainType::Snow | TerrainType::HighlandSnow)
                        && self.rng.next_f32() > 0.45
                    {
                        let sv = (self.rng.next_f32() * 3.0) as u8;
                        let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let mut pcol = dust_col;
                        pcol[3] *= 0.42;
                        self.push_sprite_fx(SpriteEffect {
                            pos: fp - fwd * 1.5,
                            vel: -fwd * 4.0,
                            drag: 2.5,
                            angle: rang,
                            spin: 0.5,
                            size: Vec2::splat(4.0),
                            grow: 5.5,
                            tint: pcol,
                            life: 0.34,
                            max_life: 0.34,
                            anim: SpriteAnimKind::SmokePuff(sv),
                            custom_key: None,
                            fade_out: true,
                        });
                    }
                }
            }

            MovementVfxKind::WheeledTracks | MovementVfxKind::TankTreads => {
                let is_tank = kind == MovementVfxKind::TankTreads;
                let rear = pos - fwd * (size * 0.24);

                if terrain.is_water() {
                    // Wading through shallow water: broken pixel water ripples + lacy white foam!
                    let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    let fv = (self.rng.next_f32() * 3.0) as u8;
                    self.push_sprite_decal(SpriteEffect {
                        pos: rear,
                        vel: -fwd * 5.0,
                        drag: 1.5,
                        angle: rang,
                        spin: 0.0,
                        size: Vec2::splat(size * 0.55),
                        grow: 14.0,
                        tint: [0.88, 0.97, 1.0, 0.62],
                        life: 0.62,
                        max_life: 0.62,
                        anim: SpriteAnimKind::WaterRipple,
                        custom_key: None,
                        fade_out: false,
                    });
                    self.push_sprite_decal(SpriteEffect {
                        pos: rear - fwd * 3.0,
                        vel: -fwd * 8.0,
                        drag: 2.0,
                        angle: heading,
                        spin: 0.0,
                        size: Vec2::splat(size * 0.46),
                        grow: 8.0,
                        tint: [0.90, 0.97, 1.0, 0.48],
                        life: 0.72,
                        max_life: 0.72,
                        anim: SpriteAnimKind::WakeFoam(fv),
                        custom_key: None,
                        fade_out: true,
                    });
                } else {
                    // Seamless distance-stepped pixel-art steel-cleat tank tracks OR chevron tire tracks!
                    let tread_key = if is_tank {
                        "fx_tread_tank"
                    } else {
                        "fx_tread_wheel"
                    };
                    let seg_len = if is_tank { 12.0 } else { 11.0 };
                    let seg_w = (size * if is_tank { 0.68 } else { 0.58 }).clamp(12.0, 32.0);
                    self.push_sprite_decal(SpriteEffect {
                        pos: rear,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: heading,
                        spin: 0.0,
                        size: Vec2::new(seg_len, seg_w),
                        grow: 0.0,
                        tint: track_col,
                        life: track_life,
                        max_life: track_life,
                        anim: SpriteAnimKind::Static(tread_key),
                        custom_key: None,
                        fade_out: true,
                    });

                    // Terrain-aware pixel dust / sand / snow wisps kicked up behind treads!
                    let dust_chance = match terrain {
                        TerrainType::Sand | TerrainType::Snow | TerrainType::HighlandSnow => 0.85,
                        TerrainType::Dirt | TerrainType::Ramp => 0.65,
                        _ => 0.38,
                    };
                    if self.rng.next_f32() < dust_chance {
                        let s = if self.rng.next_f32() > 0.5 { 1.0f32 } else { -1.0 };
                        let tp = rear + right * (s * seg_w * 0.34) - fwd * 3.0;
                        let sv = (self.rng.next_f32() * 3.0) as u8;
                        let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let rspin = self.rng.range_f32(-1.4, 1.4);
                        let drift = self.rng.range_f32(-5.0, 5.0);
                        let mut dcol = dust_col;
                        dcol[3] *= if is_tank { 0.52 } else { 0.40 };
                        self.push_sprite_fx(SpriteEffect {
                            pos: tp,
                            vel: -fwd * 10.0 + right * (s * 4.0 + drift),
                            drag: 2.8,
                            angle: rang,
                            spin: rspin,
                            size: Vec2::splat(if is_tank { 7.5 } else { 5.8 }),
                            grow: 10.5,
                            tint: dcol,
                            life: 0.52,
                            max_life: 0.52,
                            anim: SpriteAnimKind::SmokePuff(sv),
                            custom_key: None,
                            fade_out: true,
                        });
                    }
                }
            }

            MovementVfxKind::MechStomp => {
                let side = if self.rng.next_f32() > 0.5 { 1.0 } else { -1.0 };
                let foot = pos + right * (size * 0.24 * side);
                let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                if terrain.is_water() {
                    self.push_sprite_decal(SpriteEffect {
                        pos: foot,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 0.0,
                        size: Vec2::splat(13.0),
                        grow: 22.0,
                        tint: [0.88, 0.97, 1.0, 0.72],
                        life: 0.65,
                        max_life: 0.65,
                        anim: SpriteAnimKind::WaterRipple,
                        custom_key: None,
                        fade_out: false,
                    });
                } else {
                    // Heavy armored 3-toed mech footprint decal + 3-frame pixel dust puff!
                    self.push_sprite_decal(SpriteEffect {
                        pos: foot,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: heading,
                        spin: 0.0,
                        size: Vec2::splat(10.5),
                        grow: 0.0,
                        tint: track_col,
                        life: track_life + 2.0,
                        max_life: track_life + 2.0,
                        anim: SpriteAnimKind::Static("fx_mech_footprint"),
                        custom_key: None,
                        fade_out: true,
                    });
                    let mut dcol = dust_col;
                    dcol[3] *= 0.62;
                    self.push_sprite_fx(SpriteEffect {
                        pos: foot,
                        vel: Vec2::ZERO,
                        drag: 2.0,
                        angle: rang,
                        spin: 0.6,
                        size: Vec2::splat(13.0),
                        grow: 14.0,
                        tint: dcol,
                        life: 0.36,
                        max_life: 0.36,
                        anim: SpriteAnimKind::DustHit,
                        custom_key: None,
                        fade_out: true,
                    });
                }
            }

            MovementVfxKind::NavalLightWake | MovementVfxKind::NavalHeavyWake => {
                let heavy = kind == MovementVfxKind::NavalHeavyWake;
                let bow = pos + fwd * (size * 0.28);
                let stern = pos - fwd * (size * 0.42);
                let spread = if heavy { 0.46 } else { 0.38 };

                // 1) Iconic crisp white V-shaped Bow Wave crest slicing through the ocean!
                let bow_sz = size * if heavy { 0.92 } else { 0.80 };
                let bow_life = if heavy { 0.62 } else { 0.44 };
                self.push_sprite_decal(SpriteEffect {
                    pos: bow,
                    vel: -fwd * (if heavy { 4.0 } else { 6.0 }),
                    drag: 1.8,
                    angle: heading,
                    spin: 0.0,
                    size: Vec2::splat(bow_sz),
                    grow: if heavy { 22.0 } else { 16.0 },
                    tint: [0.95, 0.99, 1.0, if heavy { 0.78 } else { 0.68 }],
                    life: bow_life,
                    max_life: bow_life,
                    anim: SpriteAnimKind::Static("fx_bow_wave"),
                    custom_key: None,
                    fade_out: true,
                });

                // 2) Twin V-angle lacy pixel sea-foam ribbons sweeping outward & dissolving naturally!
                for s in [-1.0f32, 1.0] {
                    let wave_dir = (-fwd + right * (s * spread)).normalize();
                    let fv = (self.rng.next_f32() * 3.0) as u8;
                    let jitter = self.rng.range_f32(-1.5, 1.5);
                    let w_ang = wave_dir.to_angle();
                    let w_life = if heavy { 1.75 } else { 1.15 };
                    self.push_sprite_decal(SpriteEffect {
                        pos: pos + fwd * (size * 0.06) + right * (s * size * 0.16 + jitter),
                        vel: wave_dir * (if heavy { 12.0 } else { 15.0 }),
                        drag: 1.6,
                        angle: w_ang,
                        spin: s * 0.18,
                        size: Vec2::new(if heavy { 14.5 } else { 9.5 }, if heavy { 9.5 } else { 6.5 }),
                        grow: if heavy { 9.0 } else { 6.0 },
                        tint: [0.90, 0.98, 1.0, if heavy { 0.56 } else { 0.48 }],
                        life: w_life,
                        max_life: w_life,
                        anim: SpriteAnimKind::WakeFoam(fv),
                        custom_key: None,
                        fade_out: true,
                    });
                }

                // 3) Churning stern propeller whitewater wake behind the rudder!
                let sfv = (self.rng.next_f32() * 3.0) as u8;
                let s_life = if heavy { 1.95 } else { 1.25 };
                let s_spin = self.rng.range_f32(-0.3, 0.3);
                self.push_sprite_decal(SpriteEffect {
                    pos: stern,
                    vel: -fwd * 7.5,
                    drag: 1.5,
                    angle: heading,
                    spin: s_spin,
                    size: Vec2::new(if heavy { 16.0 } else { 10.5 }, if heavy { 11.0 } else { 7.2 }),
                    grow: if heavy { 9.5 } else { 6.5 },
                    tint: [0.88, 0.97, 1.0, if heavy { 0.52 } else { 0.44 }],
                    life: s_life,
                    max_life: s_life,
                    anim: SpriteAnimKind::WakeFoam(sfv),
                    custom_key: None,
                    fade_out: true,
                });
            }

            MovementVfxKind::SubmarineBubbles => {
                let stern = pos - fwd * (size * 0.34);
                let lat = self.rng.range_f32(-3.0, 3.0);
                let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                let b_spin = self.rng.range_f32(-0.8, 0.8);
                self.push_sprite_decal(SpriteEffect {
                    pos: stern + right * lat,
                    vel: -fwd * 5.0,
                    drag: 1.4,
                    angle: rang,
                    spin: b_spin,
                    size: Vec2::splat(9.0),
                    grow: 4.5,
                    tint: [0.84, 0.97, 1.0, 0.65],
                    life: 1.30,
                    max_life: 1.30,
                    anim: SpriteAnimKind::Static("fx_bubble_cluster"),
                    custom_key: None,
                    fade_out: true,
                });
                if self.rng.next_f32() > 0.65 {
                    self.push_sprite_decal(SpriteEffect {
                        pos: pos + fwd * (size * 0.15),
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 0.0,
                        size: Vec2::splat(10.0),
                        grow: 10.0,
                        tint: [0.80, 0.96, 1.0, 0.36],
                        life: 0.70,
                        max_life: 0.70,
                        anim: SpriteAnimKind::WaterRipple,
                        custom_key: None,
                        fade_out: false,
                    });
                }
            }

            MovementVfxKind::JetContrail => {
                // High-craft pixel-art Mach-diamond afterburner plumes + heat-haze wisps + wingtip contrails!
                // Note: `pos` is already shifted to visual flight altitude by `steering.rs`!
                let is_heavy_jet = size >= 62.0;
                let tail = pos - fwd * (size * 0.36);
                let wing = size * if is_heavy_jet { 0.38 } else { 0.33 };
                let flame_len = (size * 0.38).clamp(13.0, 30.0);
                let flame_w = (size * 0.22).clamp(7.5, 17.5);
                let fv = (self.rng.next_f32() * 3.0) as u8;

                // Twin nozzles for large bombers/fortresses & interceptors, sleek center nozzle for recon UAV
                let nozzle_offsets: &[f32] = if size >= 42.0 {
                    &[-size * 0.085, size * 0.085]
                } else {
                    &[0.0]
                };
                for (ni, &lat) in nozzle_offsets.iter().enumerate() {
                    let nozzle = tail + right * lat - fwd * (flame_len * 0.36);
                    self.push_sprite_fx(SpriteEffect {
                        pos: nozzle,
                        vel: -fwd * 24.0,
                        drag: 2.0,
                        angle: heading,
                        spin: 0.0,
                        size: Vec2::new(flame_len, flame_w),
                        grow: -16.0,
                        tint: [1.0, 1.0, 1.0, 0.94],
                        life: 0.11,
                        max_life: 0.11,
                        anim: SpriteAnimKind::JetFlame(fv.wrapping_add(ni as u8)),
                        custom_key: None,
                        fade_out: true,
                    });
                }

                // Subtle translucent turbine heat-haze shimmer behind the nozzles
                if self.rng.next_f32() > 0.35 {
                    let sv = (self.rng.next_f32() * 3.0) as u8;
                    let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    let h_spin = self.rng.range_f32(-1.2, 1.2);
                    self.push_sprite_fx(SpriteEffect {
                        pos: tail - fwd * (flame_len * 0.55),
                        vel: -fwd * 14.0,
                        drag: 2.4,
                        angle: rang,
                        spin: h_spin,
                        size: Vec2::splat((size * 0.16).clamp(6.0, 14.0)),
                        grow: 12.0,
                        tint: [0.82, 0.90, 0.98, 0.24],
                        life: 0.32,
                        max_life: 0.32,
                        anim: SpriteAnimKind::SmokePuff(sv),
                        custom_key: None,
                        fade_out: true,
                    });
                }

                // Continuous tapered pixel wingtip vapor contrail ribbons!
                let trail_len = (size * 0.30).clamp(12.0, 22.0);
                let trail_w = (size * 0.095).clamp(3.8, 7.2);
                for s in [-1.0f32, 1.0] {
                    self.push_sprite_fx(SpriteEffect {
                        pos: pos - fwd * (size * 0.22) + right * (wing * s),
                        vel: -fwd * 4.0,
                        drag: 1.2,
                        angle: heading,
                        spin: 0.0,
                        size: Vec2::new(trail_len, trail_w),
                        grow: 3.2,
                        tint: [0.95, 0.98, 1.0, 0.38],
                        life: 0.95,
                        max_life: 0.95,
                        anim: SpriteAnimKind::Static("fx_contrail_seg"),
                        custom_key: None,
                        fade_out: true,
                    });
                }
            }

            MovementVfxKind::RotorWash | MovementVfxKind::HoverGlow => {
                // Swirling pixel-art spiral rotor/hover downwash vortex beneath VTOLs & hovercraft!
                let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                if terrain.is_water() {
                    self.push_sprite_decal(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 3.6,
                        size: Vec2::splat(size * 0.72),
                        grow: 22.0,
                        tint: [0.88, 0.97, 1.0, 0.45],
                        life: 0.46,
                        max_life: 0.46,
                        anim: SpriteAnimKind::Static("fx_rotor_wash"),
                        custom_key: None,
                        fade_out: true,
                    });
                    self.push_sprite_decal(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang + 1.2,
                        spin: 0.0,
                        size: Vec2::splat(size * 0.52),
                        grow: 26.0,
                        tint: [0.85, 0.96, 1.0, 0.50],
                        life: 0.50,
                        max_life: 0.50,
                        anim: SpriteAnimKind::WaterRipple,
                        custom_key: None,
                        fade_out: false,
                    });
                } else {
                    let mut wcol = dust_col;
                    wcol[3] *= 0.46;
                    self.push_sprite_decal(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 4.8,
                        size: Vec2::splat(size * 0.72),
                        grow: 24.0,
                        tint: wcol,
                        life: 0.44,
                        max_life: 0.44,
                        anim: SpriteAnimKind::Static("fx_rotor_wash"),
                        custom_key: None,
                        fade_out: true,
                    });
                }
            }

            MovementVfxKind::None => {}
        }
    }
}

/// Returns `(airborne_dust_tint, ground_track_tint, track_fade_lifetime_secs)` tuned for bright Rusted-Warfare terrain!
pub(super) fn terrain_vfx_profile(terrain: TerrainType) -> ([f32; 4], [f32; 4], f32) {
    match terrain {
        TerrainType::Grass | TerrainType::HighlandGrass => (
            [0.62, 0.56, 0.38, 0.52],
            [0.14, 0.25, 0.10, 0.48],
            6.5,
        ),
        TerrainType::Dirt | TerrainType::Ramp => (
            [0.66, 0.52, 0.34, 0.58],
            [0.24, 0.17, 0.10, 0.56],
            8.0,
        ),
        TerrainType::Sand => (
            [0.92, 0.82, 0.58, 0.64],
            [0.54, 0.43, 0.24, 0.56],
            9.0,
        ),
        TerrainType::Snow | TerrainType::HighlandSnow => (
            [0.94, 0.98, 1.00, 0.72],
            [0.48, 0.62, 0.78, 0.60],
            10.0,
        ),
        TerrainType::ShallowWater | TerrainType::DeepWater => (
            [0.84, 0.96, 1.00, 0.68],
            [0.75, 0.93, 1.00, 0.48],
            1.2,
        ),
        TerrainType::Cliff => (
            [0.58, 0.55, 0.50, 0.45],
            [0.26, 0.22, 0.18, 0.42],
            5.0,
        ),
    }
}

pub(super) fn terrain_vfx_colors(terrain: TerrainType) -> ([f32; 4], [f32; 4]) {
    let (d, t, _) = terrain_vfx_profile(terrain);
    (d, t)
}
