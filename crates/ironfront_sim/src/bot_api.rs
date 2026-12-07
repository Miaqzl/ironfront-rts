use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use glam::Vec2;
use ironfront_core::{FactionId, MovementDomain, SimCommand, UnitDefId, UnitId, MAX_FACTIONS};
use ironfront_data::DataRegistry;
use serde::{Deserialize, Serialize};

use crate::map::TILE_SIZE;
use crate::report::BotDiagnosticsSnapshot;
use crate::{OrderKind, SimWorld};

pub const BOT_PROTOCOL_VERSION: u32 = 1;

/// Static unit/building catalog entry sent to Bots on their first observation (works automatically with ANY mod!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotUnitDefInfo {
    pub def_id: UnitDefId,
    pub id: String,
    pub display_name: String,
    pub domain: MovementDomain,
    pub is_building: bool,
    #[serde(default)]
    pub requires_resource_node: bool,
    pub cost: f32,
    pub build_time: f32,
    pub max_hp: f32,
    pub armor: f32,
    pub max_shield: f32,
    pub speed: f32,
    pub radius: f32,
    pub sight_range: f32,
    pub build_power: f32,
    pub build_range: f32,
    pub income_per_sec: f32,
    pub footprint_tiles: [u32; 2],
    pub can_produce: Vec<String>,
    pub weapon_range: f32,
    pub weapon_dps: f32,
    pub can_hit_land: bool,
    pub can_hit_sea: bool,
    pub can_hit_air: bool,
    pub can_hit_submerged: bool,
}

/// Static terrain & spawn map snapshot sent to Bots on their first observation.
/// `terrain` is a row-major `width * height` array of `TerrainType as u8`:
/// 0=Grass, 1=Dirt, 2=Sand, 3=Snow, 4=ShallowWater, 5=DeepWater, 6=Cliff, 7=HighlandGrass, 8=HighlandSnow, 9=Ramp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotMapInfo {
    pub width: usize,
    pub height: usize,
    pub tile_size: f32,
    pub spawn_points: Vec<Vec2>,
    #[serde(default)]
    pub resource_nodes: Vec<Vec2>,
    pub terrain: Vec<u8>,
}

/// Visible incoming enemy projectile snapshot (Fog-of-War filtered).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotProjectileView {
    pub faction: FactionId,
    pub pos: Vec2,
    pub vel: Vec2,
    pub damage: f32,
    pub splash_radius: f32,
    pub interceptable: bool,
}

/// Recent battlefield alert snapshot exposed to Bots (for rapid base defense & production tracking).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotAlertView {
    pub kind: String,
    pub pos: Vec2,
    pub def_id: UnitDefId,
    pub def_name: String,
}

/// Read-only snapshot of a single visible unit/building exposed to Bots (JSON-serializable!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotUnitView {
    pub id: UnitId,
    pub def_id: UnitDefId,
    pub def_name: String,
    pub faction: FactionId,
    pub pos: Vec2,
    pub vel: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    pub shield: f32,
    pub max_shield: f32,
    pub altitude: f32,
    pub build_completion: f32,
    pub rank: u8,
    pub is_building: bool,
    pub build_power: f32,
    pub attack_range: f32,
    pub order: String,
    pub move_target: Vec2,
    pub build_queue_len: usize,
    /// Ordered list of queued unit `def_id`s on owned/allied factories (empty for enemy units).
    #[serde(default)]
    pub build_queue_defs: Vec<UnitDefId>,
}

/// Fair, Fog-of-War-filtered game state observation passed to any Bot (built-in or external JSON process).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotObservation {
    pub protocol_version: u32,
    pub tick: u64,
    pub faction: FactionId,
    pub team: u8,
    pub world_width: f32,
    pub world_height: f32,
    pub credits: f32,
    pub income_per_sec: f32,
    pub economy_multiplier: f32,
    pub shared_ally_vision: bool,
    pub shared_ally_control: bool,
    pub allied_factions: Vec<FactionId>,
    pub enemy_factions: Vec<FactionId>,
    pub my_units: Vec<BotUnitView>,
    pub ally_units: Vec<BotUnitView>,
    pub visible_enemies: Vec<BotUnitView>,
    pub visible_projectiles: Vec<BotProjectileView>,
    /// Tactical alerts for this faction emitted since the last tick (e.g. under_attack, structure_lost, building_completed, unit_produced).
    #[serde(default)]
    pub battle_alerts: Vec<BotAlertView>,
    /// Populated on the first observation (tick <= 15) so Bots can read full unit/building stats dynamically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_catalog: Option<Vec<BotUnitDefInfo>>,
    /// Populated on the first observation (tick <= 15) so Bots have full terrain layout & spawn coordinates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_info: Option<BotMapInfo>,
}

