use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ironfront_core::{
    FactionId, FastRng, MapGenConfig, SimCommand, StartingForcePreset, MAX_FACTIONS, MAX_RESOURCES,
};
use ironfront_data::DataRegistry;
use serde::{Deserialize, Serialize};

use crate::bot_api::{BotController, BotProfile};
use crate::fog::FogGrid;
use crate::map::GameMap;
use crate::nav::{FlowFieldCache, NavOccupancy};
use crate::report::MatchTelemetry;
use crate::script::{ModScriptEngine, ModUiRuntime, ScriptSaveState};
use crate::spatial::SpatialHashGrid;

use super::{
    FactionMatchStats, MatchOutcome, Projectile, SimMetrics, SimWorld, UnitStore,
};

pub const SAVE_FORMAT_VERSION: u32 = 1;
pub const REPLAY_FORMAT_VERSION: u32 = 1;

/// Match initialization header stored in both SaveGame and ReplayFile so deterministic replays
/// can recreate the exact initial battlefield from tick 0.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayInitConfig {
    pub map_cfg: MapGenConfig,
    pub starting_credits: f32,
    pub economy_multiplier: f32,
    pub shared_ally_vision: bool,
    pub shared_ally_control: bool,
    pub starting_force: StartingForcePreset,
    pub human_faction: Option<FactionId>,
    pub active_factions: Vec<(FactionId, u8)>,
    /// Bot profiles & commands so loading a SaveGame automatically resumes the exact same AIs!
    #[serde(default)]
    pub slot_bots: Vec<(FactionId, BotProfile, String, Option<PathBuf>)>,
    /// Active Mod IDs recorded at match start to warn/detect replay or save mod mismatches!
    #[serde(default)]
    pub active_mods: Vec<String>,
}

impl Default for ReplayInitConfig {
    fn default() -> Self {
        Self {
            map_cfg: MapGenConfig::default(),
            starting_credits: 2500.0,
            economy_multiplier: 1.0,
            shared_ally_vision: true,
            shared_ally_control: false,
            starting_force: StartingForcePreset::StandardBase,
            human_faction: Some(FactionId::PLAYER),
            active_factions: vec![(FactionId::PLAYER, 0), (FactionId::ENEMY, 1)],
            slot_bots: Vec::new(),
            active_mods: Vec::new(),
        }
    }
}

/// Complete lossless mid-match Save Game snapshot (`.ifsave.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveGame {
    pub version: u32,
    pub name: String,
    pub saved_at_unix: u64,
    pub init: ReplayInitConfig,
    pub tick: u64,
    pub map: GameMap,
    pub fog: FogGrid,
    pub units: UnitStore,
    pub projectiles: Vec<Projectile>,
    pub faction_credits: [f32; MAX_FACTIONS],
    pub faction_income: [f32; MAX_FACTIONS],
    #[serde(default)]
    pub faction_resources: [[f32; MAX_RESOURCES]; MAX_FACTIONS],
    #[serde(default)]
    pub faction_resource_rates: [[f32; MAX_RESOURCES]; MAX_FACTIONS],
    #[serde(default)]
    pub faction_resource_caps: [[f32; MAX_RESOURCES]; MAX_FACTIONS],
    #[serde(default = "default_power_eff")]
    pub faction_power_efficiency: [f32; MAX_FACTIONS],
    #[serde(default)]
    pub vein_reserves: Vec<f32>,
    #[serde(default)]
    pub mod_ui: ModUiRuntime,
    #[serde(default)]
    pub script_state: ScriptSaveState,
    pub faction_teams: [u8; MAX_FACTIONS],
    pub shared_ally_vision: bool,
    pub shared_ally_control: bool,
    pub economy_multiplier: f32,
    pub human_faction: Option<FactionId>,
    pub faction_stats: [FactionMatchStats; MAX_FACTIONS],
    #[serde(default)]
    pub telemetry: MatchTelemetry,
    pub match_outcome: MatchOutcome,
    pub rng: FastRng,
    pub replay_log: Vec<(u64, SimCommand)>,
}

fn default_power_eff() -> [f32; MAX_FACTIONS] {
    [1.0; MAX_FACTIONS]
}

