use glam::Vec2;
use ironfront_core::{FactionId, UnitDefId, MAX_FACTIONS, MAX_RESOURCES};
use ironfront_data::{DataRegistry, ResourceKind};
use rhai::Dynamic;

use crate::events::{BattleAlert, BattleAlertKind, NamedEffectSlot, VfxEvent};

use super::{OrderKind, ShieldAura, SimWorld};

impl SimWorld {
    pub(super) fn update_economy_engineers_and_shields(&mut self, registry: &DataRegistry, dt: f32) {
        self.faction_income = [0.0; MAX_FACTIONS];
        self.faction_resource_rates = [[0.0; MAX_RESOURCES]; MAX_FACTIONS];
        self.faction_resource_caps = [[0.0; MAX_RESOURCES]; MAX_FACTIONS];
        // Initialize base capacity/balance from resources.toml (e.g. HQ base power / supply cap)
        for (slot, rdef) in registry.resources.iter().enumerate().take(MAX_RESOURCES) {
            if rdef.base_capacity != 0.0 {
                for f in 0..MAX_FACTIONS {
                    self.faction_resource_caps[f][slot] = rdef.base_capacity;
                    if rdef.kind == ResourceKind::Balance {
                        self.faction_resource_rates[f][slot] = rdef.base_capacity;
                    }
                }
            }
        }
        self.shield_auras_scratch.clear();
        let mut spawned_from_factories: Vec<(UnitDefId, FactionId, Vec2, Vec2, bool)> = Vec::new();
        let mut completed_buildings: Vec<(String, FactionId, Vec2)> = Vec::new();
        let mut nano_work: Vec<(usize, usize, f32, bool)> = Vec::new();
        let mut repair_bay_work: Vec<(usize, usize, f32)> = Vec::new();
        let mut active_factories: Vec<usize> = Vec::new();
        let vet_regen = registry.rules.veterancy.regen_per_rank;

        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            let completed = self.units.build_completion[idx] >= 0.99;
            let fidx = self.units.faction[idx].0 as usize;

            if completed && def.income_per_sec > 0.0 && fidx < self.faction_credits.len() {
                let mut inc = def.income_per_sec * self.economy_multiplier.max(0.1);
                let mut gained = inc * dt;
                // Optional finite strategic mineral vein reserves (`rules.toml: economy.vein_finite_reserves > 0`)
                if def.requires_resource_node && !self.vein_reserves.is_empty() {
                    let upos = self.units.pos[idx];
                    if let Some((v_i, _)) = self
                        .map
                        .resource_nodes
                        .iter()
                        .enumerate()
                        .find(|(_, &vn)| vn.distance_squared(upos) <= 56.0 * 56.0)
                    {
                        if v_i < self.vein_reserves.len() {
                            let rem = self.vein_reserves[v_i];
                            if rem <= 0.001 {
                                inc = 0.0;
                                gained = 0.0;
                            } else {
                                let take = gained.min(rem);
                                self.vein_reserves[v_i] = (rem - take).max(0.0);
                                gained = take;
                            }
                        }
                    }
                }
                if gained > 0.0 {
                    self.faction_income[fidx] += inc;
                    self.faction_credits[fidx] += gained;
                    self.faction_resources[fidx][0] = self.faction_credits[fidx];
                    self.faction_resource_rates[fidx][0] += inc;
                    self.faction_stats[fidx].credits_earned += gained as f64;
                }
            }
            // Custom multi-resource production, upkeep & cap accounting (zero cost if mod adds none!)
            if fidx < MAX_FACTIONS {
                if completed && !def.resource_production.is_empty() {
                    for (rid, &amt) in &def.resource_production {
                        if let Some(slot) = registry.resource_index(rid) {
                            match registry.resources[slot].kind {
                                ResourceKind::Stockpile => {
                                    let inc = amt * self.economy_multiplier.max(0.1);
                                    self.faction_resource_rates[fidx][slot] += inc;
                                    self.add_resource(self.units.faction[idx], slot, inc * dt);
                                }
                                ResourceKind::Balance => {
                                    self.faction_resource_caps[fidx][slot] += amt;
                                    self.faction_resource_rates[fidx][slot] += amt;
                                }
                                ResourceKind::Cap => {
                                    self.faction_resource_caps[fidx][slot] += amt;
                                }
                            }
                        }
                    }
                }
                if completed && !def.resource_upkeep.is_empty() {
                    for (rid, &amt) in &def.resource_upkeep {
                        if let Some(slot) = registry.resource_index(rid) {
                            match registry.resources[slot].kind {
                                ResourceKind::Stockpile => {
                                    self.faction_resource_rates[fidx][slot] -= amt;
                                    self.add_resource(self.units.faction[idx], slot, -amt * dt);
                                }
                                ResourceKind::Balance => {
                                    self.faction_resource_rates[fidx][slot] -= amt;
                                }
                                ResourceKind::Cap => {
                                    self.faction_resource_rates[fidx][slot] += amt;
                                }
                            }
                        }
                    }
                }
                // Count unit Cap usage from `extra_costs` (both live units AND queued units in factories!)
                if !def.extra_costs.is_empty() {
                    for (rid, &amt) in &def.extra_costs {
                        if let Some(slot) = registry.resource_index(rid) {
                            if registry.resources[slot].kind == ResourceKind::Cap {
                                self.faction_resource_rates[fidx][slot] += amt;
                            }
                        }
                    }
                }
                for &q_def_id in &self.units.build_queue[idx] {
                    let qdef = registry.get(q_def_id);
                    if !qdef.extra_costs.is_empty() {
                        for (rid, &amt) in &qdef.extra_costs {
                            if let Some(slot) = registry.resource_index(rid) {
                                if registry.resources[slot].kind == ResourceKind::Cap {
                                    self.faction_resource_rates[fidx][slot] += amt;
                                }
                            }
                        }
                    }
                }
            }

            // Veteran passive self-repair (from rules.toml!)
            if completed && self.units.rank[idx] > 0 {
                let max_hp = self.units.effective_max_hp(idx, def, registry);
                if self.units.hp[idx] < max_hp {
                    self.units.hp[idx] =
                        (self.units.hp[idx] + self.units.rank[idx] as f32 * vet_regen * dt)
                            .min(max_hp);
                }
            }

            // Active ability cooldown & temporary Buff expiration
            if idx < self.units.ability_cd.len() {
                if self.units.ability_cd[idx] > 0.0 {
                    self.units.ability_cd[idx] = (self.units.ability_cd[idx] - dt).max(0.0);
                }
                if self.units.buff_timer[idx] > 0.0 {
                    self.units.buff_timer[idx] -= dt;
                    if self.units.buff_timer[idx] <= 0.0 {
                        self.units.buff_timer[idx] = 0.0;
                        self.units.buff_speed_mult[idx] = 1.0;
                        self.units.buff_fire_rate_mult[idx] = 1.0;
                        self.units.buff_armor_bonus[idx] = 0.0;
                    }
                }
            }

            if self.units.shield_flash[idx] > 0.0 {
                self.units.shield_flash[idx] = (self.units.shield_flash[idx] - dt * 3.5).max(0.0);
            }
            if completed {
                if let Some(sh) = &def.shield {
                    if self.units.shield_delay[idx] > 0.0 {
                        self.units.shield_delay[idx] =
                            (self.units.shield_delay[idx] - dt).max(0.0);
                    } else if self.units.shield[idx] < sh.max_shield {
                        self.units.shield[idx] =
                            (self.units.shield[idx] + sh.regen_per_sec * dt).min(sh.max_shield);
                    }
                    if sh.aura_radius > 0.0 && self.units.shield[idx] > 1.0 {
                        self.shield_auras_scratch.push(ShieldAura {
                            unit_idx: idx,
                            faction: self.units.faction[idx],
                            pos: self.units.pos[idx],
                            radius_sq: sh.aura_radius * sh.aura_radius,
                        });
                    }
                }
            }

            if self.units.weapon_cd[idx] > 0.0 {
                self.units.weapon_cd[idx] = (self.units.weapon_cd[idx] - dt).max(0.0);
            }
            if self.units.pd_cd[idx] > 0.0 {
                self.units.pd_cd[idx] = (self.units.pd_cd[idx] - dt).max(0.0);
            }

            // Engineer Nano-Construction & Auto-Repair scan (using unit's own build_range!)
            if def.build_power > 0.0 {
                let my_pos = self.units.pos[idx];
                let my_fac = self.units.faction[idx];
                let work_r = def.build_range;
                let work_r2 = work_r * work_r;
                let mut best_build: Option<(usize, f32)> = None;
                let mut best_repair: Option<(usize, f32)> = None;

                self.unit_grid.query_radius(my_pos, work_r, |c_u32| {
                    let cidx = c_u32 as usize;
                    if cidx == idx || !self.units.alive[cidx] || !self.is_ally(self.units.faction[cidx], my_fac)
                    {
                        return;
                    }
                    let d2 = my_pos.distance_squared(self.units.pos[cidx]);
                    if d2 > work_r2 {
                        return;
                    }
                    if self.units.build_completion[cidx] < 0.99 {
                        if best_build.map_or(true, |(_, bd)| d2 < bd) {
                            best_build = Some((cidx, d2));
                        }
                    } else {
                        let cdef = registry.get(self.units.def_id[cidx]);
                        let max_hp = self.units.effective_max_hp(cidx, cdef, registry);
                        if self.units.hp[cidx] < max_hp - 1.0
                            && best_repair.map_or(true, |(_, bd)| d2 < bd)
                        {
                            best_repair = Some((cidx, d2));
                        }
                    }
                });

                if let Some((tidx, _)) = best_build {
                    nano_work.push((idx, tidx, def.build_power, false));
                } else if let Some((tidx, _)) = best_repair {
                    nano_work.push((idx, tidx, def.build_power, true));
                } else if self.units.order[idx] == OrderKind::Idle && self.tick % 10 == 0 {
                    // Auto-seek next unfinished allied building in a drag-placed row (sequential building!)
                    let mut next_site: Option<(usize, f32)> = None;
                    self.unit_grid.query_radius(my_pos, 720.0, |c_u32| {
                        let cidx = c_u32 as usize;
                        if cidx == idx
                            || !self.units.alive[cidx]
                            || !self.is_ally(self.units.faction[cidx], my_fac)
                        {
                            return;
                        }
                        if self.units.build_completion[cidx] < 0.99 {
                            let d2 = my_pos.distance_squared(self.units.pos[cidx]);
                            if next_site.map_or(true, |(_, bd)| d2 < bd) {
                                next_site = Some((cidx, d2));
                            }
                        }
                    });
                    if let Some((sidx, _)) = next_site {
                        let spos = self.units.pos[sidx];
                        let sdef = registry.get(self.units.def_id[sidx]);
                        let stand_off =
                            (def.build_range * 0.76).max(sdef.radius + def.radius + 18.0);
                        let dir = (my_pos - spos).normalize_or_zero();
                        let stop_pt = spos + dir * stand_off;
                        self.units.order[idx] = OrderKind::Move;
                        self.units.move_target[idx] = stop_pt;
                        if idx < self.units.move_flow_goal.len() {
                            self.units.move_flow_goal[idx] = stop_pt;
                        }
                    }
                }
            }

            // Auto-Repair Station scan (e.g. Repair Bay automatically repairs up to 2 damaged nearby allies!)
            if completed && def.auto_repair_rate > 0.0 && def.auto_repair_radius > 1.0 {
                let my_pos = self.units.pos[idx];
                let my_fac = self.units.faction[idx];
                let r = def.auto_repair_radius;
                let r2 = r * r;
                let mut best: [(Option<usize>, f32); 2] = [(None, f32::MAX), (None, f32::MAX)];
                self.unit_grid.query_radius(my_pos, r, |c_u32| {
                    let cidx = c_u32 as usize;
                    if cidx == idx
                        || !self.units.alive[cidx]
                        || self.units.build_completion[cidx] < 0.99
                        || !self.is_ally(self.units.faction[cidx], my_fac)
                    {
                        return;
                    }
                    let d2 = my_pos.distance_squared(self.units.pos[cidx]);
                    if d2 > r2 {
                        return;
                    }
                    let cdef = registry.get(self.units.def_id[cidx]);
                    let max_hp = self.units.effective_max_hp(cidx, cdef, registry);
                    if self.units.hp[cidx] >= max_hp - 1.0 {
                        return;
                    }
                    let missing_frac = self.units.hp[cidx] / max_hp.max(1.0);
                    let score = missing_frac * 200.0 + d2.sqrt() * 0.15;
                    if score < best[0].1 {
                        best[1] = best[0];
                        best[0] = (Some(cidx), score);
                    } else if score < best[1].1 {
                        best[1] = (Some(cidx), score);
                    }
                });
                for (opt_t, _) in best {
                    if let Some(tidx) = opt_t {
                        repair_bay_work.push((idx, tidx, def.auto_repair_rate));
                    }
                }
            }

            // Collect active factories so production ticks AFTER same-tick power efficiency is computed!
            if completed && !self.units.build_queue[idx].is_empty() {
                active_factories.push(idx);
            }
        }