/// Manifest schema for folder-based Bots (`bots/<bot_folder>/bot.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotManifest {
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub description: String,
    /// Launch command executed inside the Bot folder (e.g. "python main.py", "bot.exe", "java -jar bot.jar").
    pub command: String,
}

/// Auto-discovered external Bot entry (either from `bots/<dir>/bot.toml` or a single script/binary in `bots/`).
#[derive(Debug, Clone)]
pub struct DiscoveredBot {
    pub display_name: String,
    pub author: String,
    pub language: String,
    pub command: String,
    pub working_dir: Option<PathBuf>,
}

/// Automatically discovers all external Bots in `bots/` — supports BOTH:
/// 1. Folder manifests: `bots/<any_bot>/bot.toml` (supports ANY language, compiled binaries, weights, deps!)
/// 2. Single files: `.py`, `.js`, `.mjs`, `.ts`, `.lua`, `.rb`, `.jar`, `.go`, `.exe`, `.bat`, `.cmd`, `.ps1`, `.sh`
pub fn discover_external_bots() -> Vec<DiscoveredBot> {
    let mut out = Vec::new();
    let candidates = [
        PathBuf::from("bots"),
        PathBuf::from("../bots"),
        PathBuf::from("../../bots"),
    ];
    let Some(dir) = candidates.into_iter().find(|p| p.is_dir()) else {
        return out;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let manifest_path = path.join("bot.toml");
            if manifest_path.is_file() {
                if let Ok(raw) = std::fs::read_to_string(&manifest_path) {
                    if let Ok(m) = toml::from_str::<BotManifest>(&raw) {
                        out.push(DiscoveredBot {
                            display_name: m.name,
                            author: m.author,
                            language: m.language,
                            command: m.command,
                            working_dir: Some(path),
                        });
                    }
                }
            }
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let path_str = path.to_string_lossy().replace('\\', "/");
        let (lang, cmd) = match ext.as_str() {
            "py" => ("Python", format!("python {path_str}")),
            "js" | "mjs" => ("Node.js", format!("node {path_str}")),
            "ts" => ("TypeScript", format!("npx tsx {path_str}")),
            "lua" => ("Lua", format!("lua {path_str}")),
            "rb" => ("Ruby", format!("ruby {path_str}")),
            "jar" => ("Java/JVM", format!("java -jar {path_str}")),
            "go" => ("Go", format!("go run {path_str}")),
            "exe" => ("Native", path_str.clone()),
            "bat" | "cmd" => ("Batch", path_str.clone()),
            "ps1" => (
                "PowerShell",
                format!("powershell -ExecutionPolicy Bypass -File {path_str}"),
            ),
            "sh" => ("Shell", format!("bash {path_str}")),
            _ => continue,
        };
        out.push(DiscoveredBot {
            display_name: fname.to_string(),
            author: String::new(),
            language: lang.to_string(),
            command: cmd,
            working_dir: None,
        });
    }
    out.sort_by(|a, b| a.display_name.cmp(&b.display_name));
    out
}

