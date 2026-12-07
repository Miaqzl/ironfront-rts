use glam::Vec2;
use ironfront_core::{
    angle_diff, angle_to_vec2, rotate_towards, ElevationTier, FactionId, FlightState, LayerId,
    MovementDomain, MAX_FACTIONS,
};
use ironfront_data::{BarrelFireMode, DataRegistry, MovementVfxKind, WeaponDef};
use rayon::prelude::*;

use crate::events::VfxEvent;
use crate::nav::FlowRequest;

use super::{OrderKind, SimWorld, UnitDecision, AIRBORNE_ALTITUDE_THRESHOLD};
impl SimWorld {
    pub(super) fn compute_unit_decisions_parallel(&mut self, registry: &DataRegistry, dt: f32) {
        let count = self.units.len();
        self.decisions_scratch.resize(count, UnitDecision::default());

        let units = &self.units;
        let map = &self.map;
        let nav_occ = &self.nav_occ;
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
                    // Veterancy-scaled moving target prediction (Rank 0..3 proficiency from rules.toml!)
                    let aim_pos = compute_lead_aim_point(
                        my_pos,
                        tpos,
                        units.vel[tidx],
                        weapon,
                        units.rank[idx],
                        &registry.rules,
                    );
                    let aim_angle = (aim_pos - my_pos).to_angle();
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
                        fire_target = Some((tidx, aim_pos));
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
                        need_flow: None,
                    };
                    return;
                }

                let mut move_dir = Vec2::ZERO;
                let mut arrived = false;
                let mut patrol_flip = false;
                let mut unreachable = false;
                let mut need_flow: Option<FlowRequest> = None;
                let order = units.order[idx];
                let is_fixed_wing = def.domain == MovementDomain::Air && !def.vtol;
                let wants_airborne = if is_fixed_wing {
                    units.altitude[idx] > 1.0 || order != OrderKind::Idle || best_target.is_some()
                } else {
                    def.domain == MovementDomain::Air
                        && (order != OrderKind::Idle || best_target.is_some())
                };

                let mut pursuing_enemy = false;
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
                                pursuing_enemy = true;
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
                                pursuing_enemy = true;
                                Some(tpos)
                            } else {
                                None
                            }
                        } else {
                            // Locked target died or is invalid/unhittable -> cleanly revert to Idle!
                            arrived = true;
                            None
                        }
                    }
                    OrderKind::Idle => None,
                };

                let ct = map.world_to_tile(my_pos);
                let in_building_tile = nav_occ.is_building_blocked(ct.0, ct.1);

                if let Some(goal) = goal_opt {
                    let to_goal = goal - my_pos;
                    let dist = to_goal.length();
                    let can_arrive = (order == OrderKind::Move
                        || (order == OrderKind::AttackMove && !pursuing_enemy))
                        && !is_fixed_wing;
                    if order == OrderKind::Patrol && !pursuing_enemy && dist < def.radius + 20.0 {
                        patrol_flip = true;
                    } else if can_arrive && dist < def.radius + 14.0 {
                        arrived = true;
                    } else if is_fixed_wing && dist < 85.0 && order == OrderKind::Move {
                        let radial = if dist > 1.0 { to_goal / dist } else { Vec2::X };
                        let tangent = Vec2::new(-radial.y, radial.x);
                        move_dir = (tangent + radial * 0.25).normalize();
                    } else if dist > 1.0 {
                        if def.domain == MovementDomain::Air {
                            move_dir = to_goal / dist;
                        } else {
                            let flow_anchor = if !pursuing_enemy
                                && matches!(order, OrderKind::Move | OrderKind::AttackMove)
                                && dist > 96.0
                                && idx < units.move_flow_goal.len()
                            {
                                units.move_flow_goal[idx]
                            } else {
                                goal
                            };
                            let gt = map.world_to_tile(flow_anchor);
                            let flow_fresh = flow_fields.is_fresh(def.domain, gt, nav_occ.version);

                            // Short-range unobstructed direct march: skip flowfield entirely (fast & crisp!).
                            // When a fresh flowfield ALREADY exists at long range (>120px), sample it in O(1) directly!
                            let direct_los = !in_building_tile
                                && (dist <= 115.0 || (!flow_fresh && dist <= 280.0))
                                && nav_occ.has_clear_los(map, def.domain, my_pos, goal, def.radius);

                            if direct_los {
                                move_dir = to_goal / dist;
                            } else {
                                if !flow_fresh && (!pursuing_enemy || dist > 200.0) {
                                    need_flow = Some(FlowRequest {
                                        domain: def.domain,
                                        goal_x: gt.0 as u16,
                                        goal_y: gt.1 as u16,
                                    });
                                }
                                if flow_fields.is_unreachable(nav_occ, def.domain, gt, ct) {
                                    unreachable = true;
                                } else {
                                    let sampled = flow_fields.sample_smooth(def.domain, gt, my_pos);
                                    let mut dir = match sampled {
                                        Some(v) if v.length_squared() > 0.01 => v,
                                        _ => to_goal / dist,
                                    };
                                    // Local obstacle avoidance fallback (terrain + dynamic buildings!)
                                    let probe = def.radius + 18.0;
                                    if !nav_occ.is_world_passable_radius(
                                        map,
                                        def.domain,
                                        my_pos + dir * probe,
                                        def.radius,
                                        in_building_tile,
                                    ) {
                                        let base_a = dir.to_angle();
                                        for offset in
                                            [0.55f32, -0.55, 1.1, -1.1, 1.65, -1.65, 2.2, -2.2]
                                        {
                                            let cand = angle_to_vec2(base_a + offset);
                                            if nav_occ.is_world_passable_radius(
                                                map,
                                                def.domain,
                                                my_pos + cand * probe,
                                                def.radius,
                                                in_building_tile,
                                            ) {
                                                dir = cand;
                                                break;
                                            }
                                        }
                                    }
                                    move_dir = dir;
                                }
                            }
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

                // Mass-weighted Boids separation + Flock Arrival (prevents destination clumping jitter!)
                let my_mass = def.effective_mass();
                let sep_radius = def.radius * 2.25;
                let mut sep_force = Vec2::ZERO;
                let mut neighbors = 0u32;
                let mut idle_ally_blocking_goal = false;
                let goal_for_flock = if !arrived
                    && !pursuing_enemy
                    && !is_fixed_wing
                    && matches!(order, OrderKind::Move | OrderKind::AttackMove)
                {
                    let g = units.move_target[idx];
                    let d = my_pos.distance(g);
                    if d < def.radius * 4.5 + 48.0 {
                        Some((g, d))
                    } else {
                        None
                    }
                } else {
                    None
                };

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
                        if let Some((g, my_d)) = goal_for_flock {
                            if units.faction[oidx] == my_faction
                                && !odef.is_building
                                && units.order[oidx] == OrderKind::Idle
                                && units.pos[oidx].distance(g) < my_d
                            {
                                idle_ally_blocking_goal = true;
                            }
                        }
                    } else if d2 < 0.0001 {
                        sep_force += Vec2::new((idx as f32).sin(), (idx as f32).cos()) * 0.5 * mass_weight;
                        neighbors += 1;
                    }
                });

                if idle_ally_blocking_goal {
                    arrived = true;
                    move_dir = Vec2::ZERO;
                }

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
                    need_flow,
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

            // Silky-smooth velocity acceleration/deceleration, radius-aware collision & stuck recovery!
            if !def.is_building {
                let mut target_vel = dec.desired_vel;
                let marching = matches!(
                    self.units.order[idx],
                    OrderKind::Move | OrderKind::AttackMove | OrderKind::Patrol
                ) && def.domain != MovementDomain::Air
                    && dec.fire_target.is_none()
                    && target_vel.length_squared() > 16.0;

                // Stuck detection & automatic unstick / crowded-destination settle!
                if idx < self.units.stuck_timer.len() {
                    if marching {
                        let cur_pos = self.units.pos[idx];
                        if cur_pos.distance_squared(self.units.stuck_anchor[idx]) > 14.0 * 14.0 {
                            self.units.stuck_timer[idx] = 0.0;
                            self.units.stuck_anchor[idx] = cur_pos;
                        } else {
                            self.units.stuck_timer[idx] += dt;
                            let st = self.units.stuck_timer[idx];
                            if st >= 1.5
                                && self.units.order[idx] != OrderKind::Patrol
                                && cur_pos.distance(self.units.move_target[idx])
                                    < def.radius * 5.0 + 72.0
                            {
                                // Crowded near destination: settle cleanly into Idle instead of jittering!
                                self.units.order[idx] = OrderKind::Idle;
                                self.units.stuck_timer[idx] = 0.0;
                                target_vel = Vec2::ZERO;
                            } else if st >= 1.8 {
                                // Side-step perpendicular nudge to break corner/bridge deadlocks!
                                let sign = if (idx & 1) == 0 { 1.0 } else { -1.0 };
                                let side = angle_to_vec2(target_vel.to_angle() + sign * 1.25);
                                target_vel = side * target_vel.length().max(def.speed * 0.65);
                                if st >= 3.2 {
                                    self.units.stuck_timer[idx] = 0.8;
                                    self.units.stuck_anchor[idx] = cur_pos;
                                }
                            }
                        }
                    } else {
                        self.units.stuck_timer[idx] = 0.0;
                        self.units.stuck_anchor[idx] = self.units.pos[idx];
                    }
                }

                let smooth_v = self.units.vel[idx]
                    .lerp(target_vel, (def.acceleration * dt).min(1.0));
                if smooth_v.length_squared() > 0.04 {
                    let prev = self.units.pos[idx];
                    let prev_tile = self.map.world_to_tile(prev);
                    let in_bldg = self.nav_occ.is_building_blocked(prev_tile.0, prev_tile.1);
                    let next_pos = Vec2::new(
                        (prev.x + smooth_v.x * dt).clamp(16.0, ww),
                        (prev.y + smooth_v.y * dt).clamp(16.0, wh),
                    );
                    if self.nav_occ.is_world_passable_radius(
                        &self.map,
                        def.domain,
                        next_pos,
                        def.radius,
                        in_bldg,
                    ) {
                        self.units.pos[idx] = next_pos;
                        self.units.vel[idx] = smooth_v;
                    } else {
                        let try_x = Vec2::new(next_pos.x, prev.y);
                        let try_y = Vec2::new(prev.x, next_pos.y);
                        if self.nav_occ.is_world_passable_radius(
                            &self.map,
                            def.domain,
                            try_x,
                            def.radius,
                            in_bldg,
                        ) {
                            self.units.pos[idx] = try_x;
                            self.units.vel[idx] = Vec2::new(smooth_v.x, 0.0);
                        } else if self.nav_occ.is_world_passable_radius(
                            &self.map,
                            def.domain,
                            try_y,
                            def.radius,
                            in_bldg,
                        ) {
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
                let on_high = self.map.terrain_at_world(self.units.pos[idx]).elevation_tier()
                    == ElevationTier::Upper;
                let high_range_mult = if on_high && def.domain != MovementDomain::Air {
                    1.0 + registry.rules.combat.highland_range_bonus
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
                                best = Some((cidx, self.units.pos[cidx], d2));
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
}

#[inline]
fn compute_lead_aim_point(
    shooter_pos: Vec2,
    target_pos: Vec2,
    target_vel: Vec2,
    weapon: &WeaponDef,
    rank: u8,
    rules: &ironfront_data::GameRules,
) -> Vec2 {
    if !weapon.effective_ammo_category().uses_target_leading()
        || weapon.hitscan
        || target_vel.length_squared() < 4.0
    {
        return target_pos;
    }
    let lead_factor = rules
        .veterancy
        .lead_accuracy_by_rank
        .get(rank.min(3) as usize)
        .copied()
        .unwrap_or(0.25)
        .clamp(0.0, 1.0);
    if lead_factor <= 0.001 {
        return target_pos;
    }
    let speed = weapon.projectile_speed.max(60.0);
    let t1 = (shooter_pos.distance(target_pos) / speed).clamp(0.0, 2.2);
    let p1 = target_pos + target_vel * (t1 * lead_factor);
    let t2 = (shooter_pos.distance(p1) / speed).clamp(0.0, 2.2);
    target_pos + target_vel * (t2 * lead_factor)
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

