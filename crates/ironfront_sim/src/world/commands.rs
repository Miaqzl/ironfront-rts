use glam::Vec2;
use ironfront_core::{MovementDomain, SimCommand, UnitId};
use ironfront_data::DataRegistry;

use crate::map::TILE_SIZE;

use super::{OrderKind, SimWorld};

impl SimWorld {
    pub fn apply_commands(&mut self, commands: &[SimCommand], registry: &DataRegistry) {
        if self.record_replay {
            for cmd in commands {
                self.replay_log.push((self.tick, cmd.clone()));
            }
        }
        for cmd in commands {
            match cmd {
                SimCommand::Move {
                    faction,
                    units,
                    target,
                    attack_move,
                } => {
                    let goal_tile = self.map.world_to_tile(*target);
                    let mut used_land = false;
                    let mut used_sea = false;
                    let mut used_amphib = false;
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if !self.can_control(*faction, self.units.faction[idx]) {
                                continue;
                            }
                            let def = registry.get(self.units.def_id[idx]);
                            if def.is_building {
                                self.units.rally_point[idx] = *target;
                                continue;
                            }
                            self.units.order[idx] = if *attack_move {
                                OrderKind::AttackMove
                            } else {
                                OrderKind::Move
                            };
                            self.units.move_target[idx] = *target;
                            self.units.attack_target[idx] = UnitId::INVALID;
                            match def.domain {
                                MovementDomain::Land => used_land = true,
                                MovementDomain::Sea => used_sea = true,
                                MovementDomain::Amphibious => used_amphib = true,
                                _ => {}
                            }
                        }
                    }
                    if used_land {
                        self.flow_fields
                            .ensure_field(&self.map, MovementDomain::Land, goal_tile, self.tick);
                    }
                    if used_sea {
                        self.flow_fields
                            .ensure_field(&self.map, MovementDomain::Sea, goal_tile, self.tick);
                    }
                    if used_amphib {
                        self.flow_fields.ensure_field(
                            &self.map,
                            MovementDomain::Amphibious,
                            goal_tile,
                            self.tick,
                        );
                    }
                }
                SimCommand::Patrol {
                    faction,
                    units,
                    target,
                    append,
                } => {
                    let goal_tile = self.map.world_to_tile(*target);
                    let mut domains_used = [false; 3];
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            let def = registry.get(self.units.def_id[idx]);
                            if self.can_control(*faction, self.units.faction[idx]) && !def.is_building {
                                match def.domain {
                                    MovementDomain::Land => domains_used[0] = true,
                                    MovementDomain::Sea => domains_used[1] = true,
                                    MovementDomain::Amphibious => domains_used[2] = true,
                                    _ => {}
                                }
                                if *append && self.units.order[idx] == OrderKind::Patrol {
                                    self.units.patrol_waypoints[idx].push(*target);
                                } else {
                                    let orig = self.units.pos[idx];
                                    let orig_tile = self.map.world_to_tile(orig);
                                    if def.domain != MovementDomain::Air {
                                        self.flow_fields.ensure_field(&self.map, def.domain, orig_tile, self.tick);
                                    }
                                    self.units.patrol_waypoints[idx].clear();
                                    self.units.patrol_waypoints[idx].push(orig);
                                    self.units.patrol_waypoints[idx].push(*target);
                                    self.units.patrol_cursor[idx] = 1;
                                    self.units.move_target[idx] = *target;
                                    self.units.order[idx] = OrderKind::Patrol;
                                    self.units.attack_target[idx] = UnitId::INVALID;
                                }
                            }
                        }
                    }
                    if domains_used[0] {
                        self.flow_fields.ensure_field(&self.map, MovementDomain::Land, goal_tile, self.tick);
                    }
                    if domains_used[1] {
                        self.flow_fields.ensure_field(&self.map, MovementDomain::Sea, goal_tile, self.tick);
                    }
                    if domains_used[2] {
                        self.flow_fields.ensure_field(&self.map, MovementDomain::Amphibious, goal_tile, self.tick);
                    }
                }
                SimCommand::HoldPosition { faction, units } => {
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if self.can_control(*faction, self.units.faction[idx]) {
                                self.units.order[idx] = OrderKind::HoldPosition;
                                self.units.attack_target[idx] = UnitId::INVALID;
                            }
                        }
                    }
                }
                SimCommand::AttackTarget {
                    faction,
                    units,
                    target,
                } => {
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if self.can_control(*faction, self.units.faction[idx]) {
                                self.units.order[idx] = OrderKind::AttackTarget;
                                self.units.attack_target[idx] = *target;
                            }
                        }
                    }
                }
                SimCommand::Stop { faction, units } => {
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if self.can_control(*faction, self.units.faction[idx]) {
                                self.units.order[idx] = OrderKind::Idle;
                                self.units.attack_target[idx] = UnitId::INVALID;
                            }
                        }
                    }
                }
                SimCommand::BuildStructure {
                    faction,
                    builders,
                    def_id,
                    pos,
                } => {
                    let def = registry.get(*def_id);
                    let fidx = faction.0 as usize;
                    if fidx < self.faction_credits.len() && self.faction_credits[fidx] >= def.cost {
                        // Unified sim-side grid snapping + footprint overlap check (prevents Bot building stacking!)
                        let fp = def.effective_footprint_tiles(TILE_SIZE);
                        let sx = if fp[0] % 2 == 1 {
                            (pos.x / TILE_SIZE).floor() * TILE_SIZE + TILE_SIZE * 0.5
                        } else {
                            (pos.x / TILE_SIZE).round() * TILE_SIZE
                        };
                        let sy = if fp[1] % 2 == 1 {
                            (pos.y / TILE_SIZE).floor() * TILE_SIZE + TILE_SIZE * 0.5
                        } else {
                            (pos.y / TILE_SIZE).round() * TILE_SIZE
                        };
                        let snapped = Vec2::new(sx, sy);
                        let valid_pos = if def.requires_resource_node {
                            // Strategic mineral vein enforcement: must sit on an unoccupied vein!
                            let Some(vein_pos) = self.map.find_nearest_resource_node(snapped, 108.0) else {
                                continue;
                            };
                            vein_pos
                        } else if self.map.is_passable_world(snapped, def.domain) {
                            snapped
                        } else {
                            self.map.find_nearest_passable(snapped, def.domain)
                        };
                        let mut overlaps_building = false;
                        for b_i in 0..self.units.len() {
                            if !self.units.alive[b_i] {
                                continue;
                            }
                            let odef = registry.get(self.units.def_id[b_i]);
                            if odef.is_building {
                                let min_d = (def.radius + odef.radius) * 0.88;
                                if self.units.pos[b_i].distance_squared(valid_pos) < min_d * min_d {
                                    overlaps_building = true;
                                    break;
                                }
                            }
                        }
                        if overlaps_building {
                            continue;
                        }
                        self.faction_credits[fidx] -= def.cost;
                        self.faction_stats[fidx].credits_spent += def.cost as f64;
                        self.faction_stats[fidx].buildings_built += 1;
                        self.units
                            .spawn_with_completion(*def_id, registry, *faction, valid_pos, 0.0, 0.05);
                        for &buid in builders {
                            if let Some(bidx) = self.units.resolve(buid) {
                                let bdef = registry.get(self.units.def_id[bidx]);
                                if self.can_control(*faction, self.units.faction[bidx])
                                    && bdef.build_power > 0.0
                                {
                                    // Smart stand-off positioning: if already moving to an earlier build site,
                                    // keep heading there — the idle auto-seek will build the whole row sequentially!
                                    if self.units.order[bidx] == OrderKind::Idle {
                                        let bpos = self.units.pos[bidx];
                                        let dist = bpos.distance(valid_pos);
                                        let stand_off = (bdef.build_range * 0.78)
                                            .max(def.radius + bdef.radius + 18.0);
                                        if dist > bdef.build_range * 0.92 {
                                            let dir = (bpos - valid_pos).normalize_or_zero();
                                            let stop_pt = valid_pos + dir * stand_off;
                                            self.units.order[bidx] = OrderKind::Move;
                                            self.units.move_target[bidx] = stop_pt;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                SimCommand::QueueProduction {
                    faction,
                    factory,
                    def_id,
                    count,
                } => {
                    if let Some(idx) = self.units.resolve(*factory) {
                        let owner = self.units.faction[idx];
                        if self.can_control(*faction, owner)
                            && self.units.build_completion[idx] >= 0.99
                        {
                            let def = registry.get(*def_id);
                            let fidx = owner.0 as usize;
                            for _ in 0..*count {
                                if fidx < self.faction_credits.len()
                                    && self.faction_credits[fidx] >= def.cost
                                {
                                    self.faction_credits[fidx] -= def.cost;
                                    self.faction_stats[fidx].credits_spent += def.cost as f64;
                                    self.units.build_queue[idx].push_back(*def_id);
                                }
                            }
                        }
                    }
                }
                SimCommand::CancelProduction {
                    faction,
                    factory,
                    def_id,
                } => {
                    if let Some(idx) = self.units.resolve(*factory) {
                        let owner = self.units.faction[idx];
                        if self.can_control(*faction, owner) {
                            // Remove the LAST queued instance of `def_id` (preserves active progress unless it's the only one!)
                            if let Some(pos_in_q) = self.units.build_queue[idx]
                                .iter()
                                .rposition(|&d| d == *def_id)
                            {
                                self.units.build_queue[idx].remove(pos_in_q);
                                if pos_in_q == 0 {
                                    self.units.build_progress[idx] = 0.0;
                                }
                                let def = registry.get(*def_id);
                                let fidx = owner.0 as usize;
                                if fidx < self.faction_credits.len() {
                                    self.faction_credits[fidx] += def.cost;
                                    self.faction_stats[fidx].credits_spent =
                                        (self.faction_stats[fidx].credits_spent - def.cost as f64)
                                            .max(0.0);
                                }
                            }
                        }
                    }
                }
                SimCommand::SellBuilding { faction, buildings } => {
                    for &buid in buildings {
                        if let Some(idx) = self.units.resolve(buid) {
                            let owner = self.units.faction[idx];
                            let def_id = self.units.def_id[idx];
                            let def = registry.get(def_id);
                            if !self.can_control(*faction, owner) || !def.is_building {
                                continue;
                            }
                            let fidx = owner.0 as usize;
                            let comp = self.units.build_completion[idx];
                            // Refund any queued units on this factory 100%, plus 75% of building cost (100% if just started blueprint!)
                            if fidx < self.faction_credits.len() {
                                while let Some(qdef_id) = self.units.build_queue[idx].pop_front() {
                                    self.faction_credits[fidx] += registry.get(qdef_id).cost;
                                }
                                let refund_rate = if comp < 0.15 { 1.0 } else { 0.75 };
                                let refund = def.cost * refund_rate;
                                self.faction_credits[fidx] += refund;
                            }
                            let bpos = self.units.pos[idx];
                            self.units.despawn(idx);
                            if self.vfx_events.len() < 7800 {
                                self.vfx_events.push(crate::events::VfxEvent::NamedEffect {
                                    pos: bpos,
                                    angle: 0.0,
                                    def_id,
                                    weapon_idx: 0,
                                    slot: crate::events::NamedEffectSlot::WeldSparks,
                                    scale: 1.8,
                                });
                            }
                        }
                    }
                }
                SimCommand::SetRallyPoint {
                    faction,
                    factory,
                    target,
                } => {
                    if let Some(idx) = self.units.resolve(*factory) {
                        if self.can_control(*faction, self.units.faction[idx]) {
                            self.units.rally_point[idx] = *target;
                        }
                    }
                }
                SimCommand::SpawnStressArmy {
                    faction,
                    center,
                    count,
                    spread,
                } => {
                    self.spawn_stress_army(registry, *faction, *center, *count, *spread);
                }
            }
        }
    }

}
