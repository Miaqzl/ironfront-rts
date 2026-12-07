pub mod combat;
pub mod commands;
pub mod economy;
pub mod persistence;
pub mod projectiles;
pub mod resources;
pub mod setup;
pub mod steering;
pub mod transport;
pub mod units;

pub use persistence::*;
pub use units::*;

use glam::Vec2;
use ironfront_core::{
    ElevationTier, FactionId, FastRng, MapGenConfig, MapPreset, MovementDomain, SimCommand,
    UnitDefId, UnitId, MAX_FACTIONS, MAX_RESOURCES,
};
use ironfront_data::{
    AmmoCategory, DataRegistry, ImpactStyle, ProjectileKind, TrailStyle,
};
use rhai::Dynamic;
use serde::{Deserialize, Serialize};

use crate::bot_api::{build_bot_observation, BotController, BotProfile, BuiltinTacticalBot};
use crate::events::{BattleAlert, VfxEvent};
use crate::fog::FogGrid;
use crate::map::GameMap;
use crate::nav::{FlowFieldCache, FlowRequest, NavOccupancy};
use crate::report::MatchTelemetry;
use crate::script::{ModScriptEngine, ModUiRuntime};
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
    #[serde(default)]
    pub start_z: f32,
    #[serde(default)]
    pub target_z: f32,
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

    /// True if unit `idx` is visible to `viewer` (respecting Fog of War, alliances, AND submarine stealth/sonar detection!).
    pub fn is_unit_visible_to(
        &self,
        idx: usize,
        viewer: FactionId,
        registry: &DataRegistry,
    ) -> bool {
        if idx >= self.units.len() || !self.units.alive[idx] {
            return false;
        }
        let ufac = self.units.faction[idx];
        if self.is_ally(ufac, viewer) {
            return true;
        }
        let pos = self.units.pos[idx];
        if !self.fog.is_visible(viewer, pos) {
            return false;
        }
        let def = registry.get(self.units.def_id[idx]);
        if !def.is_submersible {
            return true;
        }
        // Submerged units require an allied detector (`reveals_submerged` like radar_tower / missile_destroyer / recon_drone / friendly sub) within range!
        for d_idx in 0..self.units.len() {
            if !self.units.alive[d_idx] || self.units.build_completion[d_idx] < 0.99 {
                continue;
            }
            if !self.is_ally(self.units.faction[d_idx], viewer) {
                continue;
            }
            let ddef = registry.get(self.units.def_id[d_idx]);
            if !ddef.reveals_submerged && !ddef.is_submersible {
                continue;
            }
            let dpos = self.units.pos[d_idx];
            let obs_tier = self.map.tier_at_world(dpos);
            let elev = ElevationTier::from_u8(obs_tier);
            let bonus = if elev.is_highland() && ddef.domain != MovementDomain::Air {
                let mult = if elev == ElevationTier::Peak { 1.4 } else { 1.0 };
                1.0 + registry.rules.combat.highland_sight_bonus * mult
            } else {
                1.0
            };
            let det_r = ddef.sight_range * bonus;
            if dpos.distance_squared(pos) <= det_r * det_r {
                return true;
            }
        }
        false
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

        // 3. Economy, shield regen, veteran self-repair, factory production, repair bays & engineer nano-beams
        self.update_economy_engineers_and_shields(registry, dt);
        self.update_transports(registry);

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

        // 5. Apply movement, flight lifecycle, trails, and multi-barrel firing + solid mass collision solver
        self.apply_unit_decisions(registry, dt);
        self.resolve_solid_collisions(registry);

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

    fn update_fog(&mut self, registry: &DataRegistry) {
        self.fog.begin_tick();
        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            let pos = self.units.pos[idx];
            let is_airborne = def.domain == MovementDomain::Air
                && self.units.altitude[idx] >= AIRBORNE_ALTITUDE_THRESHOLD * 0.5;
            let obs_tier = self.map.tier_at_world(pos);
            let elev = ElevationTier::from_u8(obs_tier);
            let bonus = if elev.is_highland() && def.domain != MovementDomain::Air {
                let mult = if elev == ElevationTier::Peak { 1.4 } else { 1.0 };
                1.0 + registry.rules.combat.highland_sight_bonus * mult
            } else {
                1.0
            };
            let sight = def.sight_range * bonus;
            let u_fac = self.units.faction[idx];
            if self.shared_ally_vision {
                for f in 0..MAX_FACTIONS {
                    let ally = FactionId(f as u8);
                    if self.is_ally(u_fac, ally) {
                        self.fog.reveal_with_elevation(
                            ally,
                            pos,
                            sight,
                            obs_tier,
                            is_airborne,
                            &self.map,
                        );
                    }
                }
            } else {
                self.fog.reveal_with_elevation(
                    u_fac,
                    pos,
                    sight,
                    obs_tier,
                    is_airborne,
                    &self.map,
                );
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