        // Recompute per-faction Balance resource efficiency FIRST so factories use same-tick power state!
        self.faction_power_efficiency = [1.0; MAX_FACTIONS];
        for (slot, rdef) in registry.resources.iter().enumerate().take(MAX_RESOURCES) {
            if rdef.kind == ResourceKind::Balance {
                for f in 0..MAX_FACTIONS {
                    if self.faction_resource_rates[f][slot] < -0.01 {
                        self.faction_power_efficiency[f] = self.faction_power_efficiency[f]
                            .min(rdef.low_balance_penalty.clamp(0.15, 1.0));
                    }
                }
            }
        }

        // Advance active factory production queues with same-tick power efficiency!
        for idx in active_factories {
            let def = registry.get(self.units.def_id[idx]);
            let fidx = self.units.faction[idx].0 as usize;
            if let Some(&next_def_id) = self.units.build_queue[idx].front() {
                let prod_def = registry.get(next_def_id);
                let eff = if fidx < MAX_FACTIONS {
                    self.faction_power_efficiency[fidx]
                } else {
                    1.0
                };
                self.units.build_progress[idx] += dt * eff;
                if self.units.build_progress[idx] >= prod_def.build_time {
                    self.units.build_progress[idx] = 0.0;
                    self.units.build_queue[idx].pop_front();
                    let spawn_pos = self.nav_occ.find_nearest_passable(
                        &self.map,
                        self.units.pos[idx] + Vec2::new(def.radius + prod_def.radius + 10.0, 0.0),
                        prod_def.domain,
                    );
                    let has_rally = self
                        .units
                        .has_rally_point
                        .get(idx)
                        .copied()
                        .unwrap_or(false);
                    spawned_from_factories.push((
                        next_def_id,
                        self.units.faction[idx],
                        spawn_pos,
                        self.units.rally_point[idx],
                        has_rally,
                    ));
                }
            }
        }