/// Open Bot API trait: implement this in Rust or use `ExternalProcessBot` to drive any faction from Python/JS/C++/AI!
pub trait BotController: Send {
    fn name(&self) -> &str;
    fn decide(
        &mut self,
        obs: &BotObservation,
        registry: &DataRegistry,
        out_cmds: &mut Vec<SimCommand>,
    );
    /// Optional runtime diagnostics (latency, skipped ticks, rejected commands, stderr tail) for post-match reports.
    fn diagnostics(&self) -> Option<BotDiagnosticsSnapshot> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BotProfile {
    #[default]
    Human,
    BalancedCommander,
    AggressiveRush,
    TurtleAegis,
    ExternalScript,
}

impl BotProfile {
    pub const ALL: [Self; 5] = [
        Self::Human,
        Self::BalancedCommander,
        Self::AggressiveRush,
        Self::TurtleAegis,
        Self::ExternalScript,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Human => "人类玩家 (手动操作)",
            Self::BalancedCommander => "内置 Bot: 均衡指挥官",
            Self::AggressiveRush => "内置 Bot: 极速快攻狂徒",
            Self::TurtleAegis => "内置 Bot: 宙斯盾龟缩堡垒",
            Self::ExternalScript => "外部脚本 Bot (JSON IPC)",
        }
    }
}