/// Lightweight deterministic Replay file (`.ifrep.json`) — stores only initial config + timestamped commands!
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayFile {
    pub version: u32,
    pub name: String,
    pub saved_at_unix: u64,
    pub init: ReplayInitConfig,
    pub total_ticks: u64,
    pub commands: Vec<(u64, SimCommand)>,
}

/// Lightweight directory listing summary for UI browsers (avoids loading huge unit arrays until clicked).
#[derive(Debug, Clone)]
pub struct SavedEntryMeta {
    pub path: PathBuf,
    pub name: String,
    pub map_label: String,
    pub ticks: u64,
    pub unit_or_cmd_count: usize,
    pub saved_at_unix: u64,
}

/// Deterministic Replay playback driver — feeds recorded commands at exact simulation ticks!
pub struct ReplayPlayback {
    pub replay: ReplayFile,
    cursor: usize,
}

impl ReplayPlayback {
    pub fn start(replay: ReplayFile, registry: &DataRegistry) -> (Self, SimWorld) {
        let mut world = SimWorld::new_with_config(replay.init.map_cfg.clone());
        world.shared_ally_vision = replay.init.shared_ally_vision;
        world.shared_ally_control = replay.init.shared_ally_control;
        world.economy_multiplier = replay.init.economy_multiplier;
        world.faction_credits = [replay.init.starting_credits; MAX_FACTIONS];
        // Disable all live bots during replay — every Bot & Player command comes from `replay.commands`!
        for i in 0..MAX_FACTIONS {
            world.set_bot(FactionId(i as u8), None);
        }
        world.record_replay = false;
        world.init_config = replay.init.clone();
        world.setup_match_with_preset(
            registry,
            &replay.init.active_factions,
            replay.init.starting_force,
            replay.init.human_faction,
        );
        (Self { replay, cursor: 0 }, world)
    }

    /// Advance the replay world by 1 fixed tick, injecting all recorded commands for the current tick.
    pub fn step_tick(&mut self, world: &mut SimWorld, registry: &DataRegistry, dt: f32) {
        if self.is_finished(world) {
            return;
        }
        let mut batch = Vec::new();
        while self.cursor < self.replay.commands.len()
            && self.replay.commands[self.cursor].0 <= world.tick
        {
            batch.push(self.replay.commands[self.cursor].1.clone());
            self.cursor += 1;
        }
        if !batch.is_empty() {
            world.apply_commands(&batch, registry);
        }
        world.step(registry, dt);
    }

    pub fn is_finished(&self, world: &SimWorld) -> bool {
        world.tick >= self.replay.total_ticks && self.cursor >= self.replay.commands.len()
    }

    pub fn progress(&self, world: &SimWorld) -> f32 {
        if self.replay.total_ticks == 0 {
            1.0
        } else {
            (world.tick as f32 / self.replay.total_ticks as f32).clamp(0.0, 1.0)
        }
    }
}

impl SimWorld {
    pub fn to_save_game(&self, name: impl Into<String>) -> SaveGame {
        SaveGame {
            version: SAVE_FORMAT_VERSION,
            name: name.into(),
            saved_at_unix: unix_now(),
            init: self.init_config.clone(),
            tick: self.tick,
            map: self.map.clone(),
            fog: self.fog.clone(),
            units: self.units.clone(),
            projectiles: self.projectiles.clone(),
            faction_credits: self.faction_credits,
            faction_income: self.faction_income,
            faction_resources: self.faction_resources,
            faction_resource_rates: self.faction_resource_rates,
            faction_resource_caps: self.faction_resource_caps,
            faction_power_efficiency: self.faction_power_efficiency,
            vein_reserves: self.vein_reserves.clone(),
            mod_ui: self.mod_ui.clone(),
            script_state: self.script_engine.to_save_state(),
            faction_teams: self.faction_teams,
            shared_ally_vision: self.shared_ally_vision,
            shared_ally_control: self.shared_ally_control,
            economy_multiplier: self.economy_multiplier,
            human_faction: self.human_faction,
            faction_stats: self.faction_stats.clone(),
            telemetry: self.telemetry.clone(),
            match_outcome: self.match_outcome,
            rng: self.rng,
            replay_log: self.replay_log.clone(),
        }
    }

