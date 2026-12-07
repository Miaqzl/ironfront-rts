use glam::Vec2;
use ironfront_core::{angle_to_vec2, TerrainType};
use ironfront_data::{DataRegistry, ImpactStyle, ProjectileKind};
use ironfront_sim::{NamedEffectSlot, VfxEvent};

use super::{Beam, Particle, SpriteAnimKind, SpriteEffect, VfxSystem};

impl VfxSystem {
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
                    // 2-layer crisp Point-Defense laser: soft outer cyan halo + white-hot center beam!
                    self.beams.push(Beam {
                        from,
                        to,
                        width: 4.2,
                        color: [color[0], color[1], color[2], color[3] * 0.36],
                        life: 0.14,
                        max_life: 0.14,
                    });
                    self.beams.push(Beam {
                        from,
                        to,
                        width: 1.5,
                        color: [0.92, 0.99, 1.0, color[3]],
                        life: 0.11,
                        max_life: 0.11,
                    });
                }
                VfxEvent::InterceptionBurst { pos } => {
                    // Crisp pixel-art interception spark burst + miniature cyan shockwave (NO flat geometric ring!)
                    let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 0.5,
                        size: Vec2::splat(18.0),
                        grow: 42.0,
                        tint: [0.45, 0.98, 1.0, 0.88],
                        life: 0.18,
                        max_life: 0.18,
                        anim: SpriteAnimKind::Shockwave,
                        custom_key: None,
                        fade_out: false,
                    });
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 0.0,
                        size: Vec2::splat(20.0),
                        grow: 10.0,
                        tint: [0.82, 0.98, 1.0, 0.98],
                        life: 0.18,
                        max_life: 0.18,
                        anim: SpriteAnimKind::MetalSparks,
                        custom_key: None,
                        fade_out: false,
                    });
                    for _ in 0..5 {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(45.0, 120.0);
                        let slen = self.rng.range_f32(3.5, 6.2);
                        self.push_particle(Particle {
                            pos,
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::new(slen, 1.3),
                            grow: -4.0,
                            color: [1.0, 0.92, 0.55, 1.0],
                            life: 0.18,
                            max_life: 0.18,
                            shape: 2,
                        });
                    }
                }
                VfxEvent::ShieldHit { pos, radius } => {
                    // Crisp 4-frame hexagonal energy-lattice deflection burst + crackling plasma spark arcs (NO plain circles!)
                    let rang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    let hex_sz = (radius * 1.9).clamp(24.0, 74.0);
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rang,
                        spin: 0.45,
                        size: Vec2::splat(hex_sz),
                        grow: 22.0,
                        tint: [0.55, 0.96, 1.0, 0.96],
                        life: 0.24,
                        max_life: 0.24,
                        anim: SpriteAnimKind::ShieldHit,
                        custom_key: None,
                        fade_out: false,
                    });
                    for _ in 0..6 {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(42.0, 118.0);
                        let slen = self.rng.range_f32(3.5, 6.8);
                        let slife = self.rng.range_f32(0.12, 0.22);
                        self.push_particle(Particle {
                            pos: pos + angle_to_vec2(a) * (radius * 0.45),
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::new(slen, 1.3),
                            grow: -4.0,
                            color: [0.58, 0.97, 1.0, 0.95],
                            life: slife,
                            max_life: slife,
                            shape: 2,
                        });
                    }
                }
                VfxEvent::HitscanBeam {
                    from,
                    to,
                    color,
                    width,
                } => {
                    // Lush 2-layer hitscan beam: outer glowing halo + blinding white-hot inner core!
                    self.beams.push(Beam {
                        from,
                        to,
                        width: width * 2.1,
                        color: [color[0], color[1], color[2], color[3] * 0.42],
                        life: 0.14,
                        max_life: 0.14,
                    });
                    self.beams.push(Beam {
                        from,
                        to,
                        width: (width * 0.72).max(1.2),
                        color: [0.92, 0.99, 1.0, color[3]],
                        life: 0.10,
                        max_life: 0.10,
                    });
                }
                VfxEvent::OrdnanceImpact {
                    pos,
                    angle,
                    style,
                    radius,
                    on_water,
                } => {
                    self.spawn_ordnance_impact(pos, angle, style, radius, on_water);
                }
                VfxEvent::NanoBeam {
                    from,
                    to,
                    is_repair,
                } => {
                    let (halo, core) = if is_repair {
                        ([0.22, 0.96, 0.62, 0.36], [0.85, 1.0, 0.92, 0.92])
                    } else {
                        ([1.0, 0.78, 0.22, 0.38], [1.0, 0.96, 0.76, 0.94])
                    };
                    // Dual-layer construction / repair nano-beam + subtle welding micro-spark at contact point!
                    self.beams.push(Beam {
                        from,
                        to,
                        width: 4.8,
                        color: halo,
                        life: 0.07,
                        max_life: 0.07,
                    });
                    self.beams.push(Beam {
                        from,
                        to,
                        width: 1.6,
                        color: core,
                        life: 0.06,
                        max_life: 0.06,
                    });
                    if self.rng.next_f32() > 0.62 {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(28.0, 72.0);
                        self.push_particle(Particle {
                            pos: to,
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::new(3.6, 1.2),
                            grow: -3.5,
                            color: core,
                            life: 0.14,
                            max_life: 0.14,
                            shape: 2,
                        });
                    }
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
                    let style = if on_water && radius >= 22.0 {
                        ImpactStyle::TorpedoGeyser
                    } else if radius >= 26.0 {
                        ImpactStyle::HeavyOrdnance
                    } else {
                        ImpactStyle::MediumHe
                    };
                    let rand_ang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    self.spawn_ordnance_impact(pos, rand_ang, style, radius, on_water);
                }
            }
        }
    }
}
