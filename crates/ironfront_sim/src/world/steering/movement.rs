use glam::Vec2;
use ironfront_core::{angle_to_vec2, FlightState, MovementDomain};
use ironfront_data::{DataRegistry, MovementVfxKind};

use crate::events::VfxEvent;

use super::super::{OrderKind, SimWorld};

impl SimWorld {
    pub(in crate::world) fn apply_unit_decisions(&mut self, registry: &DataRegistry, dt: f32) {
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
                            if st >= 2.2
                                && self.units.order[idx] != OrderKind::Patrol
                                && cur_pos.distance(self.units.move_target[idx])
                                    < def.radius * 2.8 + 28.0
                            {
                                // Crowded right at destination: settle cleanly into Idle instead of jittering!
                                self.units.order[idx] = OrderKind::Idle;
                                self.units.stuck_timer[idx] = 0.0;
                                target_vel = Vec2::ZERO;
                            } else if st >= 1.2 {
                                // Side-step perpendicular nudge to break tight building-corner deadlocks!
                                let sign = if (idx & 1) == 0 { 1.0 } else { -1.0 };
                                let side = angle_to_vec2(target_vel.to_angle() + sign * 1.25);
                                target_vel = side * target_vel.length().max(def.speed * 0.72);
                                if st >= 2.8 {
                                    self.units.stuck_timer[idx] = 0.5;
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
                    let can_move_to = |cand: Vec2| {
                        let ctile = self.map.world_to_tile(cand);
                        self.map.can_step_between(def.domain, prev_tile, ctile)
                            && self.nav_occ.is_world_passable_radius(
                                &self.map,
                                def.domain,
                                cand,
                                def.radius,
                                in_bldg,
                            )
                    };
                    if can_move_to(next_pos) {
                        self.units.pos[idx] = next_pos;
                        self.units.vel[idx] = smooth_v;
                    } else {
                        let try_x = Vec2::new(next_pos.x, prev.y);
                        let try_y = Vec2::new(prev.x, next_pos.y);
                        if can_move_to(try_x) {
                            self.units.pos[idx] = try_x;
                            self.units.vel[idx] = Vec2::new(smooth_v.x, 0.0);
                        } else if can_move_to(try_y) {
                            self.units.pos[idx] = try_y;
                            self.units.vel[idx] = Vec2::new(0.0, smooth_v.y);
                        } else {
                            self.units.vel[idx] = Vec2::ZERO;
                        }
                    }

                    let moved = self.units.pos[idx].distance(prev);
                    self.units.anim_phase[idx] += moved * 0.18;

                    if def.vfx_kind != MovementVfxKind::None
                        && !matches!(
                            def.vfx_kind,
                            MovementVfxKind::RotorWash | MovementVfxKind::HoverGlow
                        )
                        && (def.domain != MovementDomain::Air || self.units.altitude[idx] > 2.0)
                    {
                        // Distance-stepped trail emission -> seamless continuous treads, bow waves & contrails at ANY speed!
                        self.units.vfx_timer[idx] -= moved;
                        if self.units.vfx_timer[idx] <= 0.0 {
                            let load_scale = if self.units.alive_count > 3000 { 2.5 } else { 1.0 };
                            let base_stride_px = match def.vfx_kind {
                                MovementVfxKind::InfantryFootsteps => 6.5,
                                MovementVfxKind::WheeledTracks => 7.5,
                                MovementVfxKind::TankTreads => 8.5,
                                MovementVfxKind::MechStomp => 14.5,
                                MovementVfxKind::NavalLightWake => 7.5,
                                MovementVfxKind::NavalHeavyWake => 9.5,
                                MovementVfxKind::SubmarineBubbles => 10.5,
                                MovementVfxKind::JetContrail => 9.5,
                                _ => 12.0,
                            };
                            self.units.vfx_timer[idx] = base_stride_px * load_scale;
                            if self.vfx_events.len() < 4096 {
                                let terrain = self.map.terrain_at_world(self.units.pos[idx]);
                                // Elevate jet afterburners & wingtip contrails to exact visual flight altitude!
                                let emit_pos = if def.vfx_kind == MovementVfxKind::JetContrail {
                                    self.units.pos[idx]
                                        - Vec2::new(0.0, self.units.altitude[idx] * ironfront_core::VISUAL_ALT_LIFT_SCALE)
                                } else {
                                    self.units.pos[idx]
                                };
                                self.vfx_events.push(VfxEvent::MovementTrail {
                                    pos: emit_pos,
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

                // Time-based downwash swirl for hovering/flying VTOL aircraft AND moving amphibious hovercraft!
                let hover_or_rotor_active = match def.vfx_kind {
                    MovementVfxKind::RotorWash => self.units.altitude[idx] > 2.0,
                    MovementVfxKind::HoverGlow => {
                        if def.domain == MovementDomain::Air {
                            self.units.altitude[idx] > 2.0
                        } else {
                            self.units.vel[idx].length_squared() > 9.0
                        }
                    }
                    _ => false,
                };
                if hover_or_rotor_active {
                    self.units.vfx_timer[idx] -= dt;
                    if self.units.vfx_timer[idx] <= 0.0 {
                        let load_scale = if self.units.alive_count > 3000 { 2.5 } else { 1.0 };
                        self.units.vfx_timer[idx] = 0.20 * load_scale;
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
            }

            self.fire_unit_weapons(idx, dec.fire_target, registry, dt);
        }
    }

    /// 1-pass O(N) mass-weighted rigid positional overlap solver for units on the SAME vertical stratum!
    /// - Buildings are 100% immovable (`inv_mass = 0.0`) so units can never clip inside structures.
    /// - Heavy tanks/mechs push light infantry cleanly out of the way, while infantry CANNOT budge heavy armor!
    /// - Airborne aircraft (`altitude >= 8.0`) skip hard collision so formations never deadlock in mid-air.
    /// - Terrain & cliff transitions are validated before displacing any unit so nobody gets pushed off cliffs or into oceans!
    pub(in crate::world) fn resolve_solid_collisions(&mut self, registry: &DataRegistry) {
        let len = self.units.len();
        let ww = self.map.world_width() - 16.0;
        let wh = self.map.world_height() - 16.0;
        let mut pairs: Vec<(usize, usize)> = Vec::with_capacity(256);

        for idx in 0..len {
            if !self.units.alive[idx] {
                continue;
            }
            let def_a = registry.get(self.units.def_id[idx]);
            if def_a.domain == MovementDomain::Air && self.units.altitude[idx] >= 8.0 {
                continue;
            }
            let pos_a = self.units.pos[idx];
            let z_a = self.units.effective_z(idx, def_a, &self.map);
            let query_r = def_a.radius + 44.0;
            self.unit_grid.query_radius(pos_a, query_r, |other_u32| {
                let oidx = other_u32 as usize;
                if oidx <= idx || !self.units.alive[oidx] {
                    return;
                }
                let def_b = registry.get(self.units.def_id[oidx]);
                if def_a.is_building && def_b.is_building {
                    return;
                }
                if def_b.domain == MovementDomain::Air && self.units.altitude[oidx] >= 8.0 {
                    return;
                }
                let z_b = self.units.effective_z(oidx, def_b, &self.map);
                if (z_a - z_b).abs() >= 11.0 {
                    return;
                }
                let min_sep = (def_a.radius + def_b.radius) * 0.96;
                if pos_a.distance_squared(self.units.pos[oidx]) < min_sep * min_sep {
                    pairs.push((idx, oidx));
                }
            });
        }

        for (a, b) in pairs {
            if !self.units.alive[a] || !self.units.alive[b] {
                continue;
            }
            let def_a = registry.get(self.units.def_id[a]);
            let def_b = registry.get(self.units.def_id[b]);
            let pos_a = self.units.pos[a];
            let pos_b = self.units.pos[b];
            let delta = pos_a - pos_b;
            let d2 = delta.length_squared();
            let min_sep = (def_a.radius + def_b.radius) * 0.96;
            if d2 >= min_sep * min_sep {
                continue;
            }
            let (normal, dist) = if d2 > 0.0004 {
                let d = d2.sqrt();
                (delta / d, d)
            } else {
                let ang = ((a.wrapping_mul(31) ^ b) as f32) * 0.73;
                (Vec2::new(ang.cos(), ang.sin()), 0.0)
            };
            let pen = (min_sep - dist).min(10.0);
            let inv_a = if def_a.is_building {
                0.0
            } else {
                1.0 / def_a.effective_mass().max(0.5)
            };
            let inv_b = if def_b.is_building {
                0.0
            } else {
                1.0 / def_b.effective_mass().max(0.5)
            };
            let inv_sum = inv_a + inv_b;
            if inv_sum <= 1e-6 {
                continue;
            }
            let share_a = inv_a / inv_sum;
            let share_b = inv_b / inv_sum;

            if share_a > 0.001 {
                let cand = Vec2::new(
                    (pos_a.x + normal.x * pen * share_a).clamp(16.0, ww),
                    (pos_a.y + normal.y * pen * share_a).clamp(16.0, wh),
                );
                let prev_t = self.map.world_to_tile(pos_a);
                let cand_t = self.map.world_to_tile(cand);
                let in_b = self.nav_occ.is_building_blocked(prev_t.0, prev_t.1);
                if self.map.can_step_between(def_a.domain, prev_t, cand_t)
                    && self
                        .nav_occ
                        .is_world_passable_radius(&self.map, def_a.domain, cand, def_a.radius, in_b)
                {
                    self.units.pos[a] = cand;
                }
            }
            if share_b > 0.001 {
                let cand = Vec2::new(
                    (pos_b.x - normal.x * pen * share_b).clamp(16.0, ww),
                    (pos_b.y - normal.y * pen * share_b).clamp(16.0, wh),
                );
                let prev_t = self.map.world_to_tile(pos_b);
                let cand_t = self.map.world_to_tile(cand);
                let in_b = self.nav_occ.is_building_blocked(prev_t.0, prev_t.1);
                if self.map.can_step_between(def_b.domain, prev_t, cand_t)
                    && self
                        .nav_occ
                        .is_world_passable_radius(&self.map, def_b.domain, cand, def_b.radius, in_b)
                {
                    self.units.pos[b] = cand;
                }
            }
        }
    }
}