    pub fn from_save_game(save: SaveGame) -> Self {
        Self::from_save_game_inner(save, None)
    }

    /// Lossless SaveGame restore that also recompiles & restores Mod/Campaign Rhai script state!
    pub fn from_save_game_with_registry(save: SaveGame, registry: &DataRegistry) -> Self {
        Self::from_save_game_inner(save, Some(registry))
    }

    fn from_save_game_inner(mut save: SaveGame, registry: Option<&DataRegistry>) -> Self {
        save.map.ensure_derived_fields();
        let ulen = save.units.alive.len();
        if save.units.turret_recoil.len() < ulen {
            save.units.turret_recoil.resize(ulen, 0.0);
        }
        if save.units.hull_recoil.len() < ulen {
            save.units.hull_recoil.resize(ulen, 0.0);
        }
        if save.units.ability_cd.len() < ulen {
            save.units.ability_cd.resize(ulen, 0.0);
        }
        if save.units.buff_timer.len() < ulen {
            save.units.buff_timer.resize(ulen, 0.0);
        }
        if save.units.buff_speed_mult.len() < ulen {
            save.units.buff_speed_mult.resize(ulen, 1.0);
        }
        if save.units.buff_fire_rate_mult.len() < ulen {
            save.units.buff_fire_rate_mult.resize(ulen, 1.0);
        }
        if save.units.buff_armor_bonus.len() < ulen {
            save.units.buff_armor_bonus.resize(ulen, 0.0);
        }
        if save.units.move_flow_goal.len() < ulen {
            save.units.move_flow_goal = save.units.move_target.clone();
        }
        if save.units.stuck_timer.len() < ulen {
            save.units.stuck_timer.resize(ulen, 0.0);
        }
        if save.units.stuck_anchor.len() < ulen {
            save.units.stuck_anchor = save.units.pos.clone();
        }
        if save.units.has_rally_point.len() < ulen {
            save.units.has_rally_point.resize(ulen, false);
        }
        if save.units.cargo.len() < ulen {
            save.units.cargo.resize_with(ulen, Vec::new);
        }
        if save.units.load_target.len() < ulen {
            save.units.load_target.resize(ulen, ironfront_core::UnitId::INVALID);
        }
        if save.units.unload_pos.len() < ulen {
            save.units.unload_pos.resize(ulen, None);
        }
        let ww = save.map.world_width();
        let wh = save.map.world_height();
        let bots: [Option<Box<dyn BotController>>; MAX_FACTIONS] = std::array::from_fn(|_| None);
        let unit_count = save.units.alive_count;
        let proj_count = save.projectiles.len();

        let mut faction_resources = save.faction_resources;
        for f in 0..MAX_FACTIONS {
            // Backwards compatibility for pre-V1.0 saves where only `faction_credits` existed
            if faction_resources[f][0] == 0.0 && save.faction_credits[f] != 0.0 {
                faction_resources[f][0] = save.faction_credits[f];
            }
        }

        let mut script_engine = ModScriptEngine::new();
        if let Some(reg) = registry {
            script_engine.restore_from_save(save.script_state, reg);
        } else {
            script_engine.timers = save.script_state.timers;
            script_engine.vars = save.script_state.vars;
            script_engine.str_vars = save.script_state.str_vars;
            script_engine.started = save.script_state.started;
        }

        let map_w = save.map.width;
        let map_h = save.map.height;
        let mut world = Self {
            tick: save.tick,
            map: save.map,
            fog: save.fog,
            units: save.units,
            projectiles: save.projectiles,
            vfx_events: Vec::with_capacity(8_192),
            battle_alerts: Vec::with_capacity(64),
            last_attack_alert_tick: [0; MAX_FACTIONS],
            unit_grid: SpatialHashGrid::new(ww, wh, 64.0),
            proj_grid: SpatialHashGrid::new(ww, wh, 64.0),
            nav_occ: NavOccupancy::new(map_w, map_h),
            nav_dirty: true,
            flow_fields: FlowFieldCache::new(96),
            faction_credits: save.faction_credits,
            faction_income: save.faction_income,
            faction_resources,
            faction_resource_rates: save.faction_resource_rates,
            faction_resource_caps: save.faction_resource_caps,
            faction_power_efficiency: save.faction_power_efficiency,
            vein_reserves: save.vein_reserves,
            mod_ui: save.mod_ui,
            script_engine,
            faction_teams: save.faction_teams,
            shared_ally_vision: save.shared_ally_vision,
            shared_ally_control: save.shared_ally_control,
            economy_multiplier: save.economy_multiplier,
            human_faction: save.human_faction,
            faction_stats: save.faction_stats,
            telemetry: save.telemetry,
            match_outcome: save.match_outcome,
            init_config: save.init,
            replay_log: save.replay_log,
            record_replay: true,
            bots,
            metrics: SimMetrics {
                unit_count,
                projectile_count: proj_count,
                ..Default::default()
            },
            rng: save.rng,
            decisions_scratch: Vec::with_capacity(16_384),
            shield_auras_scratch: Vec::with_capacity(128),
            bot_cmd_scratch: Vec::with_capacity(64),
        };
        if let Some(reg) = registry {
            world.nav_occ.rebuild(&world.map, &world.units, reg);
            world.nav_dirty = false;
        }
        world
    }

