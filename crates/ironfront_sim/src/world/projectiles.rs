use glam::Vec2;
use ironfront_core::{angle_to_vec2, FactionId, LayerId, UnitId, MAX_FACTIONS};
use ironfront_data::{DataRegistry, ProjectileKind, WeaponDef};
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
    ) {
        let fwd = angle_to_vec2(fire_angle);
        let right = Vec2::new(-fwd.y, fwd.x);
        let target_uid = self.units.unit_id(tidx);
        let source_uid = self.units.unit_id(idx);
        let source_def = self.units.def_id[idx];
        let proj_size = weapon
            .projectile_size
            .unwrap_or_else(|| default_caliber_size(weapon.projectile_kind));

        for b in 0..shots {
            let barrel_idx = barrel_cursor.wrapping_add(b) as usize;
            let [m_fwd, m_lat] = weapon.muzzle_for_shot(barrel_idx);
            let muzzle_pos = mount_world + fwd * m_fwd + right * m_lat;

            if self.vfx_events.len() < 6000 {
                self.vfx_events.push(VfxEvent::MuzzleFlash {
                    pos: muzzle_pos,
                    angle: fire_angle,
                    kind: weapon.projectile_kind,
                    scale: weapon.muzzle_flash_scale,
                    def_id: source_def,
                    weapon_idx,
                });
                if let Some([ef, el]) = weapon.eject_casing_offset {
                    let eject_pos = mount_world + fwd * ef + right * el;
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
            let total_flight_time = (dist / weapon.projectile_speed.max(1.0)).max(0.05);
            let vel = if weapon.ballistic_arc > 0.0 {
                (aim_target - muzzle_pos) / total_flight_time
            } else {
                angle_to_vec2(fire_angle + spread) * weapon.projectile_speed
            };
            let max_life = (weapon.range * 1.45 / weapon.projectile_speed.max(1.0)).min(6.0);
            let life = if weapon.ballistic_arc > 0.0 {
                total_flight_time + 0.05
            } else {
                (total_flight_time + 0.35).min(max_life)
            };
            self.projectiles.push(Projectile {
                alive: true,
                faction: self.units.faction[idx],
                source_unit: source_uid,
                source_def,
                weapon_idx,
                pos: muzzle_pos,
                prev_pos: muzzle_pos,
                vel,
                target_pos: aim_target,
                target_unit: target_uid,
                speed: weapon.projectile_speed,
                damage: weapon.damage,
                armor_pen: weapon.armor_pen,
                shield_pierce: weapon.shield_pierce,
                splash_radius: weapon.splash_radius,
                kind: weapon.projectile_kind,
                visual_size: proj_size,
                interceptable: weapon.interceptable,
                can_hit_air: weapon.can_hit_air,
                can_hit_submerged: weapon.can_hit_submerged,
                ballistic_arc: weapon.ballistic_arc,
                total_flight_time,
                elapsed_flight: 0.0,
                height: 0.0,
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
        let mut hits: Vec<(
            Vec2,
            FactionId,
            UnitId,
            ironfront_core::UnitDefId,
            u8,
            f32,
            f32,
            f32,
            f32,
            bool,
            bool,
            Option<usize>,
        )> = Vec::new();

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
                    hits.push((
                        p.pos,
                        p.faction,
                        p.source_unit,
                        p.source_def,
                        p.weapon_idx,
                        p.damage,
                        p.armor_pen,
                        p.shield_pierce,
                        p.splash_radius.max(18.0),
                        p.can_hit_air,
                        p.can_hit_submerged,
                        None,
                    ));
                }
                continue;
            }

            if matches!(p.kind, ProjectileKind::Missile | ProjectileKind::Torpedo) {
                if let Some(tidx) = self.units.resolve(p.target_unit) {
                    p.target_pos = self.units.pos[tidx];
                    let desired = (p.target_pos - p.pos).normalize_or_zero() * p.speed;
                    p.vel = p.vel.lerp(desired, (dt * 7.5).min(1.0)).normalize_or_zero() * p.speed;
                }
            }

            p.pos += p.vel * dt;

            // Continuous swept segment-to-circle hit detection (prevents high-speed Railgun/Bullet tunneling!)
            let mut hit_unit: Option<usize> = None;
            if let Some(tidx) = self.units.resolve(p.target_unit) {
                let tr = registry.get(self.units.def_id[tidx]).radius + 6.0;
                if dist_sq_point_to_segment(p.prev_pos, p.pos, self.units.pos[tidx]) <= tr * tr {
                    hit_unit = Some(tidx);
                }
            }
            // If locked target died or dodged, allow non-splash shells/lasers to strike enemy units blocking their flight path!
            if hit_unit.is_none() {
                let mid = (p.prev_pos + p.pos) * 0.5;
                let seg_r = p.prev_pos.distance(p.pos) * 0.5 + 24.0;
                let p_fac = p.faction;
                let p_prev = p.prev_pos;
                let p_cur = p.pos;
                let p_air = p.can_hit_air;
                let p_sub = p.can_hit_submerged;
                let mut best_d2 = f32::MAX;
                self.unit_grid.query_radius(mid, seg_r, |uidx| {
                    let i = uidx as usize;
                    if !self.units.alive[i] {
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

            if hit_unit.is_some() || p.life <= 0.0 {
                p.alive = false;
                hits.push((
                    p.pos,
                    p.faction,
                    p.source_unit,
                    p.source_def,
                    p.weapon_idx,
                    p.damage,
                    p.armor_pen,
                    p.shield_pierce,
                    p.splash_radius,
                    p.can_hit_air,
                    p.can_hit_submerged,
                    hit_unit,
                ));
            }
        }

        for (
            pos,
            src_faction,
            source_unit,
            source_def,
            weapon_idx,
            damage,
            armor_pen,
            shield_pierce,
            splash,
            can_hit_air,
            can_hit_sub,
            direct_idx,
        ) in hits
        {
            if let Some(w) = registry.get(source_def).weapons.get(weapon_idx as usize) {
                if self.vfx_events.len() < 8000 {
                    if w.impact_effect.is_some() {
                        self.vfx_events.push(VfxEvent::NamedEffect {
                            pos,
                            angle: 0.0,
                            def_id: source_def,
                            weapon_idx,
                            slot: NamedEffectSlot::Impact,
                            scale: 1.0,
                        });
                    }
                    if w.sfx_impact.is_some() {
                        self.vfx_events.push(VfxEvent::CustomSfx {
                            pos,
                            def_id: source_def,
                            weapon_idx,
                            is_death: false,
                        });
                    }
                }
            }
            if splash > 1.0 {
                let mut victims = Vec::new();
                self.unit_grid.query_radius(pos, splash, |uidx| {
                    let i = uidx as usize;
                    if self.units.alive[i]
                        && (registry.rules.combat.friendly_fire
                            || self.is_enemy(self.units.faction[i], src_faction))
                    {
                        let d = registry.get(self.units.def_id[i]);
                        let eff_layer = self.units.effective_layer(i, d);
                        let is_airborne = eff_layer >= LayerId::LOW_AIR;
                        if (!is_airborne || can_hit_air)
                            && (!d.is_submersible || can_hit_sub)
                            && self.units.pos[i].distance(pos) <= splash + d.radius
                        {
                            victims.push(i);
                        }
                    }
                });
                for v in victims {
                    let dist = self.units.pos[v].distance(pos);
                    let falloff = (1.0 - (dist / (splash + 12.0)).clamp(0.0, 0.7)).max(0.3);
                    self.apply_damage(
                        v,
                        src_faction,
                        source_unit,
                        damage * falloff,
                        armor_pen,
                        shield_pierce,
                        registry,
                    );
                }
                if self.vfx_events.len() < 8000 {
                    let on_water = self.map.terrain_at_world(pos).is_water();
                    self.vfx_events.push(VfxEvent::Explosion {
                        pos,
                        radius: splash,
                        on_water,
                    });
                }
            } else if let Some(v) = direct_idx {
                self.apply_damage(
                    v,
                    src_faction,
                    source_unit,
                    damage,
                    armor_pen,
                    shield_pierce,
                    registry,
                );
                if self.vfx_events.len() < 8000 {
                    let on_water = self.map.terrain_at_world(pos).is_water();
                    let pkind = registry
                        .get(source_def)
                        .weapons
                        .get(weapon_idx as usize)
                        .map_or(ironfront_data::ProjectileKind::Bullet, |w| w.projectile_kind);
                    self.vfx_events.push(VfxEvent::HitImpact {
                        pos,
                        kind: pkind,
                        on_water,
                    });
                }
            }
        }

        self.projectiles.retain(|p| p.alive);
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_damage(
        &mut self,
        target_idx: usize,
        src_faction: FactionId,
        attacker_id: UnitId,
        raw_damage: f32,
        armor_pen: f32,
        shield_pierce: f32,
        registry: &DataRegistry,
    ) {
        if !self.units.alive[target_idx] {
            return;
        }
        let target_faction = self.units.faction[target_idx];
        let target_pos = self.units.pos[target_idx];
        let pierce_frac = shield_pierce.clamp(0.0, 1.0);
        let piercing_dmg = raw_damage * pierce_frac;
        let mut shieldable = raw_damage - piercing_dmg;
        let mut total_dealt = 0.0f32;

        if shieldable > 0.01 {
            for aura in &self.shield_auras_scratch {
                if self.is_ally(aura.faction, target_faction)
                    && aura.unit_idx != target_idx
                    && self.units.alive[aura.unit_idx]
                    && self.units.shield[aura.unit_idx] > 0.0
                    && aura.pos.distance_squared(target_pos) <= aura.radius_sq
                {
                    let absorbed = self.units.shield[aura.unit_idx].min(shieldable);
                    self.units.shield[aura.unit_idx] -= absorbed;
                    self.units.shield_flash[aura.unit_idx] = 1.0;
                    if let Some(sh) = &registry.get(self.units.def_id[aura.unit_idx]).shield {
                        self.units.shield_delay[aura.unit_idx] = sh.regen_delay;
                    }
                    shieldable -= absorbed;
                    total_dealt += absorbed;
                    if self.vfx_events.len() < 8000 {
                        self.vfx_events.push(VfxEvent::ShieldHit {
                            pos: target_pos,
                            radius: registry.get(self.units.def_id[target_idx]).radius + 6.0,
                        });
                    }
                    if shieldable <= 0.01 {
                        break;
                    }
                }
            }
        }

        let def = registry.get(self.units.def_id[target_idx]);
        if shieldable > 0.01 && self.units.shield[target_idx] > 0.0 {
            let absorbed = self.units.shield[target_idx].min(shieldable);
            self.units.shield[target_idx] -= absorbed;
            self.units.shield_flash[target_idx] = 1.0;
            if let Some(sh) = &def.shield {
                self.units.shield_delay[target_idx] = sh.regen_delay;
            }
            shieldable -= absorbed;
            total_dealt += absorbed;
            if self.vfx_events.len() < 8000 {
                self.vfx_events.push(VfxEvent::ShieldHit {
                    pos: target_pos,
                    radius: def.radius + 5.0,
                });
            }
        }

        let hull_incoming = shieldable + piercing_dmg;
        if hull_incoming > 0.01 {
            let bonus_armor = self
                .units
                .buff_armor_bonus
                .get(target_idx)
                .copied()
                .unwrap_or(0.0);
            let effective_armor = (def.armor + bonus_armor - armor_pen).max(0.0);
            let armor_k = registry.rules.combat.armor_mitigation_factor.max(0.1);
            let mitigated = hull_incoming * (100.0 / (100.0 + effective_armor * armor_k));
            self.units.hp[target_idx] -= mitigated;
            total_dealt += mitigated;
        }

        let sf = src_faction.0 as usize;
        let attacker_def = self
            .units
            .resolve(attacker_id)
            .map(|kidx| self.units.def_id[kidx]);
        if sf < MAX_FACTIONS {
            self.faction_stats[sf].damage_dealt += total_dealt as f64;
            self.telemetry
                .record_damage(src_faction, attacker_def, total_dealt as f64);
        }

        // Throttled battlefield UnderAttack alert (once every ~6 seconds per faction!)
        let tf_alert = target_faction.0 as usize;
        if total_dealt > 1.0
            && tf_alert < MAX_FACTIONS
            && self.tick.saturating_sub(self.last_attack_alert_tick[tf_alert]) >= 180
        {
            self.last_attack_alert_tick[tf_alert] = self.tick;
            self.battle_alerts.push(crate::events::BattleAlert {
                faction: target_faction,
                kind: crate::events::BattleAlertKind::UnderAttack,
                pos: target_pos,
                def_id: self.units.def_id[target_idx],
            });
        }

        if self.units.hp[target_idx] <= 0.0 {
            let on_water = self.map.terrain_at_world(target_pos).is_water();
            let exp_r = def.visual_size * 0.75;
            let bounty_xp = def.cost * registry.rules.veterancy.xp_per_kill_cost_ratio;
            let was_building = def.is_building;
            let lost_def_id = self.units.def_id[target_idx];
            let lost_def_name = def.id.clone();
            let lost_display_name = def.display_name.clone();
            let lost_cost = def.cost;
            self.units.despawn(target_idx);
            if was_building {
                self.nav_dirty = true;
            }
            self.metrics.units_destroyed_total += 1;

            self.telemetry.record_kill(
                self.tick,
                src_faction,
                attacker_def,
                target_faction,
                lost_def_id,
                &lost_display_name,
                was_building,
                lost_cost,
                [target_pos.x, target_pos.y],
            );

            let tf = target_faction.0 as usize;
            if tf < MAX_FACTIONS {
                if was_building {
                    self.faction_stats[tf].buildings_lost += 1;
                    self.battle_alerts.push(crate::events::BattleAlert {
                        faction: target_faction,
                        kind: crate::events::BattleAlertKind::StructureLost,
                        pos: target_pos,
                        def_id: lost_def_id,
                    });
                } else {
                    self.faction_stats[tf].units_lost += 1;
                }
            }
            if sf < MAX_FACTIONS {
                self.faction_stats[sf].units_killed += 1;
            }

            // Award veterancy XP to killer using `rules.toml` thresholds!
            let [t1, t2, t3] = registry.rules.veterancy.rank_thresholds;
            if let Some(kidx) = self.units.resolve(attacker_id) {
                self.units.xp[kidx] += bounty_xp;
                let new_rank = if self.units.xp[kidx] >= t3 {
                    3
                } else if self.units.xp[kidx] >= t2 {
                    2
                } else if self.units.xp[kidx] >= t1 {
                    1
                } else {
                    0
                };
                if new_rank > self.units.rank[kidx] {
                    self.units.rank[kidx] = new_rank;
                    let kdef = registry.get(self.units.def_id[kidx]);
                    self.units.hp[kidx] = (self.units.hp[kidx]
                        + kdef.max_hp * registry.rules.veterancy.hp_bonus_per_rank)
                        .min(self.units.effective_max_hp(kidx, kdef, registry));
                }
            }

            if self.vfx_events.len() < 8000 {
                self.vfx_events.push(VfxEvent::Explosion {
                    pos: target_pos,
                    radius: exp_r,
                    on_water,
                });
                if def.sfx_death.is_some() {
                    self.vfx_events.push(VfxEvent::CustomSfx {
                        pos: target_pos,
                        def_id: lost_def_id,
                        weapon_idx: 0,
                        is_death: true,
                    });
                }
            }

            if self.script_engine.has_scripts() {
                self.dispatch_script_hook(
                    "on_unit_killed",
                    vec![
                        rhai::Dynamic::from(lost_def_name),
                        rhai::Dynamic::from(target_faction.0 as i64),
                        rhai::Dynamic::from(src_faction.0 as i64),
                        rhai::Dynamic::from(target_pos.x as f64),
                        rhai::Dynamic::from(target_pos.y as f64),
                    ],
                    registry,
                );
            }
        }
    }

    /// Area damage burst callable from Mod scripts (`api.deal_area_damage`) or Active Abilities!
    pub(super) fn deal_script_area_damage(
        &mut self,
        src_faction: FactionId,
        pos: Vec2,
        radius: f32,
        damage: f32,
        armor_pen: f32,
        registry: &DataRegistry,
    ) {
        let mut victims = Vec::new();
        for i in 0..self.units.len() {
            if !self.units.alive[i] {
                continue;
            }
            if !(registry.rules.combat.friendly_fire
                || self.is_enemy(self.units.faction[i], src_faction))
            {
                continue;
            }
            let d = registry.get(self.units.def_id[i]);
            let max_r = radius + d.radius;
            if self.units.pos[i].distance_squared(pos) <= max_r * max_r {
                victims.push(i);
            }
        }
        for v in victims {
            let dist = self.units.pos[v].distance(pos);
            let falloff = (1.0 - (dist / (radius + 12.0)).clamp(0.0, 0.7)).max(0.3);
            self.apply_damage(
                v,
                src_faction,
                UnitId::INVALID,
                damage * falloff,
                armor_pen,
                0.0,
                registry,
            );
        }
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
