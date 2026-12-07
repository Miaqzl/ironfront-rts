use ironfront_core::{FactionId, MAX_FACTIONS, MAX_RESOURCES};
use ironfront_data::{DataRegistry, ResourceKind, UnitDef};
use rhai::Dynamic;
use rustc_hash::FxHashMap;

use crate::events::VfxEvent;
use crate::script::{ModCustomAlert, ModUiRuntime, ScriptEffect, ScriptWorldSnapshot};

use super::{MatchOutcome, SimWorld};

impl SimWorld {
    /// Initialize multi-resource starting balances & compile all active Mod Rhai scripts!
    pub fn init_mod_runtime(&mut self, registry: &DataRegistry) {
        for f in 0..MAX_FACTIONS {
            self.faction_resources[f][0] = self.faction_credits[f];
            for (slot, rdef) in registry.resources.iter().enumerate().take(MAX_RESOURCES) {
                if slot > 0 {
                    self.faction_resources[f][slot] = rdef.starting_amount;
                }
            }
        }
        self.mod_ui = ModUiRuntime::default();
        self.script_engine.load_from_registry(registry);
    }

    #[inline]
    pub fn resource_amount(&self, faction: FactionId, slot: usize) -> f32 {
        let f = faction.0 as usize;
        if f >= MAX_FACTIONS || slot >= MAX_RESOURCES {
            return 0.0;
        }
        if slot == 0 {
            self.faction_credits[f]
        } else {
            self.faction_resources[f][slot]
        }
    }

    #[inline]
    pub fn add_resource(&mut self, faction: FactionId, slot: usize, delta: f32) {
        let f = faction.0 as usize;
        if f >= MAX_FACTIONS || slot >= MAX_RESOURCES {
            return;
        }
        if slot == 0 {
            self.faction_credits[f] = (self.faction_credits[f] + delta).max(0.0);
            self.faction_resources[f][0] = self.faction_credits[f];
        } else {
            self.faction_resources[f][slot] = (self.faction_resources[f][slot] + delta).max(0.0);
        }
    }

    /// Check if `faction` can afford `def` across base `credits` AND all Mod `extra_costs` (Stockpile & Cap!).
    pub fn can_afford_unit(&self, faction: FactionId, def: &UnitDef, registry: &DataRegistry) -> bool {
        let f = faction.0 as usize;
        if f >= MAX_FACTIONS || self.faction_credits[f] < def.cost {
            return false;
        }
        for (res_id, &amt) in &def.extra_costs {
            let Some(slot) = registry.resource_index(res_id) else {
                continue;
            };
            let rdef = &registry.resources[slot];
            match rdef.kind {
                ResourceKind::Stockpile => {
                    if self.resource_amount(faction, slot) < amt {
                        return false;
                    }
                }
                ResourceKind::Cap => {
                    let used = self.faction_resource_rates[f][slot];
                    let cap = self.faction_resource_caps[f][slot];
                    if used + amt > cap + 0.01 {
                        return false;
                    }
                }
                ResourceKind::Balance => {}
            }
        }
        true
    }

    /// Spend base `credits`, Stockpile `extra_costs`, and reserve Cap usage immediately so same-tick queuing cannot overflow Cap!
    pub fn spend_for_unit(&mut self, faction: FactionId, def: &UnitDef, registry: &DataRegistry) {
        let f = faction.0 as usize;
        if f >= MAX_FACTIONS {
            return;
        }
        self.faction_credits[f] = (self.faction_credits[f] - def.cost).max(0.0);
        self.faction_resources[f][0] = self.faction_credits[f];
        self.faction_stats[f].credits_spent += def.cost as f64;
        for (res_id, &amt) in &def.extra_costs {
            if let Some(slot) = registry.resource_index(res_id) {
                match registry.resources[slot].kind {
                    ResourceKind::Stockpile => {
                        self.add_resource(faction, slot, -amt);
                    }
                    ResourceKind::Cap => {
                        self.faction_resource_rates[f][slot] += amt;
                    }
                    ResourceKind::Balance => {}
                }
            }
        }
    }

