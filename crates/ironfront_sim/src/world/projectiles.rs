use glam::Vec2;
use ironfront_core::{angle_to_vec2, visual_vertical_lift, FactionId, LayerId, UnitId, MAX_FACTIONS};
use ironfront_data::{AmmoCategory, DataRegistry, ImpactStyle, ProjectileKind, WeaponDef};
use rustc_hash::FxHashSet;

use crate::events::{NamedEffectSlot, VfxEvent};

use super::{Projectile, SimWorld};

impl SimWorld {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fire_weapon_mount(
        &mut self,
        idx: usize,
        weapon_idx: u8,
        weapon: &WeaponDef,
        mount_world: Vec2,
        fire_angle: f32,
        tidx: usize,
        tpos: Vec2,
        barrel_cursor: u8,
        shots: u8,
        registry: &DataRegistry,
    ) {
        let fwd = angle_to_vec2(fire_angle);
        let right = Vec2::new(-fwd.y, fwd.x);
        let target_uid = self.units.unit_id(tidx);
        let source_uid = self.units.unit_id(idx);
        let source_def = self.units.def_id[idx];
        let src_faction = self.units.faction[idx];
        let ammo_cat = weapon.effective_ammo_category();
        let trail_style = weapon.effective_trail_style();
        let impact_style = weapon.effective_impact_style();
        let proj_size = weapon
            .projectile_size
            .unwrap_or_else(|| default_caliber_size(weapon.projectile_kind));

        let src_alt = self.units.altitude.get(idx).copied().unwrap_or(0.0);
        let src_tier = self.map.tier_at_world(mount_world);
        let src_lift = visual_vertical_lift(src_alt, src_tier);

        for b in 0..shots {
            let barrel_idx = barrel_cursor.wrapping_add(b) as usize;
            let [m_fwd, m_lat] = weapon.muzzle_for_shot(barrel_idx);
            let muzzle_pos = mount_world + fwd * m_fwd + right * m_lat;
            let visual_muzzle = muzzle_pos - Vec2::new(0.0, src_lift);

            if self.vfx_events.len() < 6000 {
                self.vfx_events.push(VfxEvent::MuzzleFlash {
                    pos: visual_muzzle,
                    angle: fire_angle,
                    kind: weapon.projectile_kind,
                    scale: weapon.muzzle_flash_scale,
                    def_id: source_def,
                    weapon_idx,
                });
                if let Some([ef, el]) = weapon.eject_casing_offset {
                    let eject_pos = mount_world + fwd * ef + right * el - Vec2::new(0.0, src_lift);
                    let eject_ang = fire_angle
                        + if el >= 0.0 {
                            std::f32::consts::FRAC_PI_2 + 0.35
                        } else {
                            -(std::f32::consts::FRAC_PI_2 + 0.35)
                        };
                    self.vfx_events.push(VfxEvent::NamedEffect {
                        pos: eject_pos,
                        angle: eject_ang,
                        def_id: source_def,
                        weapon_idx,
                        slot: NamedEffectSlot::Casing,
                        scale: 1.0,
                    });
                }
            }

            // Instant Hitscan Energy/Laser Beam resolution!
            if weapon.hitscan {
                let hit_pos = if self.units.alive.get(tidx).copied().unwrap_or(false) {
                    self.units.pos[tidx]
                } else {
                    tpos
                };
                let tgt_alt_raw = if self.units.alive.get(tidx).copied().unwrap_or(false) {
                    self.units.altitude[tidx]
                } else {
                    0.0
                };
                let tgt_lift = visual_vertical_lift(tgt_alt_raw, self.map.tier_at_world(hit_pos));
                let visual_hit = hit_pos - Vec2::new(0.0, tgt_lift);
                self.apply_damage(
                    tidx,
                    src_faction,
                    source_uid,
                    weapon.damage,
                    weapon.armor_pen,
                    weapon.shield_pierce,
                    ammo_cat,
                    registry,
                );
                if self.vfx_events.len() < 7500 {
                    self.vfx_events.push(VfxEvent::HitscanBeam {
                        from: visual_muzzle,
                        to: visual_hit,
                        color: [0.35, 0.92, 1.0, 0.95],
                        width: (proj_size[1] * 1.1).clamp(1.8, 4.5),
                    });
                    self.vfx_events.push(VfxEvent::OrdnanceImpact {
                        pos: visual_hit,
                        angle: (visual_hit - visual_muzzle).to_angle(),
                        style: impact_style,
                        radius: weapon.splash_radius.max(12.0),
                        on_water: self.map.terrain_at_world(hit_pos).is_water(),
                    });
                }
                continue;
            }

            let spread = if weapon.burst_spread > 0.0 {
                self.rng.range_f32(-weapon.burst_spread, weapon.burst_spread)
            } else {
                0.0
            };
            let aim_target = if weapon.inaccuracy_radius > 0.0 {
                let ang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                let rad = self.rng.range_f32(0.0, 1.0).sqrt() * weapon.inaccuracy_radius;
                tpos + Vec2::new(ang.cos() * rad, ang.sin() * rad)
            } else {
                tpos
            };
            let dist = muzzle_pos.distance(aim_target).max(16.0);
            let max_speed = weapon.projectile_speed.max(20.0);
            let init_speed = weapon.launch_speed.unwrap_or(max_speed).clamp(20.0, max_speed);
            let total_flight_time = (dist / max_speed).max(0.05);
            let vel = if weapon.ballistic_arc > 0.0 {
                (aim_target - muzzle_pos) / total_flight_time
            } else {
                angle_to_vec2(fire_angle + spread) * init_speed
            };
            let max_life = (weapon.range * 1.55 / (max_speed * 0.75)).min(6.5);
            let life = if weapon.ballistic_arc > 0.0 {
                total_flight_time + 0.05
            } else {
                (total_flight_time + 0.45).min(max_life)
            };
            let tgt_alt = if self.units.alive.get(tidx).copied().unwrap_or(false) {
                self.units.altitude[tidx]
            } else {
                0.0
            };
            let start_z = self.map.surface_height_at_world(muzzle_pos) + 10.0 + src_alt;
            let target_z = self.map.surface_height_at_world(aim_target) + 10.0 + tgt_alt;
            let init_height = if ammo_cat == AmmoCategory::Torpedo {
                0.0
            } else {
                src_lift
            };
            self.projectiles.push(Projectile {
                alive: true,
                faction: src_faction,
                source_unit: source_uid,
                source_def,
                weapon_idx,
                pos: muzzle_pos,
                prev_pos: muzzle_pos,
                vel,
                target_pos: aim_target,
                target_unit: target_uid,
                speed: init_speed,
                max_speed,
                accel: weapon.projectile_accel,
                turn_rate: weapon.projectile_turn_rate.max(1.0),
                damage: weapon.damage,
                armor_pen: weapon.armor_pen,
                shield_pierce: weapon.shield_pierce,
                splash_radius: weapon.splash_radius,
                kind: weapon.projectile_kind,
                category: ammo_cat,
                trail_style,
                impact_style,
                pierce_remaining: weapon.pierce_count,
                last_pierced_unit: UnitId::INVALID,
                visual_size: proj_size,
                interceptable: weapon.interceptable,
                can_hit_air: weapon.can_hit_air,
                can_hit_submerged: weapon.can_hit_submerged,
                ballistic_arc: weapon.ballistic_arc,
                total_flight_time,
                elapsed_flight: 0.0,
                height: init_height,
                start_z,
                target_z,
                life,
            });
        }
    }

