use glam::Vec2;
use ironfront_core::{MovementDomain, SimCommand, UnitId};
use ironfront_data::{DataRegistry, ResourceKind};
use rhai::Dynamic;

use crate::events::VfxEvent;
use crate::map::TILE_SIZE;
use crate::nav::{compute_formation_slots, FormationUnitInput};

use super::{OrderKind, SimWorld};

impl SimWorld {
    pub fn apply_commands(&mut self, commands: &[SimCommand], registry: &DataRegistry) {
        if self.record_replay {
            for cmd in commands {
                self.replay_log.push((self.tick, cmd.clone()));
            }
        }
        for cmd in commands {
            let cmd_faction = match cmd {
                SimCommand::Move { faction, .. }
                | SimCommand::Patrol { faction, .. }
                | SimCommand::HoldPosition { faction, .. }
                | SimCommand::AttackTarget { faction, .. }
                | SimCommand::Stop { faction, .. }
                | SimCommand::BuildStructure { faction, .. }
                | SimCommand::QueueProduction { faction, .. }
                | SimCommand::CancelProduction { faction, .. }
                | SimCommand::SellBuilding { faction, .. }
                | SimCommand::CastAbility { faction, .. }
                | SimCommand::ModUiAction { faction, .. }
                | SimCommand::SetRallyPoint { faction, .. }
                | SimCommand::LoadIntoTransport { faction, .. }
                | SimCommand::UnloadTransport { faction, .. } => Some(*faction),
                SimCommand::SpawnStressArmy { .. } => None,
            };
            if let Some(cf) = cmd_faction {
                self.telemetry.record_command(cf);
            }
            match cmd {
                SimCommand::Move {
                    faction,
                    units,
                    target,
                    attack_move,
                } => {
                    if self.nav_dirty {
                        self.nav_occ.rebuild(&self.map, &self.units, registry);
                        self.nav_dirty = false;
                    }
                    let goal_tile = self.map.world_to_tile(*target);
                    let mut used_land = false;
                    let mut used_sea = false;
                    let mut used_amphib = false;
                    let mut movable = Vec::with_capacity(units.len());

                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if !self.can_control(*faction, self.units.faction[idx]) {
                                continue;
                            }
                            let def = registry.get(self.units.def_id[idx]);
                            if def.is_building {
                                self.units.rally_point[idx] = *target;
                                if idx < self.units.has_rally_point.len() {
                                    // Clicking on the building itself clears its custom rally point!
                                    self.units.has_rally_point[idx] =
                                        target.distance(self.units.pos[idx]) > def.radius + 6.0;
                                }
                                continue;
                            }
                            match def.domain {
                                MovementDomain::Land => used_land = true,
                                MovementDomain::Sea => used_sea = true,
                                MovementDomain::Amphibious => used_amphib = true,
                                _ => {}
                            }
                            movable.push(FormationUnitInput {
                                unit_idx: idx,
                                pos: self.units.pos[idx],
                                radius: def.radius,
                                weapon_range: def.weapons.first().map_or(0.0, |w| w.range),
                                max_hp: def.max_hp,
                                domain: def.domain,
                            });
                        }
                    }

                    // Role-sorted tactical formation slots (tanks front, artillery rear) sharing ONE group flowfield!
                    let slots = compute_formation_slots(&self.map, &self.nav_occ, &movable, *target);
                    let ord = if *attack_move {
                        OrderKind::AttackMove
                    } else {
                        OrderKind::Move
                    };
                    for (idx, personal_slot) in slots {
                        self.units.order[idx] = ord;
                        self.units.move_target[idx] = personal_slot;
                        if idx < self.units.move_flow_goal.len() {
                            self.units.move_flow_goal[idx] = *target;
                            self.units.stuck_timer[idx] = 0.0;
                            self.units.stuck_anchor[idx] = self.units.pos[idx];
                        }
                        self.units.attack_target[idx] = UnitId::INVALID;
                        if idx < self.units.load_target.len() {
                            self.units.load_target[idx] = UnitId::INVALID;
                            self.units.unload_pos[idx] = None;
                        }
                    }

                    if used_land {
                        self.flow_fields.ensure_field(
                            &self.map,
                            &self.nav_occ,
                            MovementDomain::Land,
                            goal_tile,
                            self.tick,
                        );
                    }
                    if used_sea {
                        self.flow_fields.ensure_field(
                            &self.map,
                            &self.nav_occ,
                            MovementDomain::Sea,
                            goal_tile,
                            self.tick,
                        );
                    }
                    if used_amphib {
                        self.flow_fields.ensure_field(
                            &self.map,
                            &self.nav_occ,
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
                    if self.nav_dirty {
                        self.nav_occ.rebuild(&self.map, &self.units, registry);
                        self.nav_dirty = false;
                    }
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
                                        self.flow_fields.ensure_field(
                                            &self.map,
                                            &self.nav_occ,
                                            def.domain,
                                            orig_tile,
                                            self.tick,
                                        );
                                    }
                                    self.units.patrol_waypoints[idx].clear();
                                    self.units.patrol_waypoints[idx].push(orig);
                                    self.units.patrol_waypoints[idx].push(*target);
                                    self.units.patrol_cursor[idx] = 1;
                                    self.units.move_target[idx] = *target;
                                    if idx < self.units.move_flow_goal.len() {
                                        self.units.move_flow_goal[idx] = *target;
                                        self.units.stuck_timer[idx] = 0.0;
                                        self.units.stuck_anchor[idx] = orig;
                                    }
                                    self.units.order[idx] = OrderKind::Patrol;
                                    self.units.attack_target[idx] = UnitId::INVALID;
                                    if idx < self.units.load_target.len() {
                                        self.units.load_target[idx] = UnitId::INVALID;
                                        self.units.unload_pos[idx] = None;
                                    }
                                }
                            }
                        }
                    }
                    if domains_used[0] {
                        self.flow_fields.ensure_field(
                            &self.map,
                            &self.nav_occ,
                            MovementDomain::Land,
                            goal_tile,
                            self.tick,
                        );
                    }
                    if domains_used[1] {
                        self.flow_fields.ensure_field(
                            &self.map,
                            &self.nav_occ,
                            MovementDomain::Sea,
                            goal_tile,
                            self.tick,
                        );
                    }
                    if domains_used[2] {
                        self.flow_fields.ensure_field(
                            &self.map,
                            &self.nav_occ,
                            MovementDomain::Amphibious,
                            goal_tile,
                            self.tick,
                        );
                    }
                }
                SimCommand::HoldPosition { faction, units } => {
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if self.can_control(*faction, self.units.faction[idx]) {
                                self.units.order[idx] = OrderKind::HoldPosition;
                                self.units.attack_target[idx] = UnitId::INVALID;
                                if idx < self.units.load_target.len() {
                                    self.units.load_target[idx] = UnitId::INVALID;
                                    self.units.unload_pos[idx] = None;
                                }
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
                                if idx < self.units.load_target.len() {
                                    self.units.load_target[idx] = UnitId::INVALID;
                                    self.units.unload_pos[idx] = None;
                                }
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
                                if idx < self.units.load_target.len() {
                                    self.units.load_target[idx] = UnitId::INVALID;
                                    self.units.unload_pos[idx] = None;
                                }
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
                    // Anti-cheat & rule validation: must be an actual building AND require at least 1 controlled alive builder!
                    if !def.is_building {
                        continue;
                    }
                    let has_valid_builder = builders.iter().any(|&buid| {
                        self.units.resolve(buid).is_some_and(|bidx| {
                            self.can_control(*faction, self.units.faction[bidx])
                                && registry.get(self.units.def_id[bidx]).build_power > 0.0
                        })
                    });
                    if !has_valid_builder {
                        continue;
                    }
                    if self.can_afford_unit(*faction, def, registry) {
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
                        } else if self
                            .map
                            .is_footprint_valid_and_level(snapped, def.domain, fp)
                        {
                            snapped
                        } else {
                            let near = self.map.find_nearest_passable(snapped, def.domain);
                            if self.map.is_footprint_valid_and_level(near, def.domain, fp) {
                                near
                            } else {
                                continue;
                            }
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
                        self.spend_for_unit(*faction, def, registry);
                        let fidx = faction.0 as usize;
                        if fidx < self.faction_stats.len() {
                            self.faction_stats[fidx].buildings_built += 1;
                        }
                        self.telemetry.record_produced(
                            self.tick,
                            *faction,
                            *def_id,
                            &def.id,
                            &def.display_name,
                            def.cost,
                            true,
                            [valid_pos.x, valid_pos.y],
                        );
                        self.units
                            .spawn_with_completion(*def_id, registry, *faction, valid_pos, 0.0, 0.05);
                        self.nav_dirty = true;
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
                                            if bidx < self.units.move_flow_goal.len() {
                                                self.units.move_flow_goal[bidx] = stop_pt;
                                            }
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
                        let fdef = registry.get(self.units.def_id[idx]);
                        let def = registry.get(*def_id);
                        // Anti-cheat & rule validation: factory MUST be completed AND legally able to produce `def.id`!
                        if self.can_control(*faction, owner)
                            && self.units.build_completion[idx] >= 0.99
                            && fdef.can_produce.iter().any(|p| p == &def.id)
                        {
                            for _ in 0..*count {
                                if self.can_afford_unit(owner, def, registry) {
                                    self.spend_for_unit(owner, def, registry);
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
                                let refund_ratio =
                                    registry.rules.economy.cancel_queue_refund_ratio.clamp(0.0, 1.0);
                                self.refund_unit_resources(owner, def, refund_ratio, true, registry);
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
                            let comp = self.units.build_completion[idx];
                            // Refund any queued units on this factory 100% (credits + extra_costs + Cap), plus building refund!
                            while let Some(qdef_id) = self.units.build_queue[idx].pop_front() {
                                let qdef = registry.get(qdef_id);
                                self.refund_unit_resources(owner, qdef, 1.0, true, registry);
                            }
                            let refund_rate = if comp < 0.15 {
                                registry.rules.economy.blueprint_refund_ratio.clamp(0.0, 1.0)
                            } else {
                                registry.rules.economy.sell_refund_ratio.clamp(0.0, 1.0)
                            };
                            self.refund_unit_resources(owner, def, refund_rate, true, registry);
                            let bpos = self.units.pos[idx];
                            self.units.despawn(idx);
                            self.nav_dirty = true;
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
                            let fdef = registry.get(self.units.def_id[idx]);
                            self.units.rally_point[idx] = *target;
                            if idx < self.units.has_rally_point.len() {
                                self.units.has_rally_point[idx] =
                                    target.distance(self.units.pos[idx]) > fdef.radius + 6.0;
                            }
                        }
                    }
                }
                SimCommand::CastAbility {
                    faction,
                    units,
                    ability_id,
                    target_pos,
                } => {
                    let mut script_casts: Vec<(Vec2, String)> = Vec::new();
                    for &uid in units {
                        let Some(idx) = self.units.resolve(uid) else {
                            continue;
                        };
                        let owner = self.units.faction[idx];
                        if !self.can_control(*faction, owner)
                            || self.units.build_completion[idx] < 0.99
                        {
                            continue;
                        }
                        if idx < self.units.ability_cd.len() && self.units.ability_cd[idx] > 0.01 {
                            continue;
                        }
                        let def = registry.get(self.units.def_id[idx]);
                        let Some(ab) = def.abilities.iter().find(|a| a.id == *ability_id).cloned()
                        else {
                            continue;
                        };
                        // Check & spend all ability resource costs
                        let mut can_pay = true;
                        for (rid, &amt) in &ab.resource_costs {
                            if let Some(slot) = registry.resource_index(rid) {
                                if registry.resources[slot].kind == ResourceKind::Stockpile
                                    && self.resource_amount(owner, slot) < amt
                                {
                                    can_pay = false;
                                    break;
                                }
                            }
                        }
                        if !can_pay {
                            continue;
                        }
                        for (rid, &amt) in &ab.resource_costs {
                            if let Some(slot) = registry.resource_index(rid) {
                                if registry.resources[slot].kind == ResourceKind::Stockpile {
                                    self.add_resource(owner, slot, -amt);
                                }
                            }
                        }
                        if idx < self.units.ability_cd.len() {
                            self.units.ability_cd[idx] = ab.cooldown.max(0.5);
                            if ab.buff_duration > 0.0 {
                                self.units.buff_timer[idx] = ab.buff_duration;
                                self.units.buff_speed_mult[idx] = ab.buff_speed_mult;
                                self.units.buff_fire_rate_mult[idx] = ab.buff_fire_rate_mult;
                                self.units.buff_armor_bonus[idx] = ab.buff_armor_bonus;
                            }
                        }
                        if ab.heal_amount > 0.0 {
                            let max_hp = self.units.effective_max_hp(idx, def, registry);
                            self.units.hp[idx] = (self.units.hp[idx] + ab.heal_amount).min(max_hp);
                        }
                        let cast_pos = target_pos.unwrap_or(self.units.pos[idx]);
                        if ab.area_damage > 0.0 && ab.area_radius > 1.0 {
                            self.deal_script_area_damage(
                                owner,
                                cast_pos,
                                ab.area_radius,
                                ab.area_damage,
                                ab.area_armor_pen,
                                registry,
                            );
                            if self.vfx_events.len() < 7800 {
                                self.vfx_events.push(VfxEvent::Explosion {
                                    pos: cast_pos,
                                    radius: ab.area_radius * 0.65,
                                    on_water: self.map.terrain_at_world(cast_pos).is_water(),
                                });
                            }
                        }
                        if let Some(ref target_def_name) = ab.transform_to {
                            if let Some(new_def_id) = registry.find_id(target_def_name) {
                                let old_frac = (self.units.hp[idx]
                                    / self.units.effective_max_hp(idx, def, registry).max(1.0))
                                .clamp(0.1, 1.0);
                                let new_def = registry.get(new_def_id);
                                self.units.def_id[idx] = new_def_id;
                                self.units.hp[idx] =
                                    self.units.effective_max_hp(idx, new_def, registry) * old_frac;
                            }
                        }
                        if ab.trigger_script || self.script_engine.has_scripts() {
                            script_casts.push((cast_pos, ab.id));
                        }
                    }
                    for (cpos, aid) in script_casts {
                        self.dispatch_script_hook(
                            "on_ability_cast",
                            vec![
                                Dynamic::from(faction.0 as i64),
                                Dynamic::from(aid),
                                Dynamic::from(cpos.x as f64),
                                Dynamic::from(cpos.y as f64),
                            ],
                            registry,
                        );
                    }
                }
                SimCommand::ModUiAction {
                    faction,
                    panel_id,
                    action_id,
                    target_pos,
                } => {
                    let tp = target_pos.unwrap_or_else(|| {
                        let f = (faction.0 as usize).min(self.map.spawn_points.len() - 1);
                        self.map.spawn_points[f]
                    });
                    self.dispatch_script_hook(
                        "on_ui_action",
                        vec![
                            Dynamic::from(faction.0 as i64),
                            Dynamic::from(panel_id.clone()),
                            Dynamic::from(action_id.clone()),
                            Dynamic::from(tp.x as f64),
                            Dynamic::from(tp.y as f64),
                        ],
                        registry,
                    );
                }
                SimCommand::LoadIntoTransport {
                    faction,
                    units,
                    transport,
                } => {
                    let Some(tidx) = self.units.resolve(*transport) else {
                        continue;
                    };
                    let tdef = registry.get(self.units.def_id[tidx]);
                    if !self.is_ally(*faction, self.units.faction[tidx])
                        || self.units.build_completion[tidx] < 0.99
                        || tdef.transport_capacity == 0
                    {
                        continue;
                    }
                    let tpos = self.units.pos[tidx];
                    for &uid in units {
                        if uid == *transport {
                            continue;
                        }
                        let Some(uidx) = self.units.resolve(uid) else {
                            continue;
                        };
                        if !self.can_control(*faction, self.units.faction[uidx]) {
                            continue;
                        }
                        let udef = registry.get(self.units.def_id[uidx]);
                        let sz = udef.effective_transport_size();
                        if sz == 0 || sz > tdef.transport_capacity {
                            continue;
                        }
                        if uidx < self.units.load_target.len() {
                            self.units.load_target[uidx] = *transport;
                            self.units.unload_pos[uidx] = None;
                        }
                        self.units.order[uidx] = OrderKind::Move;
                        self.units.move_target[uidx] = tpos;
                        if uidx < self.units.move_flow_goal.len() {
                            self.units.move_flow_goal[uidx] = tpos;
                            self.units.stuck_timer[uidx] = 0.0;
                            self.units.stuck_anchor[uidx] = self.units.pos[uidx];
                        }
                        self.units.attack_target[uidx] = UnitId::INVALID;
                    }
                }
                SimCommand::UnloadTransport {
                    faction,
                    transports,
                    target,
                } => {
                    for &tuid in transports {
                        let Some(tidx) = self.units.resolve(tuid) else {
                            continue;
                        };
                        if !self.can_control(*faction, self.units.faction[tidx])
                            || self.units.build_completion[tidx] < 0.99
                            || tidx >= self.units.cargo.len()
                            || self.units.cargo[tidx].is_empty()
                        {
                            continue;
                        }
                        let drop_pt = target.unwrap_or(self.units.pos[tidx]);
                        self.units.unload_pos[tidx] = Some(drop_pt);
                        if target.is_some() {
                            self.units.order[tidx] = OrderKind::Move;
                            self.units.move_target[tidx] = drop_pt;
                            if tidx < self.units.move_flow_goal.len() {
                                self.units.move_flow_goal[tidx] = drop_pt;
                                self.units.stuck_timer[tidx] = 0.0;
                                self.units.stuck_anchor[tidx] = self.units.pos[tidx];
                            }
                            self.units.attack_target[tidx] = UnitId::INVALID;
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