        // Apply Engineer construction & repair + emit NanoBeam VFX (scales cleanly with engineer `build_power`!)
        for (eidx, tidx, power, is_repair) in nano_work {
            let tdef = registry.get(self.units.def_id[tidx]);
            if is_repair {
                let max_hp = self.units.effective_max_hp(tidx, tdef, registry);
                self.units.hp[tidx] = (self.units.hp[tidx] + power * 0.8 * dt).min(max_hp);
            } else {
                // Baseline combat_engineer `build_power` = 45.0 -> 1.0x speed; faster/slower engineers scale proportionally!
                let power_mult = (power / 45.0).max(0.2);
                let step = (dt * power_mult) / tdef.build_time.max(1.0);
                let prev = self.units.build_completion[tidx];
                let next = (prev + step).min(1.0);
                self.units.build_completion[tidx] = next;
                self.units.hp[tidx] =
                    (self.units.hp[tidx] + tdef.max_hp * (next - prev)).min(tdef.max_hp);
                if next >= 1.0 && prev < 1.0 {
                    if let Some(sh) = &tdef.shield {
                        self.units.shield[tidx] = sh.max_shield;
                    }
                    self.battle_alerts.push(BattleAlert {
                        faction: self.units.faction[tidx],
                        kind: BattleAlertKind::BuildingCompleted,
                        pos: self.units.pos[tidx],
                        def_id: self.units.def_id[tidx],
                    });
                    if self.script_engine.has_scripts() {
                        completed_buildings.push((
                            tdef.id.clone(),
                            self.units.faction[tidx],
                            self.units.pos[tidx],
                        ));
                    }
                }
            }
            if self.vfx_events.len() < 7500 {
                self.vfx_events.push(VfxEvent::NanoBeam {
                    from: self.units.pos[eidx],
                    to: self.units.pos[tidx],
                    is_repair,
                });
                if !is_repair && self.tick % 4 == 0 {
                    self.vfx_events.push(VfxEvent::NamedEffect {
                        pos: self.units.pos[tidx],
                        angle: 0.0,
                        def_id: self.units.def_id[tidx],
                        weapon_idx: 0,
                        slot: NamedEffectSlot::WeldSparks,
                        scale: 1.0,
                    });
                }
            }
        }