/// Construct a fair Fog-of-War observation for `faction`.
/// On the first bot decision tick (`tick <= 15`), includes the full `unit_catalog` and `map_info` terrain grid!
pub fn build_bot_observation(
    world: &SimWorld,
    registry: &DataRegistry,
    faction: FactionId,
    respect_fog: bool,
) -> BotObservation {
    let mut my_units = Vec::new();
    let mut ally_units = Vec::new();
    let mut visible_enemies = Vec::new();

    for idx in 0..world.units.len() {
        if !world.units.alive[idx] {
            continue;
        }
        let u_fac = world.units.faction[idx];
        let pos = world.units.pos[idx];
        let def_id = world.units.def_id[idx];
        let def = registry.get(def_id);
        let max_shield = def.shield.as_ref().map_or(0.0, |s| s.max_shield);
        let attack_range = def.weapons.first().map_or(0.0, |w| w.range);
        let order_str = match world.units.order[idx] {
            OrderKind::Idle => "idle",
            OrderKind::Move => "move",
            OrderKind::AttackMove => "attack_move",
            OrderKind::AttackTarget => "attack_target",
            OrderKind::Patrol => "patrol",
            OrderKind::HoldPosition => "hold_position",
        };

        let make_view = |qlen: usize, qdefs: Vec<UnitDefId>| BotUnitView {
            id: world.units.unit_id(idx),
            def_id,
            def_name: def.id.clone(),
            faction: u_fac,
            pos,
            vel: world.units.vel[idx],
            hp: world.units.hp[idx],
            max_hp: world.units.effective_max_hp(idx, def, registry),
            shield: world.units.shield[idx],
            max_shield,
            altitude: world.units.altitude[idx],
            build_completion: world.units.build_completion[idx],
            rank: world.units.rank[idx],
            is_building: def.is_building,
            build_power: def.build_power,
            attack_range,
            order: order_str.to_string(),
            move_target: world.units.move_target[idx],
            build_queue_len: qlen,
            build_queue_defs: qdefs,
        };

        if u_fac == faction {
            let qdefs: Vec<UnitDefId> = world.units.build_queue[idx].iter().copied().collect();
            my_units.push(make_view(qdefs.len(), qdefs));
        } else if world.is_ally(faction, u_fac) {
            if !respect_fog || world.shared_ally_vision || world.fog.is_visible(faction, pos) {
                let qdefs: Vec<UnitDefId> = world.units.build_queue[idx].iter().copied().collect();
                ally_units.push(make_view(qdefs.len(), qdefs));
            }
        } else if !respect_fog || world.fog.is_visible(faction, pos) {
            visible_enemies.push(make_view(0, Vec::new()));
        }
    }

    let mut visible_projectiles = Vec::new();
    for p in &world.projectiles {
        if !p.alive || !world.is_enemy(faction, p.faction) {
            continue;
        }
        if !respect_fog || world.fog.is_visible(faction, p.pos) {
            if visible_projectiles.len() < 128 {
                visible_projectiles.push(BotProjectileView {
                    faction: p.faction,
                    pos: p.pos,
                    vel: p.vel,
                    damage: p.damage,
                    splash_radius: p.splash_radius,
                    interceptable: p.interceptable,
                });
            }
        }
    }

    let team = world.faction_teams.get(faction.0 as usize).copied().unwrap_or(faction.0);
    let mut allied_factions = Vec::new();
    let mut enemy_factions = Vec::new();
    for f in 0..MAX_FACTIONS {
        if !world.faction_stats[f].active {
            continue;
        }
        let fid = FactionId(f as u8);
        if fid == faction {
            continue;
        }
        if world.is_ally(faction, fid) {
            allied_factions.push(fid);
        } else {
            enemy_factions.push(fid);
        }
    }

    let include_static = world.tick <= 15;
    let unit_catalog = if include_static {
        Some(
            (0..registry.len())
                .map(|i| {
                    let did = UnitDefId(i as u16);
                    let d = registry.get(did);
                    let w0 = d.weapons.first();
                    let w_dps = d
                        .weapons
                        .iter()
                        .map(|w| (w.damage * w.burst_count.max(1) as f32) / w.cooldown.max(0.05))
                        .sum();
                    BotUnitDefInfo {
                        def_id: did,
                        id: d.id.clone(),
                        display_name: d.display_name.clone(),
                        domain: d.domain,
                        is_building: d.is_building,
                        requires_resource_node: d.requires_resource_node,
                        cost: d.cost,
                        build_time: d.build_time,
                        max_hp: d.max_hp,
                        armor: d.armor,
                        max_shield: d.shield.as_ref().map_or(0.0, |s| s.max_shield),
                        speed: d.speed,
                        radius: d.radius,
                        sight_range: d.sight_range,
                        build_power: d.build_power,
                        build_range: d.build_range,
                        income_per_sec: d.income_per_sec,
                        footprint_tiles: d.effective_footprint_tiles(TILE_SIZE),
                        can_produce: d.can_produce.clone(),
                        weapon_range: w0.map_or(0.0, |w| w.range),
                        weapon_dps: w_dps,
                        can_hit_land: d.weapons.iter().any(|w| w.can_hit_land),
                        can_hit_sea: d.weapons.iter().any(|w| w.can_hit_sea),
                        can_hit_air: d.weapons.iter().any(|w| w.can_hit_air),
                        can_hit_submerged: d.weapons.iter().any(|w| w.can_hit_submerged),
                    }
                })
                .collect(),
        )
    } else {
        None
    };

    let map_info = if include_static {
        Some(BotMapInfo {
            width: world.map.width,
            height: world.map.height,
            tile_size: TILE_SIZE,
            spawn_points: world.map.spawn_points.to_vec(),
            resource_nodes: world.map.resource_nodes.clone(),
            terrain: world.map.tiles.iter().map(|&t| t as u8).collect(),
        })
    } else {
        None
    };

    let battle_alerts: Vec<BotAlertView> = world
        .battle_alerts
        .iter()
        .filter(|a| a.faction == faction)
        .map(|a| {
            let kind = match a.kind {
                crate::events::BattleAlertKind::UnderAttack => "under_attack",
                crate::events::BattleAlertKind::UnitProduced => "unit_produced",
                crate::events::BattleAlertKind::BuildingCompleted => "building_completed",
                crate::events::BattleAlertKind::StructureLost => "structure_lost",
            };
            BotAlertView {
                kind: kind.to_string(),
                pos: a.pos,
                def_id: a.def_id,
                def_name: registry.get(a.def_id).id.clone(),
            }
        })
        .collect();

    BotObservation {
        protocol_version: BOT_PROTOCOL_VERSION,
        tick: world.tick,
        faction,
        team,
        world_width: world.map.world_width(),
        world_height: world.map.world_height(),
        credits: world.credits(faction),
        income_per_sec: world.income(faction),
        economy_multiplier: world.economy_multiplier,
        shared_ally_vision: world.shared_ally_vision,
        shared_ally_control: world.shared_ally_control,
        allied_factions,
        enemy_factions,
        my_units,
        ally_units,
        visible_enemies,
        visible_projectiles,
        battle_alerts,
        unit_catalog,
        map_info,
    }
}

// ============================================================================
// Built-in Tactical Bots (Balanced / Aggressive Rush / Turtle Aegis)
// ============================================================================

pub struct BuiltinTacticalBot {
    name: &'static str,
    style: BotProfile,
    last_prod_tick: u64,
    last_wave_tick: u64,
    last_build_tick: u64,
    known_veins: Vec<Vec2>,
    decisions_sent: u64,
    commands_accepted: u64,
}