    /// Refund base `credits`, Stockpile `extra_costs`, and release Cap reservation when cancelling production or selling a building!
    pub fn refund_unit_resources(
        &mut self,
        faction: FactionId,
        def: &UnitDef,
        ratio: f32,
        release_cap: bool,
        registry: &DataRegistry,
    ) {
        let f = faction.0 as usize;
        if f >= MAX_FACTIONS {
            return;
        }
        let r = ratio.clamp(0.0, 1.0);
        let credit_refund = def.cost * r;
        self.add_resource(faction, 0, credit_refund);
        self.faction_stats[f].credits_spent =
            (self.faction_stats[f].credits_spent - credit_refund as f64).max(0.0);
        for (res_id, &amt) in &def.extra_costs {
            if let Some(slot) = registry.resource_index(res_id) {
                match registry.resources[slot].kind {
                    ResourceKind::Stockpile => {
                        self.add_resource(faction, slot, amt * r);
                    }
                    ResourceKind::Cap if release_cap => {
                        self.faction_resource_rates[f][slot] =
                            (self.faction_resource_rates[f][slot] - amt).max(0.0);
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn build_script_snapshot(&self, registry: &DataRegistry) -> ScriptWorldSnapshot {
        let mut resources = self.faction_resources;
        for f in 0..MAX_FACTIONS {
            resources[f][0] = self.faction_credits[f];
        }
        let mut unit_counts: FxHashMap<(u8, String), i64> = FxHashMap::default();
        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let key = (
                self.units.faction[idx].0,
                registry.get(self.units.def_id[idx]).id.clone(),
            );
            *unit_counts.entry(key).or_insert(0) += 1;
        }
        ScriptWorldSnapshot {
            tick: self.tick,
            world_width: self.map.world_width(),
            world_height: self.map.world_height(),
            resources,
            resource_names: registry.resources.iter().map(|r| r.id.clone()).collect(),
            unit_counts,
            faction_spawns: self.map.spawn_points,
        }
    }

    pub fn dispatch_script_hook(
        &mut self,
        fn_name: &str,
        args: Vec<Dynamic>,
        registry: &DataRegistry,
    ) {
        if !self.script_engine.has_scripts() {
            return;
        }
        let snap = self.build_script_snapshot(registry);
        let mut rng = self.rng;
        let effects = self.script_engine.invoke_hook(fn_name, args, snap, &mut rng);
        self.rng = rng;
        self.apply_script_effects(effects, registry);
    }

    pub(super) fn apply_script_effects(
        &mut self,
        effects: Vec<ScriptEffect>,
        registry: &DataRegistry,
    ) {
        for eff in effects {
            match eff {
                ScriptEffect::AddResource {
                    faction,
                    res_id,
                    amount,
                } => {
                    if let Some(slot) = registry.resource_index(&res_id) {
                        self.add_resource(faction, slot, amount);
                    }
                }
                ScriptEffect::SpendResource {
                    faction,
                    res_id,
                    amount,
                } => {
                    if let Some(slot) = registry.resource_index(&res_id) {
                        self.add_resource(faction, slot, -amount);
                    }
                }
                ScriptEffect::SpawnUnit {
                    def_name,
                    faction,
                    pos,
                } => {
                    if let Some(def_id) = registry.find_id(&def_name) {
                        let def = registry.get(def_id);
                        let p = self.nav_occ.find_nearest_passable(&self.map, pos, def.domain);
                        self.units.spawn(def_id, registry, faction, p, 0.0);
                        if def.is_building {
                            self.nav_dirty = true;
                        }
                    }
                }
                ScriptEffect::DealAreaDamage {
                    src_faction,
                    pos,
                    radius,
                    damage,
                    armor_pen,
                } => {
                    self.deal_script_area_damage(src_faction, pos, radius, damage, armor_pen, registry);
                }
                ScriptEffect::SpawnExplosion { pos, radius } => {
                    if self.vfx_events.len() < 7800 {
                        let on_water = self.map.terrain_at_world(pos).is_water();
                        self.vfx_events.push(VfxEvent::Explosion {
                            pos,
                            radius,
                            on_water,
                        });
                    }
                }
                ScriptEffect::PushAlert {
                    faction,
                    message,
                    pos,
                } => {
                    self.mod_ui.pending_alerts.push(ModCustomAlert {
                        faction,
                        message,
                        pos,
                    });
                }
                ScriptEffect::DeclareVictory { winning_team } => {
                    self.match_outcome = MatchOutcome::Victory { winning_team };
                }
                ScriptEffect::SetTimer {
                    id,
                    seconds,
                    repeat,
                } => {
                    self.script_engine.upsert_timer(id, seconds, repeat);
                }
                ScriptEffect::UiSetPanelVisible { panel_id, visible } => {
                    self.mod_ui.panel_visible.insert(panel_id, visible);
                }
                ScriptEffect::UiSetText {
                    panel_id,
                    widget_id,
                    text,
                } => {
                    self.mod_ui
                        .widget_text
                        .insert(format!("{panel_id}:{widget_id}"), text);
                }
                ScriptEffect::UiSetProgress {
                    panel_id,
                    widget_id,
                    value,
                } => {
                    self.mod_ui
                        .widget_progress
                        .insert(format!("{panel_id}:{widget_id}"), value);
                }
                ScriptEffect::UiSetVisible {
                    panel_id,
                    widget_id,
                    visible,
                } => {
                    self.mod_ui
                        .widget_visible
                        .insert(format!("{panel_id}:{widget_id}"), visible);
                }
                ScriptEffect::UiShowToast { text, seconds } => {
                    self.mod_ui.toasts.push((text, seconds));
                    if self.mod_ui.toasts.len() > 4 {
                        self.mod_ui.toasts.remove(0);
                    }
                }
            }
        }
    }

}
