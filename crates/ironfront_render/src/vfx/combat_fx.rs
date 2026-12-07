use glam::Vec2;
use ironfront_core::{angle_to_vec2, TerrainType};
use ironfront_data::{DataRegistry, ProjectileKind};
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

}