impl BuiltinTacticalBot {
    pub fn new(style: BotProfile) -> Self {
        let name = match style {
            BotProfile::AggressiveRush => "AggressiveRushBot",
            BotProfile::TurtleAegis => "TurtleAegisBot",
            _ => "BalancedCommanderBot",
        };
        Self {
            name,
            style,
            last_prod_tick: 0,
            last_wave_tick: 0,
            last_build_tick: 0,
            known_veins: Vec::new(),
            decisions_sent: 0,
            commands_accepted: 0,
        }
    }
}

impl BotController for BuiltinTacticalBot {
    fn name(&self) -> &str {
        self.name
    }

    fn diagnostics(&self) -> Option<BotDiagnosticsSnapshot> {
        Some(BotDiagnosticsSnapshot {
            bot_name: self.name.to_string(),
            decisions_sent: self.decisions_sent,
            responses_received: self.decisions_sent,
            commands_accepted: self.commands_accepted,
            ..Default::default()
        })
    }

    fn decide(
        &mut self,
        obs: &BotObservation,
        registry: &DataRegistry,
        out_cmds: &mut Vec<SimCommand>,
    ) {
        self.decisions_sent += 1;
        let pre_len = out_cmds.len();
        if let Some(ref mi) = obs.map_info {
            if !mi.resource_nodes.is_empty() {
                self.known_veins = mi.resource_nodes.clone();
            }
        }
        let (prod_interval, wave_interval, wave_min_size) = match self.style {
            BotProfile::AggressiveRush => (45, 360, 4),
            BotProfile::TurtleAegis => (75, 900, 14),
            _ => (60, 600, 7),
        };

        // 1. Economy & Defense Expansion using Engineers
        if obs.tick.saturating_sub(self.last_build_tick) >= 240 && obs.credits >= 500.0 {
            self.last_build_tick = obs.tick;
            let engineers: Vec<UnitId> = obs
                .my_units
                .iter()
                .filter(|u| u.def_name == "combat_engineer")
                .map(|u| u.id)
                .collect();
            if let Some(hq) = obs.my_units.iter().find(|u| u.def_name == "command_center") {
                if !engineers.is_empty() {
                    let extractors = obs
                        .my_units
                        .iter()
                        .filter(|u| u.def_name == "resource_extractor")
                        .count();
                    let turrets = obs
                        .my_units
                        .iter()
                        .filter(|u| u.def_name.starts_with("turret_") || u.def_name == "shield_generator")
                        .count();

                    let want = if extractors < 4 {
                        Some("resource_extractor")
                    } else if self.style == BotProfile::TurtleAegis && turrets < 10 {
                        Some(["turret_point_defense", "turret_railgun", "turret_sam", "shield_generator"][turrets % 4])
                    } else if turrets < 6 {
                        Some(["turret_autocannon", "turret_point_defense", "turret_sam"][turrets % 3])
                    } else {
                        None
                    };
                    if let Some(bname) = want {
                        if let Some(bid) = registry.find_id(bname) {
                            let bdef = registry.get(bid);
                            let build_pos = if bdef.requires_resource_node {
                                // Pick the closest unoccupied strategic mineral vein!
                                let mut best: Option<(Vec2, f32)> = None;
                                for &vn in &self.known_veins {
                                    let occupied = obs.my_units.iter().any(|u| {
                                        u.is_building && u.pos.distance_squared(vn) < 42.0 * 42.0
                                    }) || obs.visible_enemies.iter().any(|u| {
                                        u.is_building && u.pos.distance_squared(vn) < 42.0 * 42.0
                                    });
                                    if !occupied {
                                        let d2 = vn.distance_squared(hq.pos);
                                        if best.map_or(true, |(_, bd)| d2 < bd) {
                                            best = Some((vn, d2));
                                        }
                                    }
                                }
                                best.map(|(p, _)| p)
                            } else {
                                let angle = (obs.tick as f32 * 0.7) % std::f32::consts::TAU;
                                let dist = 140.0 + ((extractors + turrets) as f32 * 18.0).min(180.0);
                                Some(hq.pos + Vec2::new(angle.cos(), angle.sin()) * dist)
                            };
                            if let Some(pos) = build_pos {
                                out_cmds.push(SimCommand::BuildStructure {
                                    faction: obs.faction,
                                    builders: engineers,
                                    def_id: bid,
                                    pos,
                                });
                            }
                        }
                    }
                }
            }
        }

        // 2. Unit Production across Land / Sea / Air
        if obs.tick.saturating_sub(self.last_prod_tick) >= prod_interval && obs.credits >= 120.0 {
            self.last_prod_tick = obs.tick;
            let land_pool: &[&str] = match self.style {
                BotProfile::AggressiveRush => &["shock_trooper", "scout_buggy", "main_battle_tank"],
                BotProfile::TurtleAegis => &["main_battle_tank", "rocket_artillery", "aegis_mech"],
                _ => &["shock_trooper", "scout_buggy", "main_battle_tank", "rocket_artillery", "aegis_mech"],
            };
            let sea_pool: &[&str] = match self.style {
                BotProfile::AggressiveRush => &["patrol_gunboat", "attack_submarine", "missile_destroyer"],
                BotProfile::TurtleAegis => &["heavy_battleship", "aegis_cruiser", "missile_destroyer"],
                _ => &["patrol_gunboat", "missile_destroyer", "attack_submarine", "heavy_battleship", "aegis_cruiser"],
            };
            let air_pool: &[&str] = match self.style {
                BotProfile::AggressiveRush => &["interceptor", "assault_gunship"],
                BotProfile::TurtleAegis => &["shield_frigate", "heavy_bomber", "flying_fortress"],
                _ => &["interceptor", "assault_gunship", "heavy_bomber", "shield_frigate", "flying_fortress"],
            };

            for (i, u) in obs.my_units.iter().enumerate() {
                if !u.is_building || u.build_completion < 0.99 || u.build_queue_len >= 2 {
                    continue;
                }
                let pick = match u.def_name.as_str() {
                    "land_factory" => Some(land_pool[((obs.tick as usize / 30) + i) % land_pool.len()]),
                    "naval_shipyard" => Some(sea_pool[((obs.tick as usize / 30) + i) % sea_pool.len()]),
                    "airfield" => Some(air_pool[((obs.tick as usize / 30) + i) % air_pool.len()]),
                    _ => None,
                };
                if let Some(name) = pick {
                    if let Some(pid) = registry.find_id(name) {
                        if obs.credits >= registry.get(pid).cost {
                            out_cmds.push(SimCommand::QueueProduction {
                                faction: obs.faction,
                                factory: u.id,
                                def_id: pid,
                                count: 1,
                            });
                        }
                    }
                }
            }
        }

        // 3. Coordinated Attack Wave
        if obs.tick.saturating_sub(self.last_wave_tick) >= wave_interval {
            self.last_wave_tick = obs.tick;
            let attackers: Vec<UnitId> = obs
                .my_units
                .iter()
                .filter(|u| {
                    !u.is_building
                        && u.def_name != "combat_engineer"
                        && u.def_name != "naval_engineer"
                })
                .map(|u| u.id)
                .collect();

            if attackers.len() >= wave_min_size {
                // Target visible enemy HQ/unit, or scout enemy corner
                let default_enemy_corner = Vec2::new(obs.world_width * 0.5, obs.world_height * 0.5);
                let target = obs
                    .visible_enemies
                    .iter()
                    .find(|e| e.def_name == "command_center")
                    .or_else(|| obs.visible_enemies.first())
                    .map(|e| e.pos)
                    .unwrap_or(default_enemy_corner);

                out_cmds.push(SimCommand::Move {
                    faction: obs.faction,
                    units: attackers,
                    target,
                    attack_move: true,
                });
            }
        }
        self.commands_accepted += (out_cmds.len().saturating_sub(pre_len)) as u64;
    }
}

