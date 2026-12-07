use glam::Vec2;
use ironfront_core::{
    angle_diff, angle_to_vec2, rotate_towards, ElevationTier, LayerId, MovementDomain,
};
use ironfront_data::{BarrelFireMode, DataRegistry};

use super::super::{SimWorld, AIRBORNE_ALTITUDE_THRESHOLD};
use super::{can_weapon_hit, compute_lead_aim_point};

impl SimWorld {
    pub(super) fn fire_unit_weapons(
        &mut self,
        idx: usize,
        fire_target: Option<(usize, Vec2)>,
        registry: &DataRegistry,
        dt: f32,
    ) {
        let def = registry.get(self.units.def_id[idx]);
            // Fire primary weapon (supports charge_time, custom barrel_fire_order, barrel_delay, buffs & power efficiency!)
            if let (Some(weapon), Some((tidx, tpos))) = (def.weapons.first(), fire_target) {
                let vet_rof = registry.rules.veterancy.fire_rate_bonus_per_rank;
                let buff_rof = self.units.buff_fire_rate_mult.get(idx).copied().unwrap_or(1.0);
                let p_eff = self
                    .faction_power_efficiency
                    .get(self.units.faction[idx].0 as usize)
                    .copied()
                    .unwrap_or(1.0);
                let vet_cd_mult =
                    1.0 / ((1.0 + self.units.rank[idx] as f32 * vet_rof) * buff_rof * p_eff).max(0.2);
                let mut ready = true;
                if weapon.charge_time > 0.0 {
                    self.units.weapon_charge[idx] += dt;
                    if self.units.weapon_charge[idx] < weapon.charge_time {
                        ready = false;
                    } else {
                        self.units.weapon_charge[idx] = 0.0;
                    }
                }
                if ready {
                    let hull_fwd = angle_to_vec2(self.units.heading[idx]);
                    let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
                    let mount_world = self.units.pos[idx]
                        + hull_fwd * weapon.mount_offset[0]
                        + hull_right * weapon.mount_offset[1];
                    let is_fixed = weapon.turret_fixed || weapon.turret_turn_rate <= 0.0;
                    let fire_angle = if is_fixed {
                        self.units.heading[idx]
                    } else {
                        self.units.turret_angle[idx]
                    };
                    let shots = if weapon.fire_mode == BarrelFireMode::Alternating {
                        1
                    } else {
                        weapon.burst_count
                    };
                    let cursor = self.units.barrel_cursor[idx];
                    self.fire_weapon_mount(
                        idx,
                        0,
                        weapon,
                        mount_world,
                        fire_angle,
                        tidx,
                        tpos,
                        cursor,
                        shots,
                        registry,
                    );
                    if idx < self.units.turret_recoil.len() {
                        if weapon.recoil_distance > 0.0 {
                            self.units.turret_recoil[idx] = weapon.recoil_distance;
                        }
                        if weapon.hull_kick > 0.0 {
                            self.units.hull_recoil[idx] = weapon.hull_kick;
                        }
                    }
                    let next_cursor = cursor.wrapping_add(shots);
                    self.units.barrel_cursor[idx] = next_cursor;

                    let seq_len = if !weapon.barrel_fire_order.is_empty() {
                        weapon.barrel_fire_order.len()
                    } else {
                        weapon.muzzle_points.len().max(1)
                    };
                    let use_stagger = weapon.fire_mode == BarrelFireMode::Alternating
                        && weapon.barrel_delay > 0.0
                        && seq_len > 1
                        && (next_cursor as usize) % seq_len != 0;
                    self.units.weapon_cd[idx] = if use_stagger {
                        weapon.barrel_delay * vet_cd_mult
                    } else {
                        weapon.cooldown * vet_cd_mult
                    };
                }
            } else if self.units.weapon_charge[idx] > 0.0 {
                self.units.weapon_charge[idx] = (self.units.weapon_charge[idx] - dt * 2.0).max(0.0);
            }

            // Update & fire independent EXTRA TURRETS (weapons 1..N, e.g. Battleship rear 406mm & AA deck gun!)
            let can_fire_extra = def.domain != MovementDomain::Air
                || self.units.altitude[idx] >= AIRBORNE_ALTITUDE_THRESHOLD * 0.6;
            if def.weapons.len() > 1 && self.units.build_completion[idx] >= 0.99 && can_fire_extra {
                let hull_fwd = angle_to_vec2(self.units.heading[idx]);
                let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
                let my_fac = self.units.faction[idx];
                let vet_rof = registry.rules.veterancy.fire_rate_bonus_per_rank;
                let buff_rof = self.units.buff_fire_rate_mult.get(idx).copied().unwrap_or(1.0);
                let p_eff = self
                    .faction_power_efficiency
                    .get(my_fac.0 as usize)
                    .copied()
                    .unwrap_or(1.0);
                let vet_cd_mult =
                    1.0 / ((1.0 + self.units.rank[idx] as f32 * vet_rof) * buff_rof * p_eff).max(0.2);
                let my_elev = self.map.elevation_tier_at_world(self.units.pos[idx]);
                let my_airborne = def.domain == MovementDomain::Air
                    && self.units.altitude[idx] >= AIRBORNE_ALTITUDE_THRESHOLD * 0.5;
                let high_range_mult = if my_elev.is_highland() && def.domain != MovementDomain::Air {
                    let mult = if my_elev == ElevationTier::Peak { 1.35 } else { 1.0 };
                    1.0 + registry.rules.combat.highland_range_bonus * mult
                } else {
                    1.0
                };

                for w_i in 1..def.weapons.len() {
                    let weapon = &def.weapons[w_i];
                    let extra_idx = w_i - 1;
                    if extra_idx >= self.units.extra_turrets[idx].len() {
                        break;
                    }
                    if self.units.extra_turrets[idx][extra_idx].cooldown > 0.0 {
                        self.units.extra_turrets[idx][extra_idx].cooldown =
                            (self.units.extra_turrets[idx][extra_idx].cooldown - dt).max(0.0);
                    }
                    if self.units.extra_turrets[idx][extra_idx].recoil > 0.0 {
                        self.units.extra_turrets[idx][extra_idx].recoil = (self.units.extra_turrets
                            [idx][extra_idx]
                            .recoil
                            - weapon.recoil_recover_speed.max(1.0) * dt)
                            .max(0.0);
                    }
                    let mount_world = self.units.pos[idx]
                        + hull_fwd * weapon.mount_offset[0]
                        + hull_right * weapon.mount_offset[1];
                    let eff_range = weapon.range * high_range_mult;
                    let range_sq = eff_range * eff_range;
                    let w_cat = weapon.effective_ammo_category();
                    let mut best: Option<(usize, Vec2, f32)> = None;
                    self.unit_grid.query_radius(mount_world, eff_range, |c_u32| {
                        let cidx = c_u32 as usize;
                        if cidx == idx || !self.units.alive[cidx] || !self.is_enemy(self.units.faction[cidx], my_fac) {
                            return;
                        }
                        let d2 = mount_world.distance_squared(self.units.pos[cidx]);
                        if d2 <= range_sq && best.map_or(true, |(_, _, bd)| d2 < bd) {
                            let cdef = registry.get(self.units.def_id[cidx]);
                            let clayer = self.units.effective_layer(cidx, cdef);
                            if can_weapon_hit(weapon, cdef, clayer) {
                                let c_air = clayer >= LayerId::LOW_AIR;
                                if self.map.has_line_of_fire(
                                    mount_world,
                                    my_airborne,
                                    self.units.pos[cidx],
                                    c_air,
                                    w_cat,
                                    weapon.ballistic_arc,
                                ) {
                                    best = Some((cidx, self.units.pos[cidx], d2));
                                }
                            }
                        }
                    });

                    if let Some((tidx, tpos, _)) = best {
                        let aim_pos = compute_lead_aim_point(
                            mount_world,
                            tpos,
                            self.units.vel[tidx],
                            weapon,
                            self.units.rank[idx],
                            &registry.rules,
                        );
                        let aim = (aim_pos - mount_world).to_angle();
                        let is_fixed = weapon.turret_fixed || weapon.turret_turn_rate <= 0.0;
                        let cur_ang = self.units.extra_turrets[idx][extra_idx].angle;
                        let new_ang = if is_fixed {
                            self.units.heading[idx]
                        } else {
                            rotate_towards(cur_ang, aim, weapon.turret_turn_rate * dt)
                        };
                        self.units.extra_turrets[idx][extra_idx].angle = new_ang;
                        let arc_tol = if is_fixed {
                            weapon.effective_firing_arc_rad()
                        } else {
                            weapon.effective_firing_arc_rad().min(0.35)
                        };
                        if angle_diff(new_ang, aim).abs() <= arc_tol
                            && self.units.extra_turrets[idx][extra_idx].cooldown <= 0.0
                        {
                            let mut ready = true;
                            if weapon.charge_time > 0.0 {
                                self.units.extra_turrets[idx][extra_idx].charge += dt;
                                if self.units.extra_turrets[idx][extra_idx].charge < weapon.charge_time {
                                    ready = false;
                                } else {
                                    self.units.extra_turrets[idx][extra_idx].charge = 0.0;
                                }
                            }
                            if ready {
                                let shots = if weapon.fire_mode == BarrelFireMode::Alternating {
                                    1
                                } else {
                                    weapon.burst_count
                                };
                                let cursor = self.units.extra_turrets[idx][extra_idx].barrel_cursor;
                                self.fire_weapon_mount(
                                    idx,
                                    w_i as u8,
                                    weapon,
                                    mount_world,
                                    new_ang,
                                    tidx,
                                    aim_pos,
                                    cursor,
                                    shots,
                                    registry,
                                );
                                if weapon.recoil_distance > 0.0 {
                                    self.units.extra_turrets[idx][extra_idx].recoil =
                                        weapon.recoil_distance;
                                }
                                if weapon.hull_kick > 0.0 && idx < self.units.hull_recoil.len() {
                                    self.units.hull_recoil[idx] =
                                        self.units.hull_recoil[idx].max(weapon.hull_kick);
                                }
                                let next_cursor = cursor.wrapping_add(shots);
                                self.units.extra_turrets[idx][extra_idx].barrel_cursor = next_cursor;
                                let seq_len = if !weapon.barrel_fire_order.is_empty() {
                                    weapon.barrel_fire_order.len()
                                } else {
                                    weapon.muzzle_points.len().max(1)
                                };
                                let use_stagger = weapon.fire_mode == BarrelFireMode::Alternating
                                    && weapon.barrel_delay > 0.0
                                    && seq_len > 1
                                    && (next_cursor as usize) % seq_len != 0;
                                self.units.extra_turrets[idx][extra_idx].cooldown = if use_stagger {
                                    weapon.barrel_delay * vet_cd_mult
                                } else {
                                    weapon.cooldown * vet_cd_mult
                                };
                            }
                        }
                    } else {
                        let cur_ang = self.units.extra_turrets[idx][extra_idx].angle;
                        self.units.extra_turrets[idx][extra_idx].angle =
                            rotate_towards(cur_ang, self.units.heading[idx], 2.0 * dt);
                        if self.units.extra_turrets[idx][extra_idx].charge > 0.0 {
                            self.units.extra_turrets[idx][extra_idx].charge =
                                (self.units.extra_turrets[idx][extra_idx].charge - dt * 2.0).max(0.0);
                        }
                    }
                }
            }
    }
}
