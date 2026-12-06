use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use glam::Vec2;
use ironfront_core::{FactionId, SimCommand, UnitDefId, UnitId};
use ironfront_data::DataRegistry;
use serde::{Deserialize, Serialize};

use crate::SimWorld;

/// Read-only snapshot of a single visible unit/building exposed to Bots (JSON-serializable!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotUnitView {
    pub id: UnitId,
    pub def_id: UnitDefId,
    pub def_name: String,
    pub faction: FactionId,
    pub pos: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    pub shield: f32,
    pub build_completion: f32,
    pub rank: u8,
    pub is_building: bool,
    pub build_queue_len: usize,
}

/// Fair, Fog-of-War-filtered game state observation passed to any Bot (built-in or external JSON process).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotObservation {
    pub tick: u64,
    pub faction: FactionId,
    pub world_width: f32,
    pub world_height: f32,
    pub credits: f32,
    pub income_per_sec: f32,
    pub my_units: Vec<BotUnitView>,
    pub visible_enemies: Vec<BotUnitView>,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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
pub fn build_bot_observation(
    world: &SimWorld,
    registry: &DataRegistry,
    faction: FactionId,
    respect_fog: bool,
) -> BotObservation {
    let mut my_units = Vec::new();
    let mut visible_enemies = Vec::new();

    for idx in 0..world.units.len() {
        if !world.units.alive[idx] {
            continue;
        }
        let u_fac = world.units.faction[idx];
        let pos = world.units.pos[idx];
        let def_id = world.units.def_id[idx];
        let def = registry.get(def_id);

        if u_fac == faction {
            my_units.push(BotUnitView {
                id: world.units.unit_id(idx),
                def_id,
                def_name: def.id.clone(),
                faction: u_fac,
                pos,
                hp: world.units.hp[idx],
                max_hp: def.max_hp,
                shield: world.units.shield[idx],
                build_completion: world.units.build_completion[idx],
                rank: world.units.rank[idx],
                is_building: def.is_building,
                build_queue_len: world.units.build_queue[idx].len(),
            });
        } else if world.is_enemy(faction, u_fac)
            && (!respect_fog || world.fog.is_visible(faction, pos))
        {
            visible_enemies.push(BotUnitView {
                id: world.units.unit_id(idx),
                def_id,
                def_name: def.id.clone(),
                faction: u_fac,
                pos,
                hp: world.units.hp[idx],
                max_hp: def.max_hp,
                shield: world.units.shield[idx],
                build_completion: world.units.build_completion[idx],
                rank: world.units.rank[idx],
                is_building: def.is_building,
                build_queue_len: 0,
            });
        }
    }

    BotObservation {
        tick: world.tick,
        faction,
        world_width: world.map.world_width(),
        world_height: world.map.world_height(),
        credits: world.credits(faction),
        income_per_sec: world.income(faction),
        my_units,
        visible_enemies,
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
        }
    }
}

impl BotController for BuiltinTacticalBot {
    fn name(&self) -> &str {
        self.name
    }

    fn decide(
        &mut self,
        obs: &BotObservation,
        registry: &DataRegistry,
        out_cmds: &mut Vec<SimCommand>,
    ) {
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
                            let angle = (obs.tick as f32 * 0.7) % std::f32::consts::TAU;
                            let dist = 140.0 + ((extractors + turrets) as f32 * 18.0).min(180.0);
                            let pos = hq.pos + Vec2::new(angle.cos(), angle.sin()) * dist;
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
    }
}

// ============================================================================
// External Process JSON IPC Bot (Python / Node / Rust / LLM Agents!)
// Protocol: Engine sends 1 JSON line (`BotObservation`) to stdin every N ticks,
// and reads 1 JSON line (`Vec<SimCommand>`) from stdout!
// ============================================================================

pub struct ExternalProcessBot {
    label: String,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stdout: Option<BufReader<ChildStdout>>,
    tick_stride: u64,
    last_sent: u64,
}

impl ExternalProcessBot {
    pub fn spawn(command_line: &str) -> Result<Self, String> {
        let parts: Vec<&str> = command_line.split_whitespace().collect();
        if parts.is_empty() {
            return Err("Empty bot command".into());
        }
        let mut child = Command::new(parts[0])
            .args(&parts[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("Failed spawning external bot '{}': {e}", command_line))?;

        let stdin = child.stdin.take();
        let stdout = child.stdout.take().map(BufReader::new);
        log::info!("Spawned ExternalProcessBot: {}", command_line);
        Ok(Self {
            label: command_line.to_string(),
            child: Some(child),
            stdin,
            stdout,
            tick_stride: 15, // Query external bot 2 times/sec (at 30Hz sim) for crisp perf
            last_sent: 0,
        })
    }
}

impl Drop for ExternalProcessBot {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
        }
    }
}

impl BotController for ExternalProcessBot {
    fn name(&self) -> &str {
        &self.label
    }

    fn decide(
        &mut self,
        obs: &BotObservation,
        _registry: &DataRegistry,
        out_cmds: &mut Vec<SimCommand>,
    ) {
        if obs.tick.saturating_sub(self.last_sent) < self.tick_stride {
            return;
        }
        self.last_sent = obs.tick;

        let (Some(stdin), Some(stdout)) = (self.stdin.as_mut(), self.stdout.as_mut()) else {
            return;
        };
        let Ok(json_line) = serde_json::to_string(obs) else {
            return;
        };
        if writeln!(stdin, "{json_line}").is_err() || stdin.flush().is_err() {
            return;
        }
        let mut resp = String::new();
        if stdout.read_line(&mut resp).is_ok() {
            if let Ok(mut cmds) = serde_json::from_str::<Vec<SimCommand>>(resp.trim()) {
                out_cmds.append(&mut cmds);
            }
        }
    }
}