// ============================================================================
// Async Non-Blocking External Process JSON IPC Bot (Any Language / LLM Agent!)
// Runs stdin/stdout I/O on a dedicated worker thread so a slow or hung Bot
// NEVER freezes the main 60 FPS game loop!
// ============================================================================

#[derive(Default)]
struct ExternalBotTelemetry {
    decisions_sent: u64,
    responses_received: u64,
    skipped_busy_ticks: u64,
    parse_errors: u64,
    commands_accepted: u64,
    commands_rejected: u64,
    latencies_ms: Vec<f64>,
    stderr_tail: VecDeque<String>,
    error_samples: VecDeque<String>,
}

pub struct ExternalProcessBot {
    label: String,
    req_tx: Option<std::sync::mpsc::SyncSender<String>>,
    resp_rx: std::sync::mpsc::Receiver<Vec<SimCommand>>,
    in_flight: Arc<std::sync::atomic::AtomicBool>,
    child_handle: Arc<Mutex<Option<Child>>>,
    telemetry: Arc<Mutex<ExternalBotTelemetry>>,
    tick_stride: u64,
    last_sent: u64,
}

impl ExternalProcessBot {
    pub fn spawn(command_line: &str) -> Result<Self, String> {
        Self::spawn_in_dir(command_line, None)
    }

