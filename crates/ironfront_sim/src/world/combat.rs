use glam::Vec2;
use ironfront_core::{
    angle_diff, angle_to_vec2, rotate_towards, ElevationTier, FactionId, FlightState, LayerId,
    MovementDomain, UnitId, MAX_FACTIONS,
};
use ironfront_data::{BarrelFireMode, DataRegistry, MovementVfxKind, ProjectileKind, WeaponDef};
use rayon::prelude::*;

use crate::events::{NamedEffectSlot, VfxEvent};

use super::{
    OrderKind, Projectile, SimWorld, UnitDecision, AIRBORNE_ALTITUDE_THRESHOLD,
};

impl SimWorld {
    pub(super) fn compute_unit_decisions_parallel(&mut self, registry: &DataRegistry, dt: f32) {
        let count = self.units.len();
        self.decisions_scratch.resize(count, UnitDecision::default());

        let units = &self.units;
        let map = &self.map;
        let grid = &self.unit_grid;
        let flow_fields = &self.flow_fields;
        let teams = self.faction_teams;
        let is_enemy_fac = |a: FactionId, b: FactionId| -> bool {
            let ai = a.0 as usize;
            let bi = b.0 as usize;
            if a == b {
                false
            } else if ai < MAX_FACTIONS && bi < MAX_FACTIONS {
                teams[ai] != teams[bi]
            } else {
                true
            }
        };

        self.decisions_scratch
            .par_iter_mut()
            .enumerate()
            .for_each(|(idx, dec)| {
                if !units.alive[idx] {
                    return;
                }
                let def = registry.get(units.def_id[idx]);
                let completed = units.build_completion[idx] >= 0.99;
                let my_pos = units.pos[idx];
                let my_faction = units.faction[idx];
                let my_heading = units.heading[idx];
                let my_turret = units.turret_angle[idx];

                let on_highland =
                    map.terrain_at_world(my_pos).elevation_tier() == ElevationTier::Upper;
                let range_bonus = if on_highland && def.domain != MovementDomain::Air {
                    1.0 + registry.rules.combat.highland_range_bonus
                } else {
                    1.0
                };

                // 1. Target acquisition (only if completed & armed)
                let mut best_target: Option<(usize, Vec2, f32)> = None;
                if completed {
                    if let Some(weapon) = def.weapons.first() {
                        let eff_range = weapon.range * range_bonus;
                        let scan_range = eff_range.max(def.sight_range * 0.85);
                        let scan_range_sq = scan_range * scan_range;

                        if let Some(tidx) = units.resolve(units.attack_target[idx]) {
                            let tdef = registry.get(units.def_id[tidx]);
                            let tlayer = units.effective_layer(tidx, tdef);
                            if is_enemy_fac(units.faction[tidx], my_faction)
                                && can_weapon_hit(weapon, tdef, tlayer)
                            {
                                let d2 = my_pos.distance_squared(units.pos[tidx]);
                                if d2 <= scan_range_sq * 1.4 {
                                    best_target = Some((tidx, units.pos[tidx], d2));
                                }
                            }
                        }

                        if best_target.is_none() {
                            let mut best_d2 = scan_range_sq;
                            let mut found_idx = usize::MAX;
                            grid.query_radius(my_pos, scan_range, |cand_u32| {
                                let cidx = cand_u32 as usize;
                                if cidx == idx || !is_enemy_fac(units.faction[cidx], my_faction) {
                                    return;
                                }
                                let d2 = my_pos.distance_squared(units.pos[cidx]);
                                if d2 < best_d2 {
                                    let cdef = registry.get(units.def_id[cidx]);
                                    let clayer = units.effective_layer(cidx, cdef);
                                    if can_weapon_hit(weapon, cdef, clayer) {
                                        best_d2 = d2;
                                        found_idx = cidx;
                                    }
                                }
                            });
                            if found_idx != usize::MAX {
                                best_target = Some((found_idx, units.pos[found_idx], best_d2));
                            }
                        }
                    }
                }

                // 2. Turret aiming & firing readiness
                let mut desired_turret = my_turret;
                let mut fire_target = None;
                let can_fire_now = completed
                    && (def.domain != MovementDomain::Air
                        || units.altitude[idx] >= AIRBORNE_ALTITUDE_THRESHOLD * 0.6);

                if let (Some(weapon), Some((tidx, tpos, d2))) = (def.weapons.first(), best_target) {
                    let eff_range = weapon.range * range_bonus;
                    let aim_angle = (tpos - my_pos).to_angle();
                    let is_fixed = weapon.turret_fixed || weapon.turret_turn_rate <= 0.0;
                    if !is_fixed {
                        desired_turret =
                            rotate_towards(my_turret, aim_angle, weapon.turret_turn_rate * dt);
                    } else {
                        desired_turret = my_heading;
                    }
                    let in_range = d2 <= eff_range * eff_range;
                    let arc_tol = if is_fixed {
                        weapon.effective_firing_arc_rad()
                    } else {
                        weapon.effective_firing_arc_rad().min(0.35)
                    };
                    let aligned = angle_diff(desired_turret, aim_angle).abs() <= arc_tol;
                    if can_fire_now && in_range && aligned && units.weapon_cd[idx] <= 0.0 {
                        fire_target = Some((tidx, tpos));
                    }
                } else if !def.is_building {
                    desired_turret = rotate_towards(my_turret, my_heading, 2.5 * dt);
                }

                // 3. Movement, Patrol, HoldPosition & Flight State
                if def.is_building || def.speed <= 0.0 {
                    *dec = UnitDecision {
                        desired_vel: Vec2::ZERO,
                        desired_heading: my_heading,
                        desired_turret,
                        fire_target,
                        arrived: false,
                        patrol_flip: false,
                        unreachable: false,
                        wants_airborne: false,
                    };
                    return;
                }

                let mut move_dir = Vec2::ZERO;
                let mut arrived = false;
                let mut patrol_flip = false;
                let mut unreachable = false;
                let order = units.order[idx];
                let is_fixed_wing = def.domain == MovementDomain::Air && !def.vtol;
                let wants_airborne = if is_fixed_wing {
                    units.altitude[idx] > 1.0 || order != OrderKind::Idle || best_target.is_some()
                } else {
                    def.domain == MovementDomain::Air
                        && (order != OrderKind::Idle || best_target.is_some())
                };

                let goal_opt = match order {
                    OrderKind::HoldPosition => None,
                    OrderKind::Move => Some(units.move_target[idx]),
                    OrderKind::AttackMove | OrderKind::Patrol => {
                        if let Some((_, tpos, d2)) = best_target {
                            let w_range = def.weapons.first().map_or(150.0, |w| w.range);
                            // Attack-Move / March leash: engage enemies along route, return to route if target pulls too far
                            let route_dist = my_pos.distance(units.move_target[idx]);
                            let enemy_dist_to_route = tpos.distance(units.move_target[idx]);
                            let too_far_off_route = order == OrderKind::AttackMove
                                && enemy_dist_to_route > route_dist + w_range * 1.45
                                && d2 > (w_range * 1.15).powi(2);
                            if too_far_off_route {
                                Some(units.move_target[idx])
                            } else if d2 <= (w_range * 0.88).powi(2) {
                                if def.domain == MovementDomain::Air {
                                    let tangent = (tpos - my_pos).perp().normalize_or_zero();
                                    Some(my_pos + tangent * 80.0)
                                } else {
                                    None
                                }
                            } else {
                                Some(tpos)
                            }
                        } else {
                            Some(units.move_target[idx])
                        }
                    }
                    OrderKind::AttackTarget => {
                        if let Some((_, tpos, d2)) = best_target {
                            let w_range = def.weapons.first().map_or(150.0, |w| w.range);
                            if d2 > (w_range * 0.85).powi(2) {
                                Some(tpos)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    OrderKind::Idle => None,
                };

                if let Some(goal) = goal_opt {
                    let to_goal = goal - my_pos;
                    let dist = to_goal.length();
                    if order == OrderKind::Patrol && dist < def.radius + 20.0 {
                        patrol_flip = true;
                    } else if dist < def.radius + 14.0 && order == OrderKind::Move && !is_fixed_wing
                    {
                        arrived = true;
                    } else if is_fixed_wing && dist < 85.0 && order == OrderKind::Move {
                        let radial = if dist > 1.0 { to_goal / dist } else { Vec2::X };
                        let tangent = Vec2::new(-radial.y, radial.x);
                        move_dir = (tangent + radial * 0.25).normalize();
                    } else if dist > 1.0 {
                        let gt = map.world_to_tile(goal);
                        let ct = map.world_to_tile(my_pos);
                        // If BFS flow field proves NO connected path exists (e.g. across ocean/cliffs), cancel!
                        if def.domain != MovementDomain::Air
                            && flow_fields.is_unreachable(def.domain, gt, ct)
                        {
                            unreachable = true;
                        } else {
                            let sampled = if def.domain != MovementDomain::Air && dist > 40.0 {
                                flow_fields.sample(def.domain, gt, ct)
                            } else {
                                None
                            };
                            let mut dir = match sampled {
                                Some(v) if v.length_squared() > 0.01 => v,
                                _ => to_goal / dist,
                            };
                            // Local obstacle avoidance fallback if immediate step ahead is blocked by water/cliff
                            if def.domain != MovementDomain::Air
                                && !map.is_passable_world(my_pos + dir * (def.radius + 20.0), def.domain)
                            {
                                let base_a = dir.to_angle();
                                for offset in [0.65f32, -0.65, 1.25, -1.25, 1.8, -1.8] {
                                    let cand = angle_to_vec2(base_a + offset);
                                    if map.is_passable_world(my_pos + cand * (def.radius + 20.0), def.domain) {
                                        dir = cand;
                                        break;
                                    }
                                }
                            }
                            move_dir = dir;
                        }
                    }
                } else if is_fixed_wing && units.altitude[idx] > 1.0 {
                    let anchor = units.move_target[idx];
                    let to_anchor = anchor - my_pos;
                    let d = to_anchor.length();
                    let radial = if d > 1.0 { to_anchor / d } else { Vec2::X };
                    let tangent = Vec2::new(-radial.y, radial.x);
                    let pull = ((d - 90.0) / 90.0).clamp(-0.6, 0.8);
                    move_dir = (tangent + radial * pull).normalize_or_zero();
                }

                // Mass-weighted Boids separation (infantry can NEVER push heavy tanks/mechs!)
                let my_mass = def.effective_mass();
                let sep_radius = def.radius * 2.25;
                let mut sep_force = Vec2::ZERO;
                let mut neighbors = 0u32;
                grid.query_radius(my_pos, sep_radius, |other_u32| {
                    let oidx = other_u32 as usize;
                    if oidx == idx || neighbors >= 10 {
                        return;
                    }
                    let odef = registry.get(units.def_id[oidx]);
                    if (def.domain == MovementDomain::Air) != (odef.domain == MovementDomain::Air) {
                        return;
                    }
                    let delta = my_pos - units.pos[oidx];
                    let d2 = delta.length_squared();
                    let min_sep = def.radius + odef.radius;
                    let o_mass = odef.effective_mass();
                    let mass_weight = (o_mass / (my_mass + o_mass)) * 2.0;
                    if d2 < min_sep * min_sep && d2 > 0.0001 {
                        let d = d2.sqrt();
                        sep_force += (delta / d) * ((min_sep - d) / min_sep) * mass_weight;
                        neighbors += 1;
                    } else if d2 < 0.0001 {
                        sep_force += Vec2::new((idx as f32).sin(), (idx as f32).cos()) * 0.5 * mass_weight;
                        neighbors += 1;
                    }
                });

                let combined = if order == OrderKind::HoldPosition {
                    Vec2::ZERO
                } else {
                    move_dir + sep_force * 1.45
                };
                let terrain_mult = map.terrain_at_world(my_pos).speed_multiplier(def.domain);
                let takeoff_speed_scale = if def.domain == MovementDomain::Air {
                    let frac = (units.altitude[idx] / def.effective_cruise_altitude().max(1.0))
                        .clamp(0.0, 1.0);
                    0.25 + 0.75 * frac
                } else {
                    1.0
                };

                let desired_vel = if combined.length_squared() > 0.001
                    && (def.domain != MovementDomain::Air
                        || units.altitude[idx] > 1.5
                        || wants_airborne)
                {
                    let speed_scale = if move_dir.length_squared() > 0.01 {
                        1.0
                    } else {
                        0.45
                    };
                    let buff_spd = units.buff_speed_mult.get(idx).copied().unwrap_or(1.0);
                    combined.normalize()
                        * (def.speed * terrain_mult * speed_scale * takeoff_speed_scale * buff_spd)
                } else {
                    Vec2::ZERO
                };

                let desired_heading = if desired_vel.length_squared() > 16.0 {
                    rotate_towards(my_heading, desired_vel.to_angle(), def.turn_rate * dt)
                } else if let (Some(weapon), Some((_, tpos, _))) =
                    (def.weapons.first(), best_target)
                {
                    // Fixed-hull weapons rotate the entire unit hull to aim at the target!
                    if weapon.turret_fixed || weapon.turret_turn_rate <= 0.0 {
                        rotate_towards(my_heading, (tpos - my_pos).to_angle(), def.turn_rate * dt)
                    } else {
                        my_heading
                    }
                } else {
                    my_heading
                };

                *dec = UnitDecision {
                    desired_vel,
                    desired_heading,
                    desired_turret,
                    fire_target,
                    arrived,
                    patrol_flip,
                    unreachable,
                    wants_airborne,
                };
            });
    }

    pub(super) fn apply_unit_decisions(&mut self, registry: &DataRegistry, dt: f32) {
        let ww = self.map.world_width() - 16.0;
        let wh = self.map.world_height() - 16.0;

        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let dec = self.decisions_scratch[idx];
            let def = registry.get(self.units.def_id[idx]);

            self.units.heading[idx] = dec.desired_heading;
            self.units.turret_angle[idx] = dec.desired_turret;
            // Smooth spring recovery for cannon recoil & hull kickback
            if idx < self.units.turret_recoil.len() {
                let rec_spd = def
                    .weapons
                    .first()
                    .map_or(14.0, |w| w.recoil_recover_speed.max(1.0));
                if self.units.turret_recoil[idx] > 0.0 {
                    self.units.turret_recoil[idx] =
                        (self.units.turret_recoil[idx] - rec_spd * dt).max(0.0);
                }
                if self.units.hull_recoil[idx] > 0.0 {
                    self.units.hull_recoil[idx] =
                        (self.units.hull_recoil[idx] - rec_spd * 0.75 * dt).max(0.0);
                }
            }
            if dec.unreachable {
                if self.units.order[idx] == OrderKind::Patrol {
                    let cur = self.units.patrol_cursor[idx];
                    if cur < self.units.patrol_waypoints[idx].len() {
                        self.units.patrol_waypoints[idx].remove(cur);
                    }
                    if self.units.patrol_waypoints[idx].len() < 2 {
                        self.units.patrol_waypoints[idx].clear();
                        self.units.order[idx] = OrderKind::Idle;
                    } else {
                        let next = cur % self.units.patrol_waypoints[idx].len();
                        self.units.patrol_cursor[idx] = next;
                        self.units.move_target[idx] = self.units.patrol_waypoints[idx][next];
                    }
                } else {
                    // Truly unreachable destination -> cleanly cancel Move / AttackMove order!
                    self.units.order[idx] = OrderKind::Idle;
                }
            } else if dec.arrived {
                self.units.order[idx] = OrderKind::Idle;
            } else if dec.patrol_flip {
                let wps = &self.units.patrol_waypoints[idx];
                if !wps.is_empty() {
                    let next = (self.units.patrol_cursor[idx] + 1) % wps.len();
                    self.units.patrol_cursor[idx] = next;
                    self.units.move_target[idx] = wps[next];
                }
            }

            if def.domain == MovementDomain::Air {
                let target_alt = if dec.wants_airborne {
                    def.effective_cruise_altitude()
                } else {
                    0.0
                };
                let cur_alt = self.units.altitude[idx];
                if cur_alt < target_alt {
                    let next_alt = (cur_alt + def.climb_rate * dt).min(target_alt);
                    self.units.altitude[idx] = next_alt;
                    self.units.flight_state[idx] = if next_alt >= target_alt - 0.5 {
                        FlightState::Airborne
                    } else {
                        FlightState::TakingOff
                    };
                } else if cur_alt > target_alt {
                    let next_alt = (cur_alt - def.climb_rate * 0.75 * dt).max(0.0);
                    self.units.altitude[idx] = next_alt;
                    self.units.flight_state[idx] = if next_alt <= 0.2 {
                        FlightState::Grounded
                    } else {
                        FlightState::Landing
                    };
                }
            }

            // Silky-smooth velocity acceleration/deceleration & heading interpolation!
            if !def.is_building {
                let smooth_v = self.units.vel[idx]
                    .lerp(dec.desired_vel, (def.acceleration * dt).min(1.0));
                if smooth_v.length_squared() > 0.04 {
                    let prev = self.units.pos[idx];
                    let next_pos = Vec2::new(
                        (prev.x + smooth_v.x * dt).clamp(16.0, ww),
                        (prev.y + smooth_v.y * dt).clamp(16.0, wh),
                    );
                    if self.map.is_passable_world(next_pos, def.domain) {
                        self.units.pos[idx] = next_pos;
                        self.units.vel[idx] = smooth_v;
                    } else {
                        let try_x = Vec2::new(next_pos.x, prev.y);
                        let try_y = Vec2::new(prev.x, next_pos.y);
                        if self.map.is_passable_world(try_x, def.domain) {
                            self.units.pos[idx] = try_x;
                            self.units.vel[idx] = Vec2::new(smooth_v.x, 0.0);
                        } else if self.map.is_passable_world(try_y, def.domain) {
                            self.units.pos[idx] = try_y;
                            self.units.vel[idx] = Vec2::new(0.0, smooth_v.y);
                        } else {
                            self.units.vel[idx] = Vec2::ZERO;
                        }
                    }

                    let moved = self.units.pos[idx].distance(prev);
                    self.units.anim_phase[idx] += moved * 0.18;

                    if def.vfx_kind != MovementVfxKind::None
                        && (def.domain != MovementDomain::Air || self.units.altitude[idx] > 2.0)
                    {
                        self.units.vfx_timer[idx] -= dt;
                        if self.units.vfx_timer[idx] <= 0.0 {
                            let load_scale = if self.units.alive_count > 3000 { 2.5 } else { 1.0 };
                            let base_interval = match def.vfx_kind {
                                MovementVfxKind::InfantryFootsteps => 0.24,
                                MovementVfxKind::WheeledTracks | MovementVfxKind::TankTreads => 0.14,
                                MovementVfxKind::MechStomp => 0.34,
                                MovementVfxKind::NavalLightWake | MovementVfxKind::NavalHeavyWake => 0.10,
                                MovementVfxKind::SubmarineBubbles => 0.18,
                                MovementVfxKind::JetContrail => 0.08,
                                MovementVfxKind::RotorWash | MovementVfxKind::HoverGlow => 0.14,
                                MovementVfxKind::None => 1.0,
                            };
                            self.units.vfx_timer[idx] = base_interval * load_scale;
                            if self.vfx_events.len() < 4096 {
                                let terrain = self.map.terrain_at_world(self.units.pos[idx]);
                                self.vfx_events.push(VfxEvent::MovementTrail {
                                    pos: self.units.pos[idx],
                                    heading: self.units.heading[idx],
                                    vfx_kind: def.vfx_kind,
                                    terrain,
                                    size: def.visual_size,
                                });
                            }
                        }
                    }
                } else {
                    self.units.vel[idx] = Vec2::ZERO;
                }
            }

            // Fire primary weapon (supports charge_time, custom barrel_fire_order, barrel_delay, buffs & power efficiency!)
            if let (Some(weapon), Some((tidx, tpos))) = (def.weapons.first(), dec.fire_target) {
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
                    self.fire_weapon_mount(idx, 0, weapon, mount_world, fire_angle, tidx, tpos, cursor, shots);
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
            if def.weapons.len() > 1 && self.units.build_completion[idx] >= 0.99 {
                let hull_fwd = angle_to_vec2(self.units.heading[idx]);
                let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
                let my_fac = self.units.faction[idx];
                let vet_cd_mult = 1.0 / (1.0 + self.units.rank[idx] as f32 * 0.12);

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
                    let range_sq = weapon.range * weapon.range;
                    let mut best: Option<(usize, Vec2, f32)> = None;
                    self.unit_grid.query_radius(mount_world, weapon.range, |c_u32| {
                        let cidx = c_u32 as usize;
                        if cidx == idx || !self.units.alive[cidx] || !self.is_enemy(self.units.faction[cidx], my_fac) {
                            return;
                        }
                        let d2 = mount_world.distance_squared(self.units.pos[cidx]);
                        if d2 <= range_sq && best.map_or(true, |(_, _, bd)| d2 < bd) {
                            let cdef = registry.get(self.units.def_id[cidx]);
                            let clayer = self.units.effective_layer(cidx, cdef);
                            if can_weapon_hit(weapon, cdef, clayer) {
                                best = Some((cidx, self.units.pos[cidx], d2));
                            }
                        }
                    });

                    if let Some((tidx, tpos, _)) = best {
                        let aim = (tpos - mount_world).to_angle();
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
                                    tpos,
                                    cursor,
                                    shots,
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

    #[allow(clippy::too_many_arguments)]
    fn fire_weapon_mount(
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
                let p = &self.projectiles[pidx];
                if p.alive
                    && p.interceptable
                    && self.is_enemy(p.faction, my_faction)
                    && my_pos.distance_squared(p.pos) <= range_sq
                {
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

            let mut hit_unit: Option<usize> = None;
            if let Some(tidx) = self.units.resolve(p.target_unit) {
                let tr = registry.get(self.units.def_id[tidx]).radius + 6.0;
                if p.pos.distance_squared(self.units.pos[tidx]) <= tr * tr {
                    hit_unit = Some(tidx);
                }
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
                    if self.units.alive[i] && self.is_enemy(self.units.faction[i], src_faction) {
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
                        .min(self.units.effective_max_hp(kidx, kdef));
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
fn can_weapon_hit(weapon: &WeaponDef, target: &ironfront_data::UnitDef, target_layer: LayerId) -> bool {
    if let Some(min_l) = weapon.min_target_layer {
        if target_layer.0 < min_l {
            return false;
        }
    }
    if let Some(max_l) = weapon.max_target_layer {
        if target_layer.0 > max_l {
            return false;
        }
    }
    if target_layer <= LayerId::SUBMERGED {
        return weapon.can_hit_submerged;
    }
    if target_layer >= LayerId::LOW_AIR {
        return weapon.can_hit_air;
    }
    match target.domain {
        MovementDomain::Land
        | MovementDomain::Amphibious
        | MovementDomain::Building
        | MovementDomain::Air => weapon.can_hit_land,
        MovementDomain::Sea => weapon.can_hit_sea,
    }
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
