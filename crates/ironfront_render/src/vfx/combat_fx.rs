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

    /// Hand-crafted, multi-layered pixel-art impact choreography per ordnance class.
    /// Zero permanent craters (preserves map beauty!), zero cheap flat geometric circles!
    fn spawn_ordnance_impact(
        &mut self,
        pos: Vec2,
        angle: f32,
        style: ImpactStyle,
        radius: f32,
        on_water: bool,
    ) {
        let rand_ang = self.rng.range_f32(0.0, std::f32::consts::TAU);
        let reflect_base = angle + std::f32::consts::PI;

        match style {
            ImpactStyle::LightSpark => {
                if on_water {
                    // Crisp small water splash + 4 white droplets
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rand_ang,
                        spin: 0.0,
                        size: Vec2::splat(16.0),
                        grow: 8.0,
                        tint: [0.85, 0.96, 1.0, 0.92],
                        life: 0.24,
                        max_life: 0.24,
                        anim: SpriteAnimKind::WaterSplash,
                        custom_key: None,
                        fade_out: false,
                    });
                } else {
                    // 1) Crisp 4-frame metallic ricochet star burst
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: reflect_base,
                        spin: 0.0,
                        size: Vec2::splat(15.0),
                        grow: 5.0,
                        tint: [1.0, 0.96, 0.84, 0.98],
                        life: 0.17,
                        max_life: 0.17,
                        anim: SpriteAnimKind::MetalSparks,
                        custom_key: None,
                        fade_out: false,
                    });
                    // 2) Subtle 3-frame bullet kick-up dust puff
                    let dust_spin = self.rng.range_f32(-1.2, 1.2);
                    self.push_sprite_fx(SpriteEffect {
                        pos: pos + angle_to_vec2(reflect_base) * 2.0,
                        vel: angle_to_vec2(reflect_base) * 14.0,
                        drag: 3.5,
                        angle: rand_ang,
                        spin: dust_spin,
                        size: Vec2::splat(11.0),
                        grow: 10.0,
                        tint: [0.90, 0.86, 0.78, 0.65],
                        life: 0.26,
                        max_life: 0.26,
                        anim: SpriteAnimKind::DustHit,
                        custom_key: None,
                        fade_out: true,
                    });
                    // 3) 4 angled incandescent ricochet micro-sparks
                    for _ in 0..4 {
                        let a = reflect_base + self.rng.range_f32(-0.95, 0.95);
                        let spd = self.rng.range_f32(55.0, 130.0);
                        let slife = self.rng.range_f32(0.10, 0.20);
                        let slen = self.rng.range_f32(3.0, 5.5);
                        self.push_particle(Particle {
                            pos,
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::new(slen, 1.2),
                            grow: -4.0,
                            color: [1.0, 0.88, 0.42, 0.98],
                            life: slife,
                            max_life: slife,
                            shape: 2,
                        });
                    }
                }
            }

            ImpactStyle::MediumHe => {
                if on_water {
                    let wsp_sz = (radius * 2.1).clamp(24.0, 58.0);
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rand_ang,
                        spin: 0.0,
                        size: Vec2::splat(wsp_sz),
                        grow: radius * 0.5,
                        tint: [1.0, 1.0, 1.0, 0.96],
                        life: 0.38,
                        max_life: 0.38,
                        anim: SpriteAnimKind::WaterSplash,
                        custom_key: None,
                        fade_out: false,
                    });
                    for _ in 0..6 {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(35.0, 88.0);
                        let slife = self.rng.range_f32(0.22, 0.38);
                        self.push_particle(Particle {
                            pos,
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::splat(2.4),
                            grow: -2.0,
                            color: [0.86, 0.96, 1.0, 0.90],
                            life: slife,
                            max_life: slife,
                            shape: 0,
                        });
                    }
                } else {
                    // 1) Crisp 6-frame medium pixel HE fireball
                    let exp_sz = (radius * 2.1).clamp(24.0, 56.0);
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: Vec2::ZERO,
                        drag: 0.0,
                        angle: rand_ang,
                        spin: 0.0,
                        size: Vec2::splat(exp_sz),
                        grow: radius * 0.45,
                        tint: [1.0, 1.0, 1.0, 1.0],
                        life: 0.36,
                        max_life: 0.36,
                        anim: SpriteAnimKind::HeExplosion,
                        custom_key: None,
                        fade_out: false,
                    });
                    // 2) Directional dust & armor spall burst
                    let dust_spin = self.rng.range_f32(-1.4, 1.4);
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: angle_to_vec2(reflect_base) * 18.0,
                        drag: 2.8,
                        angle: rand_ang,
                        spin: dust_spin,
                        size: Vec2::splat(exp_sz * 0.72),
                        grow: 14.0,
                        tint: [0.82, 0.78, 0.70, 0.72],
                        life: 0.40,
                        max_life: 0.40,
                        anim: SpriteAnimKind::DustHit,
                        custom_key: None,
                        fade_out: true,
                    });
                    // 3) 2 billowing dark-grey smoke clouds
                    for i in 0..2 {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(16.0, 42.0);
                        let life = self.rng.range_f32(0.55, 0.95);
                        let spin = self.rng.range_f32(-1.5, 1.5);
                        let ssz = self.rng.range_f32(10.0, 15.0);
                        self.push_sprite_fx(SpriteEffect {
                            pos,
                            vel: angle_to_vec2(a) * spd,
                            drag: 2.3,
                            angle: a,
                            spin,
                            size: Vec2::splat(ssz),
                            grow: 12.0,
                            tint: [0.30, 0.28, 0.26, 0.68],
                            life,
                            max_life: life,
                            anim: SpriteAnimKind::SmokePuff(i),
                            custom_key: None,
                            fade_out: true,
                        });
                    }
                    // 4) 6 glowing hot metal shrapnel streaks
                    for _ in 0..6 {
                        let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                        let spd = self.rng.range_f32(60.0, 150.0);
                        let slife = self.rng.range_f32(0.16, 0.32);
                        let slen = self.rng.range_f32(4.0, 7.2);
                        self.push_particle(Particle {
                            pos,
                            vel: angle_to_vec2(a) * spd,
                            angle: a,
                            size: Vec2::new(slen, 1.4),
                            grow: -4.0,
                            color: [1.0, 0.80, 0.28, 0.96],
                            life: slife,
                            max_life: slife,
                            shape: 2,
                        });
                    }
                }
            }

            ImpactStyle::HeavyOrdnance => {
                if on_water {
                    self.spawn_ordnance_impact(
                        pos,
                        angle,
                        ImpactStyle::TorpedoGeyser,
                        radius.max(30.0),
                        true,
                    );
                    return;
                }
                let eff_r = radius.max(24.0);
                let exp_sz = (eff_r * 2.35).clamp(44.0, 124.0);
                let exp_life = (0.42 + eff_r * 0.004).clamp(0.42, 0.66);

                // 1) Blinding white-hot detonation core flash
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.0,
                    size: Vec2::splat(exp_sz * 0.65),
                    grow: exp_sz * 1.4,
                    tint: [1.0, 0.98, 0.88, 0.96],
                    life: 0.09,
                    max_life: 0.09,
                    anim: SpriteAnimKind::Static("fx_muzzle_0"),
                    custom_key: None,
                    fade_out: true,
                });

                // 2) Textured 4-frame pixel-art jagged shockwave ring (NO flat geometric circle!)
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.35,
                    size: Vec2::splat(exp_sz * 0.72),
                    grow: eff_r * 2.2,
                    tint: [1.0, 0.92, 0.78, 0.88],
                    life: 0.30,
                    max_life: 0.30,
                    anim: SpriteAnimKind::Shockwave,
                    custom_key: None,
                    fade_out: false,
                });

                // 3) Main 6-frame heavy pixel HE fireball + 2..3 offset secondary blooms
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.0,
                    size: Vec2::splat(exp_sz),
                    grow: eff_r * 0.55,
                    tint: [1.0, 1.0, 1.0, 1.0],
                    life: exp_life,
                    max_life: exp_life,
                    anim: SpriteAnimKind::HeExplosion,
                    custom_key: None,
                    fade_out: false,
                });
                let subs = if eff_r >= 38.0 { 3 } else { 2 };
                for s in 0..subs {
                    let sa = rand_ang + s as f32 * 2.1 + self.rng.range_f32(-0.35, 0.35);
                    let off = angle_to_vec2(sa) * self.rng.range_f32(eff_r * 0.24, eff_r * 0.52);
                    let slife = exp_life * self.rng.range_f32(0.75, 1.12);
                    let sub_sz = exp_sz * self.rng.range_f32(0.55, 0.76);
                    self.push_sprite_fx(SpriteEffect {
                        pos: pos + off,
                        vel: angle_to_vec2(sa) * 16.0,
                        drag: 2.5,
                        angle: sa,
                        spin: 0.0,
                        size: Vec2::splat(sub_sz),
                        grow: eff_r * 0.35,
                        tint: [1.0, 1.0, 1.0, 0.96],
                        life: slife,
                        max_life: slife,
                        anim: SpriteAnimKind::HeExplosion,
                        custom_key: None,
                        fade_out: false,
                    });
                }

                // 4) Billowing dark-grey blast smoke column drifting outward (NO permanent crater!)
                for i in 0..5 {
                    let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    let spd = self.rng.range_f32(22.0, 62.0);
                    let sz = self.rng.range_f32(12.0, 20.0) * (eff_r / 28.0).clamp(0.8, 1.7);
                    let life = self.rng.range_f32(0.70, 1.35);
                    let spin = self.rng.range_f32(-1.6, 1.6);
                    self.push_sprite_fx(SpriteEffect {
                        pos: pos + angle_to_vec2(a) * (eff_r * 0.2),
                        vel: angle_to_vec2(a) * spd,
                        drag: 2.1,
                        angle: a,
                        spin,
                        size: Vec2::splat(sz),
                        grow: 15.0,
                        tint: [0.24, 0.22, 0.21, 0.76],
                        life,
                        max_life: life,
                        anim: SpriteAnimKind::SmokePuff(i),
                        custom_key: None,
                        fade_out: true,
                    });
                }

                // 5) 12 bright hot embers & shrapnel streaks shooting outward
                for _ in 0..12 {
                    let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    let spd = self.rng.range_f32(75.0, 195.0);
                    let slife = self.rng.range_f32(0.20, 0.44);
                    let slen = self.rng.range_f32(4.5, 9.0);
                    self.push_particle(Particle {
                        pos,
                        vel: angle_to_vec2(a) * spd,
                        angle: a,
                        size: Vec2::new(slen, 1.6),
                        grow: -4.5,
                        color: [1.0, 0.78, 0.24, 0.98],
                        life: slife,
                        max_life: slife,
                        shape: 2,
                    });
                }
            }

            ImpactStyle::RailgunArc => {
                // 1) Razor-sharp 4-frame electric plasma burst
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle,
                    spin: 0.0,
                    size: Vec2::splat(38.0),
                    grow: 18.0,
                    tint: [0.85, 0.98, 1.0, 1.0],
                    life: 0.26,
                    max_life: 0.26,
                    anim: SpriteAnimKind::EnergyImpact,
                    custom_key: None,
                    fade_out: false,
                });
                // 2) Cyan ionized shockwave ripple
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.6,
                    size: Vec2::splat(22.0),
                    grow: 70.0,
                    tint: [0.42, 0.95, 1.0, 0.82],
                    life: 0.20,
                    max_life: 0.20,
                    anim: SpriteAnimKind::Shockwave,
                    custom_key: None,
                    fade_out: false,
                });
                // 3) Armor-piercing forward exit spall cone (cyan plasma needles + molten orange slag!)
                for i in 0..10 {
                    let is_slag = i >= 6;
                    let cone = if is_slag { 0.75 } else { 0.42 };
                    let a = angle + self.rng.range_f32(-cone, cone);
                    let spd = self.rng.range_f32(110.0, 240.0);
                    let slife = self.rng.range_f32(0.14, 0.30);
                    let slen = self.rng.range_f32(5.5, 10.5);
                    self.push_particle(Particle {
                        pos,
                        vel: angle_to_vec2(a) * spd,
                        angle: a,
                        size: Vec2::new(slen, 1.5),
                        grow: -5.0,
                        color: if is_slag {
                            [1.0, 0.68, 0.20, 0.98]
                        } else {
                            [0.52, 0.96, 1.0, 0.98]
                        },
                        life: slife,
                        max_life: slife,
                        shape: 2,
                    });
                }
            }

            ImpactStyle::MissileBlast => {
                if on_water {
                    self.spawn_ordnance_impact(pos, angle, ImpactStyle::TorpedoGeyser, radius.max(20.0), true);
                    return;
                }
                let exp_sz = (radius * 2.2).clamp(28.0, 68.0);
                // 1) Pixel shockwave + HE warhead fireball
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.0,
                    size: Vec2::splat(exp_sz * 0.68),
                    grow: radius * 1.9,
                    tint: [1.0, 0.95, 0.85, 0.76],
                    life: 0.22,
                    max_life: 0.22,
                    anim: SpriteAnimKind::Shockwave,
                    custom_key: None,
                    fade_out: false,
                });
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.0,
                    size: Vec2::splat(exp_sz),
                    grow: radius * 0.45,
                    tint: [1.0, 1.0, 1.0, 1.0],
                    life: 0.38,
                    max_life: 0.38,
                    anim: SpriteAnimKind::HeExplosion,
                    custom_key: None,
                    fade_out: false,
                });
                // 2) Signature radiating WHITE rocket-propellant smoke petals!
                for i in 0..4 {
                    let a = rand_ang + i as f32 * 1.57 + self.rng.range_f32(-0.25, 0.25);
                    let spd = self.rng.range_f32(28.0, 66.0);
                    let life = self.rng.range_f32(0.55, 0.95);
                    let spin = self.rng.range_f32(-1.4, 1.4);
                    let ssz = self.rng.range_f32(10.0, 16.0);
                    self.push_sprite_fx(SpriteEffect {
                        pos,
                        vel: angle_to_vec2(a) * spd,
                        drag: 2.6,
                        angle: a,
                        spin,
                        size: Vec2::splat(ssz),
                        grow: 14.0,
                        tint: [0.88, 0.88, 0.86, 0.74],
                        life,
                        max_life: life,
                        anim: SpriteAnimKind::SmokePuff(i),
                        custom_key: None,
                        fade_out: true,
                    });
                }
                for _ in 0..7 {
                    let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    let spd = self.rng.range_f32(65.0, 155.0);
                    let slife = self.rng.range_f32(0.16, 0.32);
                    let slen = self.rng.range_f32(4.0, 7.5);
                    self.push_particle(Particle {
                        pos,
                        vel: angle_to_vec2(a) * spd,
                        angle: a,
                        size: Vec2::new(slen, 1.4),
                        grow: -4.0,
                        color: [1.0, 0.84, 0.36, 0.96],
                        life: slife,
                        max_life: slife,
                        shape: 2,
                    });
                }
            }

            ImpactStyle::TorpedoGeyser => {
                let eff_r = radius.max(24.0);
                let wsp_sz = (eff_r * 2.5).clamp(36.0, 118.0);
                let wsp_life = (0.46 + eff_r * 0.004).clamp(0.46, 0.72);
                // 1) Pixel water pressure ring
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.25,
                    size: Vec2::splat(wsp_sz * 0.62),
                    grow: eff_r * 2.1,
                    tint: [0.76, 0.94, 1.0, 0.80],
                    life: 0.34,
                    max_life: 0.34,
                    anim: SpriteAnimKind::Shockwave,
                    custom_key: None,
                    fade_out: false,
                });
                // 2) Towering 2-stage foaming ocean geyser (dark navy base + bright white spray crown!)
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.0,
                    size: Vec2::splat(wsp_sz),
                    grow: eff_r * 0.65,
                    tint: [0.85, 0.95, 1.0, 0.96],
                    life: wsp_life,
                    max_life: wsp_life,
                    anim: SpriteAnimKind::WaterSplash,
                    custom_key: None,
                    fade_out: false,
                });
                self.push_sprite_fx(SpriteEffect {
                    pos: pos + Vec2::new(0.0, -eff_r * 0.22),
                    vel: Vec2::new(0.0, -28.0),
                    drag: 2.2,
                    angle: rand_ang + 1.1,
                    spin: 0.0,
                    size: Vec2::splat(wsp_sz * 0.72),
                    grow: eff_r * 0.45,
                    tint: [1.0, 1.0, 1.0, 0.92],
                    life: wsp_life * 0.88,
                    max_life: wsp_life * 0.88,
                    anim: SpriteAnimKind::WaterSplash,
                    custom_key: None,
                    fade_out: false,
                });
                // 3) 12 sparkling white-cyan water droplets arcing outward
                for _ in 0..12 {
                    let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
                    let spd = self.rng.range_f32(45.0, 130.0);
                    let slife = self.rng.range_f32(0.28, 0.52);
                    let dsz = self.rng.range_f32(2.2, 4.0);
                    self.push_particle(Particle {
                        pos,
                        vel: angle_to_vec2(a) * spd,
                        angle: a,
                        size: Vec2::splat(dsz),
                        grow: -2.2,
                        color: [0.88, 0.97, 1.0, 0.92],
                        life: slife,
                        max_life: slife,
                        shape: 0,
                    });
                }
            }

            ImpactStyle::BeamBurn => {
                self.push_sprite_fx(SpriteEffect {
                    pos,
                    vel: Vec2::ZERO,
                    drag: 0.0,
                    angle: rand_ang,
                    spin: 0.0,
                    size: Vec2::splat(22.0),
                    grow: 10.0,
                    tint: [0.75, 0.98, 1.0, 0.98],
                    life: 0.20,
                    max_life: 0.20,
                    anim: SpriteAnimKind::EnergyImpact,
                    custom_key: None,
                    fade_out: false,
                });
                for _ in 0..5 {
                    let a = reflect_base + self.rng.range_f32(-1.0, 1.0);
                    let spd = self.rng.range_f32(45.0, 115.0);
                    let slife = self.rng.range_f32(0.12, 0.24);
                    let slen = self.rng.range_f32(3.5, 6.0);
                    self.push_particle(Particle {
                        pos,
                        vel: angle_to_vec2(a) * spd,
                        angle: a,
                        size: Vec2::new(slen, 1.3),
                        grow: -4.0,
                        color: [0.65, 0.98, 1.0, 0.96],
                        life: slife,
                        max_life: slife,
                        shape: 2,
                    });
                }
            }
        }
    }
}
