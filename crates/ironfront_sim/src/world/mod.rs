pub mod commands;
pub mod economy;
pub mod persistence;
pub mod projectiles;
pub mod steering;
pub mod units;

pub use persistence::*;
pub use units::*;

use glam::Vec2;
use ironfront_core::{
    ElevationTier, FactionId, FastRng, FlightState, MapGenConfig, MapPreset, MovementDomain,
    SimCommand, StartingForcePreset, UnitDefId, UnitId, MAX_FACTIONS, MAX_RESOURCES,
};
use ironfront_data::{
    AmmoCategory, DataRegistry, ImpactStyle, ProjectileKind, ResourceKind, TrailStyle, UnitDef,
    VictoryMode,
};
use rhai::Dynamic;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::bot_api::{build_bot_observation, BotController, BotProfile, BuiltinTacticalBot};
use crate::events::{BattleAlert, VfxEvent};
use crate::fog::FogGrid;
use crate::map::GameMap;
use crate::nav::{FlowFieldCache, FlowRequest, NavOccupancy};
use crate::report::MatchTelemetry;
use crate::script::{
    ModCustomAlert, ModScriptEngine, ModUiRuntime, ScriptEffect, ScriptWorldSnapshot,
};
use crate::spatial::SpatialHashGrid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Projectile {
    pub alive: bool,
    pub faction: FactionId,
    pub source_unit: UnitId,
    #[serde(default)]
    pub source_def: UnitDefId,
    #[serde(default)]
    pub weapon_idx: u8,
    pub pos: Vec2,
    pub prev_pos: Vec2,
    pub vel: Vec2,
    pub target_pos: Vec2,
    pub target_unit: UnitId,
    pub speed: f32,
    #[serde(default)]
    pub max_speed: f32,
    #[serde(default)]
    pub accel: f32,
    #[serde(default = "default_proj_turn_rate")]
    pub turn_rate: f32,
    pub damage: f32,
    pub armor_pen: f32,
    pub shield_pierce: f32,
    pub splash_radius: f32,
    pub kind: ProjectileKind,
    #[serde(default)]
    pub category: AmmoCategory,
    #[serde(default)]
    pub trail_style: TrailStyle,
    #[serde(default)]
    pub impact_style: ImpactStyle,
    #[serde(default)]
    pub pierce_remaining: u8,
    #[serde(default)]
    pub last_pierced_unit: UnitId,
    pub visual_size: [f32; 2],
    pub interceptable: bool,
    pub can_hit_air: bool,
    pub can_hit_submerged: bool,
    pub ballistic_arc: f32,
    pub total_flight_time: f32,
    pub elapsed_flight: f32,
    pub height: f32,
    pub life: f32,
}