        // Apply Auto-Repair Station healing & dual emerald NanoBeams!
        for (bidx, tidx, rate) in repair_bay_work {
            if !self.units.alive[bidx] || !self.units.alive[tidx] {
                continue;
            }
            let tdef = registry.get(self.units.def_id[tidx]);
            let max_hp = self.units.effective_max_hp(tidx, tdef, registry);
            self.units.hp[tidx] = (self.units.hp[tidx] + rate * dt).min(max_hp);
            if self.vfx_events.len() < 7500 {
                self.vfx_events.push(VfxEvent::NanoBeam {
                    from: self.units.pos[bidx],
                    to: self.units.pos[tidx],
                    is_repair: true,
                });
            }
        }

        for (def_id, faction, spawn_pos, rally, has_rally) in spawned_from_factories {
            let heading = if has_rally {
                (rally - spawn_pos).to_angle()
            } else {
                0.0
            };
            let uid = self.units.spawn(def_id, registry, faction, spawn_pos, heading);
            let idx = uid.index as usize;
            if has_rally {
                self.units.order[idx] = OrderKind::AttackMove;
                self.units.move_target[idx] = rally;
                if idx < self.units.move_flow_goal.len() {
                    self.units.move_flow_goal[idx] = rally;
                }
            } else {
                // No custom rally point set: stay neatly parked right at the factory exit bay!
                self.units.order[idx] = OrderKind::Idle;
            }
            let fidx = faction.0 as usize;
            if fidx < MAX_FACTIONS {
                self.faction_stats[fidx].units_produced += 1;
            }
            let pdef = registry.get(def_id);
            self.telemetry.record_produced(
                self.tick,
                faction,
                def_id,
                &pdef.id,
                &pdef.display_name,
                pdef.cost,
                pdef.is_building,
                [spawn_pos.x, spawn_pos.y],
            );
            self.battle_alerts.push(BattleAlert {
                faction,
                kind: BattleAlertKind::UnitProduced,
                pos: spawn_pos,
                def_id,
            });
            if self.script_engine.has_scripts() {
                let dname = registry.get(def_id).id.clone();
                self.dispatch_script_hook(
                    "on_unit_spawned",
                    vec![
                        Dynamic::from(dname),
                        Dynamic::from(faction.0 as i64),
                        Dynamic::from(spawn_pos.x as f64),
                        Dynamic::from(spawn_pos.y as f64),
                    ],
                    registry,
                );
            }
        }
        for (bname, bfac, bpos) in completed_buildings {
            self.dispatch_script_hook(
                "on_building_completed",
                vec![
                    Dynamic::from(bname),
                    Dynamic::from(bfac.0 as i64),
                    Dynamic::from(bpos.x as f64),
                    Dynamic::from(bpos.y as f64),
                ],
                registry,
            );
        }
    }
}