    pub(super) fn update_point_defense(&mut self, registry: &DataRegistry, _dt: f32) {
        if self.projectiles.is_empty() {
            return;
        }
        let mut intercepted_indices: Vec<(usize, FactionId, Vec2, [f32; 4])> = Vec::new();
        let mut claimed: FxHashSet<usize> = FxHashSet::default();

        for idx in 0..self.units.len() {
            if !self.units.alive[idx]
                || self.units.build_completion[idx] < 0.99
                || self.units.pd_cd[idx] > 0.0
            {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            let Some(pd) = &def.point_defense else {
                continue;
            };
            let my_pos = self.units.pos[idx];
            let my_faction = self.units.faction[idx];
            let range_sq = pd.range * pd.range;
            let mut shots_left = pd.burst;

            self.proj_grid.query_radius(my_pos, pd.range, |pidx_u32| {
                if shots_left == 0 {
                    return;
                }
                let pidx = pidx_u32 as usize;
                if claimed.contains(&pidx) {
                    return;
                }
                let p = &self.projectiles[pidx];
                if p.alive
                    && p.interceptable
                    && self.is_enemy(p.faction, my_faction)
                    && my_pos.distance_squared(p.pos) <= range_sq
                {
                    claimed.insert(pidx);
                    intercepted_indices.push((pidx, my_faction, my_pos, pd.beam_color));
                    shots_left -= 1;
                }
            });

            if shots_left < pd.burst {
                self.units.pd_cd[idx] = pd.cooldown;
            }
        }

        for (pidx, pd_fac, from_pos, color) in intercepted_indices {
            if self.projectiles[pidx].alive {
                let to_pos = self.projectiles[pidx].pos;
                self.projectiles[pidx].alive = false;
                self.metrics.interceptions_total += 1;
                if (pd_fac.0 as usize) < MAX_FACTIONS {
                    self.faction_stats[pd_fac.0 as usize].pd_intercepts += 1;
                }
                if self.vfx_events.len() < 7500 {
                    self.vfx_events.push(VfxEvent::PointDefenseBeam {
                        from: from_pos,
                        to: to_pos,
                        color,
                    });
                    self.vfx_events.push(VfxEvent::InterceptionBurst { pos: to_pos });
                }
            }
        }
    }

    pub(super) fn update_projectiles(&mut self, registry: &DataRegistry, dt: f32) {
        struct ProjHit {
            pos: Vec2,
            angle: f32,
            src_faction: FactionId,
            source_unit: UnitId,
            source_def: ironfront_core::UnitDefId,
            weapon_idx: u8,
            damage: f32,
            armor_pen: f32,
            shield_pierce: f32,
            splash: f32,
            category: AmmoCategory,
            impact_style: ImpactStyle,
            can_hit_air: bool,
            can_hit_sub: bool,
            direct_idx: Option<usize>,
        }
        let mut hits: Vec<ProjHit> = Vec::new();

        for p in &mut self.projectiles {
            if !p.alive {
                continue;
            }
            p.prev_pos = p.pos;
            p.life -= dt;
            p.elapsed_flight += dt;

            if p.ballistic_arc > 0.0 {
                let t = (p.elapsed_flight / p.total_flight_time.max(0.05)).clamp(0.0, 1.0);
                p.height = 4.0 * p.ballistic_arc * t * (1.0 - t);
                p.pos += p.vel * dt;
                if t >= 1.0 || p.life <= 0.0 {
                    p.alive = false;
                    p.height = 0.0;
                    hits.push(ProjHit {
                        pos: p.pos,
                        angle: p.vel.to_angle(),
                        src_faction: p.faction,
                        source_unit: p.source_unit,
                        source_def: p.source_def,
                        weapon_idx: p.weapon_idx,
                        damage: p.damage,
                        armor_pen: p.armor_pen,
                        shield_pierce: p.shield_pierce,
                        splash: p.splash_radius.max(18.0),
                        category: p.category,
                        impact_style: p.impact_style,
                        can_hit_air: p.can_hit_air,
                        can_hit_sub: p.can_hit_submerged,
                        direct_idx: None,
                    });
                }
                continue;
            }

            // Smooth cold-launch -> rocket motor ignition acceleration curve (Missiles & Torpedoes!)
            if p.accel > 0.0 && p.max_speed > p.speed {
                p.speed = (p.speed + p.accel * dt).min(p.max_speed);
                let dir = p.vel.normalize_or_zero();
                if dir.length_squared() > 0.01 {
                    p.vel = dir * p.speed;
                }
            }

            // Smooth visual flight elevation interpolation for air-to-ground, ground-to-air & air-to-air ordnance!
            if p.category != AmmoCategory::Torpedo {
                let t = (p.elapsed_flight / p.total_flight_time.max(0.05)).clamp(0.0, 1.0);
                let s_surf = self.map.surface_height_at_world(p.prev_pos);
                let t_surf = self.map.surface_height_at_world(p.target_pos);
                let s_alt = (p.start_z - s_surf - 10.0).max(0.0);
                let t_alt = (p.target_z - t_surf - 10.0).max(0.0);
                let sz_lift = visual_vertical_lift(s_alt, self.map.tier_at_world(p.prev_pos));
                let tz_lift = visual_vertical_lift(t_alt, self.map.tier_at_world(p.target_pos));
                p.height = sz_lift + (tz_lift - sz_lift) * t;
            }

            if p.category.is_guided()
                || matches!(p.kind, ProjectileKind::Missile | ProjectileKind::Torpedo)
            {
                if let Some(tidx) = self.units.resolve(p.target_unit) {
                    p.target_pos = self.units.pos[tidx];
                    let desired = (p.target_pos - p.pos).normalize_or_zero() * p.speed;
                    let turn = (dt * p.turn_rate.max(2.0)).min(1.0);
                    p.vel = p.vel.lerp(desired, turn).normalize_or_zero() * p.speed;
                }
            }

            p.pos += p.vel * dt;

            // Mid-flight 3D terrain / cliff / shoreline collision check:
            // - Guided Missiles smoothly climb over cliffs visually & physically.
            // - Direct-fire ordnance (Light / Medium / Railgun) slams straight into rock cliff walls!
            // - Torpedoes detonate immediately against dry shorelines!
            if p.category == AmmoCategory::Missile {
                let ground_z = self.map.surface_height_at_world(p.pos);
                let target_h = (ground_z * 0.45 + 10.0).min(34.0);
                p.height += (target_h - p.height) * (dt * 8.0).min(1.0);
            } else {
                let frac = (p.elapsed_flight / p.total_flight_time.max(0.05)).clamp(0.0, 1.0);
                let proj_z = p.start_z + (p.target_z - p.start_z) * frac;
                if let Some((terrain_hit_pos, _on_water)) = self.map.check_projectile_terrain_hit(
                    p.prev_pos,
                    p.pos,
                    proj_z,
                    p.category,
                    p.ballistic_arc,
                ) {
                    p.alive = false;
                    hits.push(ProjHit {
                        pos: terrain_hit_pos,
                        angle: p.vel.to_angle(),
                        src_faction: p.faction,
                        source_unit: p.source_unit,
                        source_def: p.source_def,
                        weapon_idx: p.weapon_idx,
                        damage: p.damage,
                        armor_pen: p.armor_pen,
                        shield_pierce: p.shield_pierce,
                        splash: p.splash_radius,
                        category: p.category,
                        impact_style: p.impact_style,
                        can_hit_air: p.can_hit_air,
                        can_hit_sub: p.can_hit_submerged,
                        direct_idx: None,
                    });
                    continue;
                }
            }

            // Continuous swept segment-to-circle hit detection (prevents high-speed Railgun/Bullet tunneling!)
            let mut hit_unit: Option<usize> = None;
            if let Some(tidx) = self.units.resolve(p.target_unit) {
                if self.units.unit_id(tidx) != p.last_pierced_unit {
                    let tr = registry.get(self.units.def_id[tidx]).radius + 6.0;
                    if dist_sq_point_to_segment(p.prev_pos, p.pos, self.units.pos[tidx]) <= tr * tr
                    {
                        hit_unit = Some(tidx);
                    }
                }
            }
            // If locked target died/dodged OR projectile is piercing straight through a column, check enemies along segment!
            if hit_unit.is_none() {
                let mid = (p.prev_pos + p.pos) * 0.5;
                let seg_r = p.prev_pos.distance(p.pos) * 0.5 + 24.0;
                let p_fac = p.faction;
                let p_prev = p.prev_pos;
                let p_cur = p.pos;
                let p_air = p.can_hit_air;
                let p_sub = p.can_hit_submerged;
                let p_last = p.last_pierced_unit;
                let mut best_d2 = f32::MAX;
                self.unit_grid.query_radius(mid, seg_r, |uidx| {
                    let i = uidx as usize;
                    if !self.units.alive[i] || self.units.unit_id(i) == p_last {
                        return;
                    }
                    let u_fac = self.units.faction[i];
                    let hostile = u_fac != p_fac
                        && self.faction_teams[u_fac.0 as usize]
                            != self.faction_teams[p_fac.0 as usize];
                    if !hostile {
                        return;
                    }
                    let d = registry.get(self.units.def_id[i]);
                    let eff_layer = self.units.effective_layer(i, d);
                    let is_airborne = eff_layer >= LayerId::LOW_AIR;
                    if (is_airborne && !p_air) || (d.is_submersible && !p_sub) {
                        return;
                    }
                    let tr = d.radius + 4.0;
                    let d2 = dist_sq_point_to_segment(p_prev, p_cur, self.units.pos[i]);
                    if d2 <= tr * tr && d2 < best_d2 {
                        best_d2 = d2;
                        hit_unit = Some(i);
                    }
                });
            }

            if let Some(hidx) = hit_unit {
                let hit_pos = self.units.pos[hidx];
                hits.push(ProjHit {
                    pos: hit_pos,
                    angle: p.vel.to_angle(),
                    src_faction: p.faction,
                    source_unit: p.source_unit,
                    source_def: p.source_def,
                    weapon_idx: p.weapon_idx,
                    damage: p.damage,
                    armor_pen: p.armor_pen,
                    shield_pierce: p.shield_pierce,
                    splash: p.splash_radius,
                    category: p.category,
                    impact_style: p.impact_style,
                    can_hit_air: p.can_hit_air,
                    can_hit_sub: p.can_hit_submerged,
                    direct_idx: Some(hidx),
                });
                // Multi-target piercing (e.g. Heavy Railgun skewers straight through a column of tanks!)
                if p.pierce_remaining > 0 {
                    p.pierce_remaining -= 1;
                    p.last_pierced_unit = self.units.unit_id(hidx);
                    p.target_unit = UnitId::INVALID;
                    p.damage *= 0.82;
                } else {
                    p.alive = false;
                }
            } else if p.life <= 0.0 {
                p.alive = false;
                if p.splash_radius > 1.0 {
                    hits.push(ProjHit {
                        pos: p.pos,
                        angle: p.vel.to_angle(),
                        src_faction: p.faction,
                        source_unit: p.source_unit,
                        source_def: p.source_def,
                        weapon_idx: p.weapon_idx,
                        damage: p.damage,
                        armor_pen: p.armor_pen,
                        shield_pierce: p.shield_pierce,
                        splash: p.splash_radius,
                        category: p.category,
                        impact_style: p.impact_style,
                        can_hit_air: p.can_hit_air,
                        can_hit_sub: p.can_hit_submerged,
                        direct_idx: None,
                    });
                }
            }
        }

        for h in hits {
            if let Some(w) = registry.get(h.source_def).weapons.get(h.weapon_idx as usize) {
                if self.vfx_events.len() < 8000 {
                    if w.impact_effect.is_some() {
                        self.vfx_events.push(VfxEvent::NamedEffect {
                            pos: h.pos,
                            angle: h.angle,
                            def_id: h.source_def,
                            weapon_idx: h.weapon_idx,
                            slot: NamedEffectSlot::Impact,
                            scale: 1.0,
                        });
                    }
                    if w.sfx_impact.is_some() {
                        self.vfx_events.push(VfxEvent::CustomSfx {
                            pos: h.pos,
                            def_id: h.source_def,
                            weapon_idx: h.weapon_idx,
                            is_death: false,
                        });
                    }
                }
            }
            let on_water = self.map.terrain_at_world(h.pos).is_water();
            if h.splash > 1.0 {
                let mut victims = Vec::new();
                self.unit_grid.query_radius(h.pos, h.splash, |uidx| {
                    let i = uidx as usize;
                    if self.units.alive[i]
                        && (registry.rules.combat.friendly_fire
                            || self.is_enemy(self.units.faction[i], h.src_faction))
                    {
                        let d = registry.get(self.units.def_id[i]);
                        let eff_layer = self.units.effective_layer(i, d);
                        let is_airborne = eff_layer >= LayerId::LOW_AIR;
                        if (!is_airborne || h.can_hit_air)
                            && (!d.is_submersible || h.can_hit_sub)
                            && self.units.pos[i].distance(h.pos) <= h.splash + d.radius
                        {
                            victims.push(i);
                        }
                    }
                });
                for v in victims {
                    let dist = self.units.pos[v].distance(h.pos);
                    let falloff = (1.0 - (dist / (h.splash + 12.0)).clamp(0.0, 0.7)).max(0.3);
                    self.apply_damage(
                        v,
                        h.src_faction,
                        h.source_unit,
                        h.damage * falloff,
                        h.armor_pen,
                        h.shield_pierce,
                        h.category,
                        registry,
                    );
                }
                if self.vfx_events.len() < 8000 {
                    self.vfx_events.push(VfxEvent::OrdnanceImpact {
                        pos: h.pos,
                        angle: h.angle,
                        style: h.impact_style,
                        radius: h.splash,
                        on_water,
                    });
                }
            } else if let Some(v) = h.direct_idx {
                self.apply_damage(
                    v,
                    h.src_faction,
                    h.source_unit,
                    h.damage,
                    h.armor_pen,
                    h.shield_pierce,
                    h.category,
                    registry,
                );
                if self.vfx_events.len() < 8000 {
                    self.vfx_events.push(VfxEvent::OrdnanceImpact {
                        pos: h.pos,
                        angle: h.angle,
                        style: h.impact_style,
                        radius: 14.0,
                        on_water,
                    });
                }
            }
        }

        self.projectiles.retain(|p| p.alive);
    }
}

#[inline]
fn dist_sq_point_to_segment(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 0.0001 {
        return a.distance_squared(p);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (a + ab * t).distance_squared(p)
}

#[inline]
fn default_caliber_size(kind: ProjectileKind) -> [f32; 2] {
    match kind {
        ProjectileKind::Bullet => [5.0, 1.4],
        ProjectileKind::Shell => [10.0, 2.8],
        ProjectileKind::Missile => [10.5, 2.8],
        ProjectileKind::Torpedo => [10.0, 2.6],
        ProjectileKind::Laser => [18.0, 2.2],
        ProjectileKind::Plasma => [9.0, 4.0],
        ProjectileKind::Railgun => [24.0, 3.2],
        ProjectileKind::Bomb => [7.0, 4.5],
    }
}