    pub fn spawn_in_dir(command_line: &str, working_dir: Option<&Path>) -> Result<Self, String> {
        let parts: Vec<&str> = command_line.split_whitespace().collect();
        if parts.is_empty() {
            return Err("Empty bot command".into());
        }
        let mut cmd = Command::new(parts[0]);
        cmd.args(&parts[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = working_dir {
            cmd.current_dir(dir);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning external bot '{}': {e}", command_line))?;

        let mut stdin: ChildStdin = child.stdin.take().ok_or("Missing child stdin")?;
        let mut stdout: BufReader<ChildStdout> =
            BufReader::new(child.stdout.take().ok_or("Missing child stdout")?);
        let stderr_pipe = child.stderr.take();
        let child_handle = Arc::new(Mutex::new(Some(child)));
        let in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let in_flight_bg = in_flight.clone();
        let telemetry = Arc::new(Mutex::new(ExternalBotTelemetry::default()));
        let telemetry_bg = telemetry.clone();

        let (req_tx, req_rx) = std::sync::mpsc::sync_channel::<String>(1);
        let (resp_tx, resp_rx) = std::sync::mpsc::channel::<Vec<SimCommand>>();
        let label = command_line.to_string();
        let thread_label = label.clone();

        // Capture bot stderr into a bounded 80-line ring buffer (for post-match bot_diag_pN.json!)
        if let Some(stderr) = stderr_pipe {
            let tel_err = telemetry.clone();
            let err_label = label.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line) {
                    if n == 0 {
                        break;
                    }
                    let trimmed = line.trim_end().to_string();
                    if !trimmed.is_empty() {
                        log::debug!("[Bot stderr {err_label}] {trimmed}");
                        if let Ok(mut t) = tel_err.lock() {
                            if t.stderr_tail.len() >= 80 {
                                t.stderr_tail.pop_front();
                            }
                            t.stderr_tail.push_back(trimmed);
                        }
                    }
                    line.clear();
                }
            });
        }

        std::thread::spawn(move || {
            let mut line_buf = String::new();
            while let Ok(obs_json) = req_rx.recv() {
                let t0 = Instant::now();
                if writeln!(stdin, "{obs_json}").is_err() || stdin.flush().is_err() {
                    in_flight_bg.store(false, std::sync::atomic::Ordering::Release);
                    break;
                }
                line_buf.clear();
                match stdout.read_line(&mut line_buf) {
                    Ok(0) | Err(_) => {
                        in_flight_bg.store(false, std::sync::atomic::Ordering::Release);
                        break;
                    }
                    Ok(_) => {
                        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
                        match serde_json::from_str::<Vec<SimCommand>>(line_buf.trim()) {
                            Ok(cmds) => {
                                if let Ok(mut t) = telemetry_bg.lock() {
                                    t.responses_received += 1;
                                    if t.latencies_ms.len() < 8192 {
                                        t.latencies_ms.push(elapsed_ms);
                                    }
                                }
                                let _ = resp_tx.send(cmds);
                            }
                            Err(e) => {
                                if let Ok(mut t) = telemetry_bg.lock() {
                                    t.parse_errors += 1;
                                    if t.error_samples.len() >= 10 {
                                        t.error_samples.pop_front();
                                    }
                                    let preview: String = line_buf.trim().chars().take(160).collect();
                                    t.error_samples.push_back(format!("{e} | raw='{preview}'"));
                                }
                            }
                        }
                    }
                }
                in_flight_bg.store(false, std::sync::atomic::Ordering::Release);
            }
            log::info!("ExternalProcessBot worker exited: {thread_label}");
        });

        log::info!(
            "Spawned async ExternalProcessBot: {} (cwd={:?})",
            command_line,
            working_dir
        );
        Ok(Self {
            label,
            req_tx: Some(req_tx),
            resp_rx,
            in_flight,
            child_handle,
            telemetry,
            tick_stride: 15,
            last_sent: 0,
        })
    }
}

