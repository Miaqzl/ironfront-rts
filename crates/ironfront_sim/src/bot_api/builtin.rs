use glam::Vec2;
use ironfront_core::{SimCommand, UnitId};
use ironfront_data::DataRegistry;

use crate::report::BotDiagnosticsSnapshot;

use super::{BotController, BotObservation, BotProfile};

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
                .filter(|u| u.def_name == "combat_engineer" || u.def_name == "air_constructor")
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
                        .filter(|u| {
                            u.def_name.starts_with("turret_")
                                || u.def_name == "shield_generator"
                                || u.def_name == "radar_tower"
                                || u.def_name == "repair_bay"
                        })
                        .count();

                    let want = if extractors < 4 {
                        Some("resource_extractor")
                    } else if self.style == BotProfile::TurtleAegis && turrets < 12 {
                        Some(
                            [
                                "radar_tower",
                                "repair_bay",
                                "turret_point_defense",
                                "turret_railgun",
                                "turret_artillery",
                                "turret_sam",
                                "shield_generator",
                            ][turrets % 7],
                        )
                    } else if turrets < 7 {
                        Some(
                            [
                                "radar_tower",
                                "turret_autocannon",
                                "repair_bay",
                                "turret_sam",
                                "turret_point_defense",
                                "turret_artillery",
                            ][turrets % 6],
                        )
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
                BotProfile::AggressiveRush => {
                    &["shock_trooper", "scout_buggy", "hover_tank", "main_battle_tank", "mobile_flak"]
                }
                BotProfile::TurtleAegis => {
                    &["main_battle_tank", "mobile_flak", "rocket_artillery", "heavy_tank", "aegis_mech"]
                }
                _ => &[
                    "shock_trooper",
                    "scout_buggy",
                    "mobile_flak",
                    "main_battle_tank",
                    "hover_tank",
                    "rocket_artillery",
                    "heavy_tank",
                    "aegis_mech",
                ],
            };
            let sea_pool: &[&str] = match self.style {
                BotProfile::AggressiveRush => &["patrol_gunboat", "attack_submarine", "missile_destroyer"],
                BotProfile::TurtleAegis => &["heavy_battleship", "aegis_cruiser", "missile_destroyer"],
                _ => &["patrol_gunboat", "missile_destroyer", "attack_submarine", "heavy_battleship", "aegis_cruiser"],
            };
            let air_pool: &[&str] = match self.style {
                BotProfile::AggressiveRush => &["recon_drone", "interceptor", "assault_gunship"],
                BotProfile::TurtleAegis => &["shield_frigate", "heavy_bomber", "flying_fortress"],
                _ => &[
                    "recon_drone",
                    "interceptor",
                    "assault_gunship",
                    "heavy_bomber",
                    "shield_frigate",
                    "flying_fortress",
                ],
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
                        && u.def_name != "air_constructor"
                        && u.def_name != "amphibious_transport"
                        && u.def_name != "heavy_dropship"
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

