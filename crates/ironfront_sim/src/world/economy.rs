use glam::Vec2;
use ironfront_core::{FactionId, UnitDefId, MAX_FACTIONS};
use ironfront_data::DataRegistry;

use crate::events::{BattleAlert, BattleAlertKind, NamedEffectSlot, VfxEvent};

use super::{OrderKind, ShieldAura, SimWorld};

impl SimWorld {
    pub(super) fn update_economy_engineers_and_shields(&mut self, registry: &DataRegistry, dt: f32) {
        self.faction_income = [0.0; MAX_FACTIONS];
        self.shield_auras_scratch.clear();
        let mut spawned_from_factories: Vec<(UnitDefId, FactionId, Vec2, Vec2)> = Vec::new();
        let mut nano_work: Vec<(usize, usize, f32, bool)> = Vec::new();

        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            let completed = self.units.build_completion[idx] >= 0.99;
            let fidx = self.units.faction[idx].0 as usize;

            if completed && def.income_per_sec > 0.0 && fidx < self.faction_credits.len() {
                let inc = def.income_per_sec * self.economy_multiplier.max(0.1);
                self.faction_income[fidx] += inc;
                self.faction_credits[fidx] += inc * dt;
                self.faction_stats[fidx].credits_earned += (inc * dt) as f64;
            }

            // Veteran passive self-repair (+2.5 HP/s per rank)
            if completed && self.units.rank[idx] > 0 {
                let max_hp = self.units.effective_max_hp(idx, def);
                if self.units.hp[idx] < max_hp {
                    self.units.hp[idx] =
                        (self.units.hp[idx] + self.units.rank[idx] as f32 * 2.5 * dt).min(max_hp);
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
                        let max_hp = self.units.effective_max_hp(cidx, cdef);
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
                    }
                }
            }

            // Factory production queue (only when building is completed!)
            if completed {
                if let Some(&next_def_id) = self.units.build_queue[idx].front() {
                    let prod_def = registry.get(next_def_id);
                    self.units.build_progress[idx] += dt;
                    if self.units.build_progress[idx] >= prod_def.build_time {
                        self.units.build_progress[idx] = 0.0;
                        self.units.build_queue[idx].pop_front();
                        let spawn_pos = self.map.find_nearest_passable(
                            self.units.pos[idx]
                                + Vec2::new(def.radius + prod_def.radius + 8.0, 0.0),
                            prod_def.domain,
                        );
                        spawned_from_factories.push((
                            next_def_id,
                            self.units.faction[idx],
                            spawn_pos,
                            self.units.rally_point[idx],
                        ));
                    }
                }
            }
        }

        // Apply Engineer construction & repair + emit NanoBeam VFX
        for (eidx, tidx, power, is_repair) in nano_work {
            let tdef = registry.get(self.units.def_id[tidx]);
            if is_repair {
                let max_hp = self.units.effective_max_hp(tidx, tdef);
                self.units.hp[tidx] = (self.units.hp[tidx] + power * 0.8 * dt).min(max_hp);
            } else {
                let step = dt / tdef.build_time.max(1.0);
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

        for (def_id, faction, spawn_pos, rally) in spawned_from_factories {
            let heading = (rally - spawn_pos).to_angle();
            let uid = self.units.spawn(def_id, registry, faction, spawn_pos, heading);
            let idx = uid.index as usize;
            self.units.order[idx] = OrderKind::AttackMove;
            self.units.move_target[idx] = rally;
            let fidx = faction.0 as usize;
            if fidx < MAX_FACTIONS {
                self.faction_stats[fidx].units_produced += 1;
            }
            self.battle_alerts.push(BattleAlert {
                faction,
                kind: BattleAlertKind::UnitProduced,
                pos: spawn_pos,
                def_id,
            });
        }
    }

}
