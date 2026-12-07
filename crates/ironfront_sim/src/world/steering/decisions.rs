use glam::Vec2;
use ironfront_core::{
    angle_diff, angle_to_vec2, rotate_towards, ElevationTier, FactionId, LayerId, MovementDomain,
    MAX_FACTIONS,
};
use ironfront_data::DataRegistry;
use rayon::prelude::*;

use crate::nav::FlowRequest;

use super::super::{OrderKind, SimWorld, UnitDecision, AIRBORNE_ALTITUDE_THRESHOLD};
use super::{can_weapon_hit, compute_lead_aim_point};

impl SimWorld {
    pub(in crate::world) fn compute_unit_decisions_parallel(&mut self, registry: &DataRegistry, dt: f32) {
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

                let my_elev = map.elevation_tier_at_world(my_pos);
                let my_airborne = def.domain == MovementDomain::Air
                    && units.altitude[idx] >= AIRBORNE_ALTITUDE_THRESHOLD * 0.5;
                let range_bonus = if my_elev.is_highland() && def.domain != MovementDomain::Air {
                    let mult = if my_elev == ElevationTier::Peak { 1.35 } else { 1.0 };
                    1.0 + registry.rules.combat.highland_range_bonus * mult
                } else {
                    1.0
                };

                // 1. Target acquisition (only if completed & armed, respecting 3D cliff Line-of-Fire!)
                let mut best_target: Option<(usize, Vec2, f32)> = None;
                let mut best_target_has_lof = true;
                if completed {
                    if let Some(weapon) = def.weapons.first() {
                        let eff_range = weapon.range * range_bonus;
                        let scan_range = eff_range.max(def.sight_range * 0.85);
                        let scan_range_sq = scan_range * scan_range;
                        let w_cat = weapon.effective_ammo_category();

                        if let Some(tidx) = units.resolve(units.attack_target[idx]) {
                            let tdef = registry.get(units.def_id[tidx]);
                            let tlayer = units.effective_layer(tidx, tdef);
                            if is_enemy_fac(units.faction[tidx], my_faction)
                                && can_weapon_hit(weapon, tdef, tlayer)
                            {
                                let d2 = my_pos.distance_squared(units.pos[tidx]);
                                if d2 <= scan_range_sq * 1.4 {
                                    let t_air = tlayer >= LayerId::LOW_AIR;
                                    best_target_has_lof = map.has_line_of_fire(
                                        my_pos,
                                        my_airborne,
                                        units.pos[tidx],
                                        t_air,
                                        w_cat,
                                        weapon.ballistic_arc,
                                    );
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
                                        let c_air = clayer >= LayerId::LOW_AIR;
                                        if map.has_line_of_fire(
                                            my_pos,
                                            my_airborne,
                                            units.pos[cidx],
                                            c_air,
                                            w_cat,
                                            weapon.ballistic_arc,
                                        ) {
                                            best_d2 = d2;
                                            found_idx = cidx;
                                        }
                                    }
                                }
                            });
                            if found_idx != usize::MAX {
                                best_target = Some((found_idx, units.pos[found_idx], best_d2));
                                best_target_has_lof = true;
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
                    if can_fire_now
                        && best_target_has_lof
                        && in_range
                        && aligned
                        && units.weapon_cd[idx] <= 0.0
                    {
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

                let ct = map.world_to_tile(my_pos);
                let in_building_tile = nav_occ.is_building_blocked(ct.0, ct.1);
                let my_z = units.effective_z(idx, def, map);

                let mut move_dir = Vec2::ZERO;
                let mut arrived = false;
                let mut patrol_flip = false;
                let mut unreachable = false;
                let mut need_flow: Option<FlowRequest> = None;
                let order = units.order[idx];
                let is_fixed_wing = def.domain == MovementDomain::Air && !def.vtol;

                // Safe-landing check for VTOL aircraft: NEVER land on top of buildings, water, cliffs, or other grounded units!
                let can_vtol_land_here = if def.domain == MovementDomain::Air && def.vtol {
                    let terr = map.terrain_at_tile(ct.0, ct.1);
                    let terrain_ok = terr.is_passable(MovementDomain::Land)
                        && !terr.is_water()
                        && terr != ironfront_core::TerrainType::Ramp
                        && !in_building_tile;
                    if !terrain_ok {
                        false
                    } else {
                        let mut pad_clear = true;
                        let check_r = def.radius + 48.0;
                        grid.query_radius(my_pos, check_r, |other_u32| {
                            let oidx = other_u32 as usize;
                            if !pad_clear || oidx == idx || !units.alive[oidx] {
                                return;
                            }
                            let odef = registry.get(units.def_id[oidx]);
                            let o_grounded =
                                odef.domain != MovementDomain::Air || units.altitude[oidx] < 8.0;
                            if !o_grounded {
                                return;
                            }
                            let min_d = def.radius + odef.radius + if odef.is_building { 8.0 } else { 3.0 };
                            if my_pos.distance_squared(units.pos[oidx]) < min_d * min_d {
                                pad_clear = false;
                            }
                        });
                        pad_clear
                    }
                } else {
                    false
                };

                let wants_airborne = if is_fixed_wing {
                    units.altitude[idx] > 1.0 || order != OrderKind::Idle || best_target.is_some()
                } else if def.domain == MovementDomain::Air {
                    // VTOL stays hovering gracefully if moving, fighting, or hovering over buildings/water/occupied ground!
                    order != OrderKind::Idle
                        || best_target.is_some()
                        || (units.altitude[idx] > 1.0 && !can_vtol_land_here)
                } else {
                    false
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
                                if flow_fields.is_unreachable(nav_occ, def.domain, gt, ct)
                                    && (dist < def.radius * 3.0 + 36.0
                                        || units.stuck_timer.get(idx).copied().unwrap_or(0.0) >= 2.4)
                                {
                                    unreachable = true;
                                } else {
                                    let sampled = flow_fields.sample_smooth(def.domain, gt, my_pos);
                                    let mut dir = match sampled {
                                        Some(v) if v.length_squared() > 0.01 => v,
                                        _ => to_goal / dist,
                                    };
                                    // Local obstacle avoidance fallback (terrain + dynamic buildings!)
                                    let probe = (def.radius + 12.0).min(26.0);
                                    if !nav_occ.is_world_passable_radius(
                                        map,
                                        def.domain,
                                        my_pos + dir * probe,
                                        def.radius,
                                        in_building_tile,
                                    ) {
                                        let base_a = dir.to_angle();
                                        for offset in
                                            [0.50f32, -0.50, 1.0, -1.0, 1.55, -1.55, 2.15, -2.15]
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

                // 4-Layer Altitude-Aware Mass-Weighted Boids separation + tight-zone Flock Arrival!
                // Units ONLY physically collide/separate within the same vertical elevation stratum (|dz| < 11.0):
                // - Airborne aircraft NEVER get blocked by grounded aircraft, ground units, or surface ships!
                // - Submerged submarines NEVER get blocked by surface ships!
                // - Query radius covers even the largest hulls & HQs (def.radius + 44.0) so small units NEVER clip inside!
                let my_mass = def.effective_mass();
                let sep_radius = def.radius + 44.0;
                let mut sep_force = Vec2::ZERO;
                let mut slide_force = Vec2::ZERO;
                let mut neighbors = 0u32;
                let mut idle_ally_blocking_goal = false;
                let goal_for_flock = if !arrived
                    && !pursuing_enemy
                    && def.domain != MovementDomain::Air
                    && matches!(order, OrderKind::Move | OrderKind::AttackMove)
                {
                    let g = units.move_target[idx];
                    let d = my_pos.distance(g);
                    // Only allow flock-settle when ALREADY right next to destination (never cancel mid-route!)
                    if d < def.radius * 2.2 + 16.0 {
                        Some((g, d))
                    } else {
                        None
                    }
                } else {
                    None
                };

                grid.query_radius(my_pos, sep_radius, |other_u32| {
                    let oidx = other_u32 as usize;
                    if oidx == idx || neighbors >= 12 {
                        return;
                    }
                    let odef = registry.get(units.def_id[oidx]);
                    // Strict vertical altitude layer isolation (Submerged / Surface / Highland / Low Air / High Air)
                    let other_z = units.effective_z(oidx, odef, map);
                    if (my_z - other_z).abs() >= 11.0 {
                        return;
                    }
                    let delta = my_pos - units.pos[oidx];
                    let d2 = delta.length_squared();
                    let min_sep = def.radius + odef.radius;
                    let o_mass = odef.effective_mass();
                    // Authentic physical mass ratio: light units yield strongly to heavy tanks/buildings,
                    // while heavy tanks feel almost zero recoil from infantry!
                    let mass_weight = (o_mass / (my_mass + o_mass)) * 2.0;
                    if d2 < min_sep * min_sep && d2 > 0.0001 {
                        let d = d2.sqrt();
                        let n = delta / d;
                        let overlap_frac = (min_sep - d) / min_sep;
                        sep_force += n * overlap_frac * mass_weight;
                        // Smooth tangential bypass when marching into a heavier or immobile obstacle
                        if move_dir.length_squared() > 0.01 && o_mass >= my_mass * 0.9 {
                            let tang_a = Vec2::new(-n.y, n.x);
                            let tang = if tang_a.dot(move_dir) >= 0.0 { tang_a } else { -tang_a };
                            slide_force += tang * (0.45 + overlap_frac * 0.85);
                        }
                        neighbors += 1;
                        if let Some((g, my_d)) = goal_for_flock {
                            if units.faction[oidx] == my_faction
                                && !odef.is_building
                                && units.order[oidx] == OrderKind::Idle
                                && units.pos[oidx].distance(g) < odef.radius + 14.0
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

                let terrain_mult = map.terrain_at_world(my_pos).speed_multiplier(def.domain);
                let takeoff_speed_scale = if def.domain == MovementDomain::Air {
                    let frac = (units.altitude[idx] / def.effective_cruise_altitude().max(1.0))
                        .clamp(0.0, 1.0);
                    0.25 + 0.75 * frac
                } else {
                    1.0
                };
                let buff_spd = units.buff_speed_mult.get(idx).copied().unwrap_or(1.0);
                let air_can_move = def.domain != MovementDomain::Air
                    || units.altitude[idx] > 1.5
                    || wants_airborne;

                let desired_vel = if order == OrderKind::HoldPosition || !air_can_move {
                    Vec2::ZERO
                } else if move_dir.length_squared() > 0.01 {
                    let combined = move_dir + sep_force * 1.65 + slide_force * 0.75;
                    if combined.length_squared() > 0.001 {
                        combined.normalize()
                            * (def.speed * terrain_mult * takeoff_speed_scale * buff_spd)
                    } else {
                        Vec2::ZERO
                    }
                } else {
                    // Idle unit pushed by neighbors: PRESERVE true mass magnitude (NEVER blindly normalize!).
                    // A 1-mass trooper nudging a 95-mass heavy tank produces push_mag ~0.02 < 0.08 -> tank does NOT budge!
                    // A 95-mass heavy tank pushing a 1-mass trooper produces push_mag ~1.5 -> trooper quickly steps aside!
                    let push_mag = sep_force.length();
                    if push_mag > 0.08 {
                        let scale = (push_mag * 0.55).clamp(0.12, 0.75);
                        (sep_force / push_mag)
                            * (def.speed * terrain_mult * scale * takeoff_speed_scale * buff_spd)
                    } else {
                        Vec2::ZERO
                    }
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
}