impl Drop for ExternalProcessBot {
    fn drop(&mut self) {
        self.req_tx.take();
        if let Ok(mut guard) = self.child_handle.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
            }
        }
    }
}

impl BotController for ExternalProcessBot {
    fn name(&self) -> &str {
        &self.label
    }

    fn diagnostics(&self) -> Option<BotDiagnosticsSnapshot> {
        let t = self.telemetry.lock().ok()?;
        let (avg_ms, p95_ms, max_ms) = if t.latencies_ms.is_empty() {
            (0.0, 0.0, 0.0)
        } else {
            let sum: f64 = t.latencies_ms.iter().sum();
            let avg = sum / t.latencies_ms.len() as f64;
            let mut sorted = t.latencies_ms.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let p95_idx = ((sorted.len() as f64 * 0.95).ceil() as usize)
                .saturating_sub(1)
                .min(sorted.len() - 1);
            let max = *sorted.last().unwrap_or(&0.0);
            (avg, sorted[p95_idx], max)
        };
        Some(BotDiagnosticsSnapshot {
            bot_name: self.label.clone(),
            decisions_sent: t.decisions_sent,
            responses_received: t.responses_received,
            skipped_busy_ticks: t.skipped_busy_ticks,
            parse_errors: t.parse_errors,
            commands_accepted: t.commands_accepted,
            commands_rejected: t.commands_rejected,
            avg_latency_ms: (avg_ms * 100.0).round() / 100.0,
            p95_latency_ms: (p95_ms * 100.0).round() / 100.0,
            max_latency_ms: (max_ms * 100.0).round() / 100.0,
            stderr_tail: t.stderr_tail.iter().cloned().collect(),
            error_samples: t.error_samples.iter().cloned().collect(),
        })
    }

    fn decide(
        &mut self,
        obs: &BotObservation,
        _registry: &DataRegistry,
        out_cmds: &mut Vec<SimCommand>,
    ) {
        // 1. Non-blocking drain of any completed command batches from the worker thread
        //    with strict anti-cheat sanitization (blocks debug commands & faction spoofing!).
        let mut accepted = 0u64;
        let mut rejected = 0u64;
        while let Ok(cmds) = self.resp_rx.try_recv() {
            for cmd in cmds {
                let allowed = match &cmd {
                    SimCommand::SpawnStressArmy { .. } => false,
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
                    | SimCommand::SetRallyPoint { faction, .. } => *faction == obs.faction,
                };
                if allowed {
                    accepted += 1;
                    out_cmds.push(cmd);
                } else {
                    rejected += 1;
                }
            }
        }
        if accepted > 0 || rejected > 0 {
            if let Ok(mut t) = self.telemetry.lock() {
                t.commands_accepted += accepted;
                t.commands_rejected += rejected;
            }
        }

        // 2. If worker is idle & stride reached, dispatch latest observation asynchronously
        if obs.tick.saturating_sub(self.last_sent) < self.tick_stride {
            return;
        }
        if self.in_flight.load(std::sync::atomic::Ordering::Acquire) {
            // Bot is still thinking — skip without blocking main loop!
            if let Ok(mut t) = self.telemetry.lock() {
                t.skipped_busy_ticks += 1;
            }
            return;
        }
        self.last_sent = obs.tick;

        if let Some(tx) = &self.req_tx {
            if let Ok(json_line) = serde_json::to_string(obs) {
                self.in_flight
                    .store(true, std::sync::atomic::Ordering::Release);
                if tx.try_send(json_line).is_err() {
                    self.in_flight
                        .store(false, std::sync::atomic::Ordering::Release);
                } else if let Ok(mut t) = self.telemetry.lock() {
                    t.decisions_sent += 1;
                }
            }
        }
    }
}