    pub fn to_replay_file(&self, name: impl Into<String>) -> ReplayFile {
        ReplayFile {
            version: REPLAY_FORMAT_VERSION,
            name: name.into(),
            saved_at_unix: unix_now(),
            init: self.init_config.clone(),
            total_ticks: self.tick,
            commands: self.replay_log.clone(),
        }
    }
}

pub fn save_game_to_dir(dir: &Path, save: &SaveGame) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Failed creating save dir: {e}"))?;
    let safe_name = sanitize_filename(&save.name);
    let path = dir.join(format!("{safe_name}_{}.ifsave.json", save.saved_at_unix));
    let json = serde_json::to_string(save).map_err(|e| format!("Serialize save error: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Write save error: {e}"))?;
    Ok(path)
}

pub fn load_save_file(path: &Path) -> Result<SaveGame, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("Read save error: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("Parse save error: {e}"))
}

pub fn save_replay_to_dir(dir: &Path, replay: &ReplayFile) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Failed creating replay dir: {e}"))?;
    let safe_name = sanitize_filename(&replay.name);
    let path = dir.join(format!("{safe_name}_{}.ifrep.json", replay.saved_at_unix));
    let json = serde_json::to_string(replay).map_err(|e| format!("Serialize replay error: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Write replay error: {e}"))?;
    Ok(path)
}

pub fn load_replay_file(path: &Path) -> Result<ReplayFile, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("Read replay error: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("Parse replay error: {e}"))
}

pub fn list_saves(dir: &Path) -> Vec<SavedEntryMeta> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.to_string_lossy().ends_with(".ifsave.json") {
            if let Ok(sg) = load_save_file(&path) {
                out.push(SavedEntryMeta {
                    path,
                    name: sg.name,
                    map_label: sg.init.map_cfg.preset.display_name().to_string(),
                    ticks: sg.tick,
                    unit_or_cmd_count: sg.units.alive_count,
                    saved_at_unix: sg.saved_at_unix,
                });
            }
        }
    }
    out.sort_by(|a, b| b.saved_at_unix.cmp(&a.saved_at_unix));
    out
}

pub fn list_replays(dir: &Path) -> Vec<SavedEntryMeta> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.to_string_lossy().ends_with(".ifrep.json") {
            if let Ok(rep) = load_replay_file(&path) {
                out.push(SavedEntryMeta {
                    path,
                    name: rep.name,
                    map_label: rep.init.map_cfg.preset.display_name().to_string(),
                    ticks: rep.total_ticks,
                    unit_or_cmd_count: rep.commands.len(),
                    saved_at_unix: rep.saved_at_unix,
                });
            }
        }
    }
    out.sort_by(|a, b| b.saved_at_unix.cmp(&a.saved_at_unix));
    out
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "match".to_string()
    } else {
        cleaned
    }
}
