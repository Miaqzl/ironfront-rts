use glam::Vec2;
use ironfront_core::{FactionId, UnitId, MAX_FACTIONS};
use ironfront_data::{AmmoCategory, DataRegistry};

use crate::events::VfxEvent;

use super::SimWorld;

impl SimWorld {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_damage(
        &mut self,
        target_idx: usize,
        src_faction: FactionId,
        attacker_id: UnitId,
        raw_damage: f32,
        armor_pen: f32,
        shield_pierce: f32,
        ammo_category: AmmoCategory,
        registry: &DataRegistry,
    ) {
        if !self.units.alive[target_idx] {
            return;
        }
        let target_faction = self.units.faction[target_idx];
        let target_pos = self.units.pos[target_idx];
        let target_armor_class = registry.get(self.units.def_id[target_idx]).armor_class;
        let class_mult = registry
            .rules
            .combat
            .damage_vs_armor
            .multiplier(ammo_category, target_armor_class);
        let scaled_damage = raw_damage * class_mult;
        let pierce_frac = shield_pierce.clamp(0.0, 1.0);
        let piercing_dmg = scaled_damage * pierce_frac;
        let mut shieldable = scaled_damage - piercing_dmg;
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
                AmmoCategory::Artillery,
                registry,
            );
        }
    }
}