fn default_proj_turn_rate() -> f32 {
    7.5
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct UnitDecision {
    desired_vel: Vec2,
    desired_heading: f32,
    desired_turret: f32,
    fire_target: Option<(usize, Vec2)>,
    arrived: bool,
    patrol_flip: bool,
    unreachable: bool,
    wants_airborne: bool,
    need_flow: Option<FlowRequest>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ShieldAura {
    unit_idx: usize,
    faction: FactionId,
    pos: Vec2,
    radius_sq: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactionMatchStats {
    pub active: bool,
    pub units_produced: u32,
    pub units_lost: u32,
    pub units_killed: u32,
    pub buildings_built: u32,
    pub buildings_lost: u32,
    pub damage_dealt: f64,
    pub credits_earned: f64,
    pub credits_spent: f64,
    pub pd_intercepts: u32,
    pub eliminated_at_tick: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MatchOutcome {
    #[default]
    Ongoing,
    PlayerDefeated,
    Victory {
        winning_team: u8,
    },
    Draw,
}

#[derive(Debug, Clone, Default)]
pub struct SimMetrics {
    pub unit_count: usize,
    pub projectile_count: usize,
    pub last_tick_ms: f32,
    pub interceptions_total: u64,
    pub units_destroyed_total: u64,
}

pub struct SimWorld {
    pub tick: u64,
    pub map: GameMap,
    pub fog: FogGrid,
    pub units: UnitStore,
    pub projectiles: Vec<Projectile>,
    pub vfx_events: Vec<VfxEvent>,
    pub battle_alerts: Vec<BattleAlert>,
    pub(super) last_attack_alert_tick: [u64; MAX_FACTIONS],
    pub unit_grid: SpatialHashGrid,
    pub proj_grid: SpatialHashGrid,
    pub nav_occ: NavOccupancy,
    pub nav_dirty: bool,
    pub flow_fields: FlowFieldCache,
    pub faction_credits: [f32; MAX_FACTIONS],
    pub faction_income: [f32; MAX_FACTIONS],
    /// Multi-resource economy storage (slot 0 mirrors `faction_credits`; slots 1..7 are Mod-defined resources!).
    pub faction_resources: [[f32; MAX_RESOURCES]; MAX_FACTIONS],
    /// Per-resource rates/balances (Stockpile = income/sec, Balance = net MW, Cap = used pop).
    pub faction_resource_rates: [[f32; MAX_RESOURCES]; MAX_FACTIONS],
    /// Per-resource capacity/gross output (Cap = max pop, Balance = total produced MW).
    pub faction_resource_caps: [[f32; MAX_RESOURCES]; MAX_FACTIONS],
    /// Power/balance efficiency multiplier (1.0 normal, <1.0 when a Balance resource is in deficit).
    pub faction_power_efficiency: [f32; MAX_FACTIONS],
    /// Remaining extractable reserves per strategic mineral vein when `rules.economy.vein_finite_reserves > 0`.
    pub vein_reserves: Vec<f32>,
    /// Dynamic runtime state for declarative Mod UI panels & scripted toasts/alerts.
    pub mod_ui: ModUiRuntime,
    /// Sandboxed Rhai event scripting engine (zero per-unit overhead; fires only on discrete events!).
    pub script_engine: ModScriptEngine,
    /// Team assignment per faction (same team number = allies with shared vision & friendly-fire immunity).
    pub faction_teams: [u8; MAX_FACTIONS],
    /// Match-level rule: share Fog-of-War vision with allied teammates.
    pub shared_ally_vision: bool,
    /// Match-level rule: allow player/allies to select & command allied faction units.
    pub shared_ally_control: bool,
    /// Match-level rule: economy income multiplier (0.5x .. 5.0x).
    pub economy_multiplier: f32,
    /// Which faction is controlled by the local human player (None = pure Bot spectator match).
    pub human_faction: Option<FactionId>,
    pub faction_stats: [FactionMatchStats; MAX_FACTIONS],
    pub telemetry: MatchTelemetry,
    pub match_outcome: MatchOutcome,
    /// Match setup header for lossless Save/Load & Deterministic Replays.
    pub init_config: ReplayInitConfig,
    /// Timestamped command log recorded every tick for deterministic Replay export.
    pub replay_log: Vec<(u64, SimCommand)>,
    /// True during live matches; false during Replay playback.
    pub record_replay: bool,
    pub bots: [Option<Box<dyn BotController>>; MAX_FACTIONS],
    pub metrics: SimMetrics,
    pub(super) rng: FastRng,
    pub(super) decisions_scratch: Vec<UnitDecision>,
    pub(super) shield_auras_scratch: Vec<ShieldAura>,
    pub(super) bot_cmd_scratch: Vec<SimCommand>,
}

impl SimWorld {
    pub fn new(map_width: usize, map_height: usize, seed: u64) -> Self {
        Self::new_with_preset(map_width, map_height, seed, MapPreset::ArchipelagoStrait)
    }

    pub fn new_with_preset(
        map_width: usize,
        map_height: usize,
        seed: u64,
        preset: MapPreset,
    ) -> Self {
        Self::new_with_config(MapGenConfig {
            width: map_width,
            height: map_height,
            seed,
            preset,
            ..Default::default()
        })
    }

    pub fn new_with_config(cfg: MapGenConfig) -> Self {
        let map = GameMap::generate_with_config(cfg.clone());
        let mw = map.width;
        let mh = map.height;
        let ww = map.world_width();
        let wh = map.world_height();
        let fog = FogGrid::new(ww, wh, mw / 2, mh / 2);
        let mut bots: [Option<Box<dyn BotController>>; MAX_FACTIONS] =
            std::array::from_fn(|_| None);
        bots[1] = Some(Box::new(BuiltinTacticalBot::new(BotProfile::BalancedCommander)));
        Self {
            tick: 0,
            map,
            fog,
            units: UnitStore::with_capacity(16_384),
            projectiles: Vec::with_capacity(8_192),
            vfx_events: Vec::with_capacity(8_192),
            battle_alerts: Vec::with_capacity(64),
            last_attack_alert_tick: [0; MAX_FACTIONS],
            unit_grid: SpatialHashGrid::new(ww, wh, 64.0),
            proj_grid: SpatialHashGrid::new(ww, wh, 64.0),
            nav_occ: NavOccupancy::new(mw, mh),
            nav_dirty: true,
            flow_fields: FlowFieldCache::new(96),
            faction_credits: [2500.0; MAX_FACTIONS],
            faction_income: [0.0; MAX_FACTIONS],
            faction_resources: {
                let mut r = [[0.0; MAX_RESOURCES]; MAX_FACTIONS];
                for row in &mut r {
                    row[0] = 2500.0;
                }
                r
            },
            faction_resource_rates: [[0.0; MAX_RESOURCES]; MAX_FACTIONS],
            faction_resource_caps: [[0.0; MAX_RESOURCES]; MAX_FACTIONS],
            faction_power_efficiency: [1.0; MAX_FACTIONS],
            vein_reserves: Vec::new(),
            mod_ui: ModUiRuntime::default(),
            script_engine: ModScriptEngine::new(),
            faction_teams: std::array::from_fn(|i| i as u8),
            shared_ally_vision: true,
            shared_ally_control: false,
            economy_multiplier: 1.0,
            human_faction: Some(FactionId::PLAYER),
            faction_stats: std::array::from_fn(|_| FactionMatchStats::default()),
            telemetry: MatchTelemetry::default(),
            match_outcome: MatchOutcome::Ongoing,
            init_config: ReplayInitConfig {
                map_cfg: cfg.clone(),
                ..Default::default()
            },
            replay_log: Vec::with_capacity(1024),
            record_replay: true,
            bots,
            metrics: SimMetrics::default(),
            rng: FastRng::new(cfg.seed ^ 0x517C_C1B7_2722_0A95),
            decisions_scratch: Vec::with_capacity(16_384),
            shield_auras_scratch: Vec::with_capacity(128),
            bot_cmd_scratch: Vec::with_capacity(64),
        }
    }

    #[inline]
    pub fn is_ally(&self, a: FactionId, b: FactionId) -> bool {
        if a == b {
            return true;
        }
        let ai = a.0 as usize;
        let bi = b.0 as usize;
        ai < MAX_FACTIONS && bi < MAX_FACTIONS && self.faction_teams[ai] == self.faction_teams[bi]
    }

    #[inline]
    pub fn is_enemy(&self, a: FactionId, b: FactionId) -> bool {
        !self.is_ally(a, b)
    }

    #[inline]
    pub fn can_control(&self, controller: FactionId, unit_faction: FactionId) -> bool {
        controller == unit_faction
            || (self.shared_ally_control && self.is_ally(controller, unit_faction))
    }

    /// Spawn any number of factions (2..=10) symmetrically around the map with custom team alliances!
    pub fn setup_match(&mut self, registry: &DataRegistry, active_factions: &[(FactionId, u8)]) {
        self.setup_match_with_preset(
            registry,
            active_factions,
            StartingForcePreset::StandardBase,
            Some(FactionId::PLAYER),
        );
    }

    pub fn setup_match_with_preset(
        &mut self,
        registry: &DataRegistry,
        active_factions: &[(FactionId, u8)],
        start_preset: StartingForcePreset,
        human_faction: Option<FactionId>,
    ) {
        self.human_faction = human_faction;
        self.match_outcome = MatchOutcome::Ongoing;
        self.faction_stats = std::array::from_fn(|_| FactionMatchStats::default());
        self.telemetry.reset(registry.len());
        let ww = self.map.world_width();
        let wh = self.map.world_height();
        let center = Vec2::new(ww * 0.5, wh * 0.5);

        for (slot, &(faction, team)) in active_factions.iter().enumerate() {
            if (faction.0 as usize) < MAX_FACTIONS {
                self.faction_teams[faction.0 as usize] = team;
                self.faction_stats[faction.0 as usize].active = true;
            }
            let origin = self.map.spawn_points[slot.min(MAX_FACTIONS - 1)];
            let dir = if origin.x <= center.x { 1.0 } else { -1.0 };
            self.spawn_starter_base(registry, faction, origin, dir, start_preset);
        }
        self.update_fog(registry);
        self.nav_occ.rebuild(&self.map, &self.units, registry);
        self.nav_dirty = false;
        let vein_cap = registry.rules.economy.vein_finite_reserves.max(0.0);
        self.vein_reserves = if vein_cap > 0.0 {
            vec![vein_cap; self.map.resource_nodes.len()]
        } else {
            Vec::new()
        };
        self.init_mod_runtime(registry);
        self.init_config.active_mods = registry.active_mods.iter().map(|m| m.id.clone()).collect();
    }

    pub fn set_bot(&mut self, faction: FactionId, bot: Option<Box<dyn BotController>>) {
        let idx = faction.0 as usize;
        if idx < self.bots.len() {
            self.bots[idx] = bot;
        }
    }

    #[inline]
    pub fn credits(&self, faction: FactionId) -> f32 {
        self.faction_credits.get(faction.0 as usize).copied().unwrap_or(0.0)
    }

    #[inline]
    pub fn income(&self, faction: FactionId) -> f32 {
        self.faction_income.get(faction.0 as usize).copied().unwrap_or(0.0)
    }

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

    pub fn setup_default_skirmish(&mut self, registry: &DataRegistry) {
        self.setup_match_with_preset(
            registry,
            &[(FactionId::PLAYER, 0), (FactionId::ENEMY, 1)],
            StartingForcePreset::StandardBase,
            Some(FactionId::PLAYER),
        );
    }

    fn spawn_starter_base(
        &mut self,
        registry: &DataRegistry,
        faction: FactionId,
        origin: Vec2,
        dir: f32,
        preset: StartingForcePreset,
    ) {
        let spawn_named = |this: &mut Self, name: &str, offset: Vec2| {
            if let Some(id) = registry.find_id(name) {
                let def = registry.get(id);
                let desired = origin + offset * dir;
                let pos = if def.requires_resource_node {
                    // Snap starter extractors directly onto the nearest unoccupied strategic mineral vein!
                    let mut best_vein: Option<(Vec2, f32)> = None;
                    for &vn in &this.map.resource_nodes {
                        let occupied = (0..this.units.len()).any(|bi| {
                            this.units.alive[bi]
                                && registry.get(this.units.def_id[bi]).is_building
                                && this.units.pos[bi].distance_squared(vn) < 40.0 * 40.0
                        });
                        if !occupied {
                            let d2 = vn.distance_squared(origin);
                            if best_vein.map_or(true, |(_, bd)| d2 < bd) {
                                best_vein = Some((vn, d2));
                            }
                        }
                    }
                    best_vein
                        .map(|(p, _)| p)
                        .unwrap_or_else(|| this.map.find_nearest_passable(desired, def.domain))
                } else {
                    this.map.find_nearest_passable(desired, def.domain)
                };
                let heading = if def.is_building {
                    0.0
                } else if dir > 0.0 {
                    0.78
                } else {
                    -2.35
                };
                this.units.spawn(id, registry, faction, pos, heading);
            }
        };

        let su = &registry.rules.starter_units;
        spawn_named(self, &su.hq, Vec2::new(0.0, 0.0));
        match preset {
            StartingForcePreset::StandardBase => {
                spawn_named(self, &su.builder, Vec2::new(72.0, 48.0));
                return;
            }
            StartingForcePreset::BaseAndExtractors => {
                spawn_named(self, &su.extractor, Vec2::new(-90.0, 50.0));
                spawn_named(self, &su.extractor, Vec2::new(50.0, -90.0));
                spawn_named(self, &su.builder, Vec2::new(72.0, 48.0));
                spawn_named(self, &su.builder, Vec2::new(48.0, 72.0));
                return;
            }
            StartingForcePreset::SkirmishForce => {
                spawn_named(self, &su.extractor, Vec2::new(-90.0, 50.0));
                spawn_named(self, &su.extractor, Vec2::new(50.0, -90.0));
                spawn_named(self, &su.land_factory, Vec2::new(112.0, 24.0));
                spawn_named(self, &su.builder, Vec2::new(72.0, 64.0));
                spawn_named(self, &su.builder, Vec2::new(40.0, 88.0));
                for (i, u) in su.skirmish_squad.iter().enumerate() {
                    let off = Vec2::new(180.0 + (i % 3) as f32 * 36.0, 40.0 + (i / 3) as f32 * 38.0);
                    spawn_named(self, u, off);
                }
                return;
            }
            StartingForcePreset::SandboxShowcase => {}
        }

        spawn_named(self, &su.extractor, Vec2::new(-90.0, 50.0));
        spawn_named(self, &su.extractor, Vec2::new(50.0, -90.0));
        spawn_named(self, &su.land_factory, Vec2::new(110.0, 20.0));
        spawn_named(self, "airfield", Vec2::new(20.0, 120.0));

        spawn_named(self, "turret_autocannon", Vec2::new(175.0, 85.0));
        spawn_named(self, "turret_sam", Vec2::new(85.0, 175.0));
        spawn_named(self, "turret_point_defense", Vec2::new(150.0, 150.0));
        spawn_named(self, "turret_railgun", Vec2::new(210.0, 180.0));
        spawn_named(self, "shield_generator", Vec2::new(135.0, 125.0));

        let water_hint = origin + Vec2::new(520.0, 520.0) * dir;
        let sea_pos = self.map.find_nearest_passable(water_hint, MovementDomain::Sea);
        if self.map.terrain_at_world(sea_pos).is_water() {
            if let Some(id) = registry.find_id("naval_shipyard") {
                self.units.spawn(id, registry, faction, sea_pos, 0.0);
            }
            for (i, ship) in [
                "naval_engineer",
                "patrol_gunboat",
                "patrol_gunboat",
                "missile_destroyer",
                "attack_submarine",
                "heavy_battleship",
                "aegis_cruiser",
            ]
            .iter()
            .enumerate()
            {
                if let Some(id) = registry.find_id(ship) {
                    let offset =
                        Vec2::new(((i % 3) as f32 - 1.0) * 60.0, (i / 3) as f32 * 60.0 + 60.0)
                            * dir;
                    let p = self.map.find_nearest_passable(sea_pos + offset, MovementDomain::Sea);
                    self.units.spawn(id, registry, faction, p, if dir > 0.0 { 0.78 } else { -2.35 });
                }
            }
        }

        let land_units = [
            "combat_engineer",
            "shock_trooper",
            "shock_trooper",
            "shock_trooper",
            "scout_buggy",
            "scout_buggy",
            "main_battle_tank",
            "main_battle_tank",
            "rocket_artillery",
            "aegis_mech",
        ];
        for (i, u) in land_units.iter().enumerate() {
            let off = Vec2::new(220.0 + (i % 5) as f32 * 36.0, 40.0 + (i / 5) as f32 * 40.0);
            spawn_named(self, u, off);
        }

        let air_units = [
            "interceptor",
            "interceptor",
            "assault_gunship",
            "heavy_bomber",
            "shield_frigate",
            "flying_fortress",
        ];
        for (i, u) in air_units.iter().enumerate() {
            let off = Vec2::new(60.0 + (i % 3) as f32 * 56.0, 220.0 + (i / 3) as f32 * 56.0);
            spawn_named(self, u, off);
        }
    }


    pub fn spawn_stress_army(
        &mut self,
        registry: &DataRegistry,
        faction: FactionId,
        center: Vec2,
        count: usize,
        spread: f32,
    ) {
        let land_ids: Vec<UnitDefId> = [
            "shock_trooper",
            "scout_buggy",
            "main_battle_tank",
            "rocket_artillery",
            "aegis_mech",
        ]
        .iter()
        .filter_map(|n| registry.find_id(n))
        .collect();

        let sea_ids: Vec<UnitDefId> = [
            "patrol_gunboat",
            "missile_destroyer",
            "attack_submarine",
            "heavy_battleship",
            "aegis_cruiser",
        ]
        .iter()
        .filter_map(|n| registry.find_id(n))
        .collect();

        let air_ids: Vec<UnitDefId> = [
            "interceptor",
            "assault_gunship",
            "heavy_bomber",
            "shield_frigate",
            "flying_fortress",
        ]
        .iter()
        .filter_map(|n| registry.find_id(n))
        .collect();

        let ww = self.map.world_width() - 64.0;
        let wh = self.map.world_height() - 64.0;
        let enemy_center = Vec2::new(ww, wh) - center;

        for i in 0..count {
            let rx = self.rng.range_f32(-spread, spread);
            let ry = self.rng.range_f32(-spread, spread);
            let pos = Vec2::new((center.x + rx).clamp(64.0, ww), (center.y + ry).clamp(64.0, wh));
            let terrain = self.map.terrain_at_world(pos);

            let def_id = if i % 5 == 0 && !air_ids.is_empty() {
                air_ids[i % air_ids.len()]
            } else if terrain.is_water() && !sea_ids.is_empty() {
                sea_ids[i % sea_ids.len()]
            } else if terrain.is_passable(MovementDomain::Land) && !land_ids.is_empty() {
                land_ids[i % land_ids.len()]
            } else if !air_ids.is_empty() {
                air_ids[i % air_ids.len()]
            } else {
                continue;
            };

            let heading = (enemy_center - pos).to_angle();
            let uid = self.units.spawn(def_id, registry, faction, pos, heading);
            let idx = uid.index as usize;
            let def = registry.get(def_id);
            if def.domain == MovementDomain::Air {
                self.units.altitude[idx] = def.effective_cruise_altitude() * 0.85;
                self.units.flight_state[idx] = FlightState::TakingOff;
            }
            self.units.order[idx] = OrderKind::AttackMove;
            self.units.move_target[idx] = enemy_center;
            self.units.move_flow_goal[idx] = enemy_center;
        }
    }

    pub fn step(&mut self, registry: &DataRegistry, dt: f32) {
        let t0 = std::time::Instant::now();
        self.tick += 1;
        self.vfx_events.clear();
        self.battle_alerts.clear();
        self.mod_ui.tick(dt);

        // 0a. Mod Script Engine: fire `on_match_start` once & advance registered event timers!
        if self.script_engine.has_scripts() {
            if !self.script_engine.started {
                self.script_engine.started = true;
                self.dispatch_script_hook("on_match_start", Vec::new(), registry);
            }
            let fired_timers = self.script_engine.advance_timers(dt);
            for tid in fired_timers {
                self.dispatch_script_hook("on_timer", vec![Dynamic::from(tid)], registry);
            }
        }

        // 0. Update Fog of War every 3rd tick (or tick 1) for <0.1ms amortized overhead
        if self.tick == 1 || self.tick % 3 == 0 {
            self.update_fog(registry);
        }

        // 1. Run active Bot controllers (supports Human vs Bot AND Bot vs Bot!)
        self.run_bots(registry);

        // 2. Rebuild flat spatial hash grids & lazily refresh dynamic building occupancy when changed
        self.rebuild_spatial_grids();
        if self.nav_dirty {
            self.nav_occ.rebuild(&self.map, &self.units, registry);
            self.nav_dirty = false;
        }

        // 3. Economy, shield regen, veteran self-repair, factory production & engineer nano-beams
        self.update_economy_engineers_and_shields(registry, dt);

        // 4. Parallel steering, separation, patrol, & target acquisition
        self.compute_unit_decisions_parallel(registry, dt);

        // 4b. Demand-driven Flow Field budget (computes up to 4 missing/stale flow fields per tick deterministically!)
        let mut flow_reqs: Vec<FlowRequest> = Vec::new();
        for dec in &self.decisions_scratch {
            if let Some(req) = dec.need_flow {
                flow_reqs.push(req);
            }
        }
        if !flow_reqs.is_empty() {
            self.flow_fields
                .process_requests(&self.map, &self.nav_occ, flow_reqs, self.tick, 2);
        }

        // 5. Apply movement, flight lifecycle, trails, and multi-barrel firing
        self.apply_unit_decisions(registry, dt);

        // 6. Point Defense mid-air missile/shell interception
        self.update_point_defense(registry, dt);

        // 7. Advance projectiles, damage, armor/shield mitigation, & kill XP
        self.update_projectiles(registry, dt);

        // 8. Check elimination & match victory/defeat every 15 ticks
        if self.tick >= 45 && self.tick % 15 == 0 {
            self.update_match_outcome(registry);
        }

        // 9. Sample telemetry timeline on tick 1 & every 300 ticks (10 seconds of match time)
        if self.tick == 1 || self.tick % 300 == 0 {
            self.sample_telemetry_snapshot(registry);
        }

        self.metrics.unit_count = self.units.alive_count;
        self.metrics.projectile_count = self.projectiles.len();
        self.metrics.last_tick_ms = t0.elapsed().as_secs_f32() * 1000.0;
    }

    fn update_match_outcome(&mut self, registry: &DataRegistry) {
        if registry.rules.victory.mode == VictoryMode::Scripted {
            return;
        }
        let mut can_produce_or_build = [false; MAX_FACTIONS];
        let mut active_count = 0usize;

        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let f = self.units.faction[idx].0 as usize;
            if f >= MAX_FACTIONS {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            if def.build_power > 0.0 || !def.can_produce.is_empty() {
                can_produce_or_build[f] = true;
            }
        }

        let mut surviving_team: Option<u8> = None;
        let mut multiple_teams = false;
        for f in 0..MAX_FACTIONS {
            if !self.faction_stats[f].active {
                continue;
            }
            active_count += 1;
            if !can_produce_or_build[f] {
                if self.faction_stats[f].eliminated_at_tick.is_none() {
                    self.faction_stats[f].eliminated_at_tick = Some(self.tick);
                    let sp = self.map.spawn_points[f.min(MAX_FACTIONS - 1)];
                    self.telemetry.push_milestone(
                        self.tick,
                        FactionId(f as u8),
                        "eliminated",
                        format!("P{} 失去全部生产与建造能力，已被淘汰", f + 1),
                        [sp.x, sp.y],
                    );
                }
            } else {
                let team = self.faction_teams[f];
                match surviving_team {
                    None => surviving_team = Some(team),
                    Some(t) if t != team => multiple_teams = true,
                    _ => {}
                }
            }
        }

        if active_count < 2 {
            return;
        }
        if !multiple_teams {
            self.match_outcome = match surviving_team {
                Some(winning_team) => MatchOutcome::Victory { winning_team },
                None => MatchOutcome::Draw,
            };
        } else if let Some(hf) = self.human_faction {
            let h = hf.0 as usize;
            if h < MAX_FACTIONS
                && self.faction_stats[h].active
                && self.faction_stats[h].eliminated_at_tick.is_some()
            {
                self.match_outcome = MatchOutcome::PlayerDefeated;
            }
        }
    }

    fn update_fog(&mut self, registry: &DataRegistry) {
        self.fog.begin_tick();
        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            let pos = self.units.pos[idx];
            let on_highland =
                self.map.terrain_at_world(pos).elevation_tier() == ElevationTier::Upper;
            let bonus = if on_highland && def.domain != MovementDomain::Air {
                1.0 + registry.rules.combat.highland_sight_bonus
            } else {
                1.0
            };
            let sight = def.sight_range * bonus;
            let u_fac = self.units.faction[idx];
            if self.shared_ally_vision {
                for f in 0..MAX_FACTIONS {
                    let ally = FactionId(f as u8);
                    if self.is_ally(u_fac, ally) {
                        self.fog.reveal(ally, pos, sight);
                    }
                }
            } else {
                self.fog.reveal(u_fac, pos, sight);
            }
        }
    }

    fn run_bots(&mut self, registry: &DataRegistry) {
        // Throttle bot observation building to every 15 ticks (2 Hz) for zero perf impact
        if self.tick % 15 != 0 {
            return;
        }
        let mut cmds = std::mem::take(&mut self.bot_cmd_scratch);
        cmds.clear();

        for fidx in 0..self.bots.len() {
            if self.bots[fidx].is_some() {
                let obs = build_bot_observation(self, registry, FactionId(fidx as u8), true);
                let mut bot = self.bots[fidx].take();
                if let Some(b) = bot.as_mut() {
                    b.decide(&obs, registry, &mut cmds);
                }
                self.bots[fidx] = bot;
            }
        }
        if !cmds.is_empty() {
            self.apply_commands(&cmds, registry);
        }
        self.bot_cmd_scratch = cmds;
    }

    fn rebuild_spatial_grids(&mut self) {
        let alive = &self.units.alive;
        let pos = &self.units.pos;
        let unit_iter = (0..alive.len()).filter_map(|i| {
            if alive[i] {
                Some((i as u32, pos[i]))
            } else {
                None
            }
        });
        self.unit_grid.rebuild(unit_iter);

        let projs = &self.projectiles;
        let proj_iter = (0..projs.len()).filter_map(|i| {
            if projs[i].alive && projs[i].interceptable {
                Some((i as u32, projs[i].pos))
            } else {
                None
            }
        });
        self.proj_grid.rebuild(proj_iter);
    }

}
