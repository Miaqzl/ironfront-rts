use glam::Vec2;
use ironfront_core::{FactionId, SimCommand};
use ironfront_data::DataRegistry;

use crate::SimWorld;

/// Modular Skirmish AI controller that produces mixed Land, Sea, and Air forces
/// and launches coordinated attack waves against the player.
#[derive(Debug, Clone)]
pub struct SkirmishAi {
    pub faction: FactionId,
    decision_timer: f32,
    wave_timer: f32,
    wave_count: u32,
}

impl SkirmishAi {
    pub fn new(faction: FactionId) -> Self {
        Self {
            faction,
            decision_timer: 1.5,
            wave_timer: 18.0,
            wave_count: 0,
        }
    }

    pub fn update(&mut self, world: &SimWorld, registry: &DataRegistry, dt: f32, out_cmds: &mut Vec<SimCommand>) {
        self.decision_timer -= dt;
        self.wave_timer -= dt;

        if self.decision_timer <= 0.0 {
            self.decision_timer = 2.5;
            self.manage_production(world, registry, out_cmds);
        }

        if self.wave_timer <= 0.0 {
            self.wave_count += 1;
            self.wave_timer = 22.0;
            self.launch_attack_wave(world, registry, out_cmds);
        }
    }

    fn manage_production(&self, world: &SimWorld, registry: &DataRegistry, out_cmds: &mut Vec<SimCommand>) {
        let credits = world.credits(self.faction);
        if credits < 150.0 {
            return;
        }

        let land_pool = [
            "shock_trooper",
            "scout_buggy",
            "main_battle_tank",
            "rocket_artillery",
            "aegis_mech",
        ];
        let sea_pool = [
            "patrol_gunboat",
            "missile_destroyer",
            "attack_submarine",
            "heavy_battleship",
            "aegis_cruiser",
        ];
        let air_pool = [
            "interceptor",
            "assault_gunship",
            "heavy_bomber",
            "shield_frigate",
            "flying_fortress",
        ];

        for idx in 0..world.units.len() {
            if !world.units.alive[idx] || world.units.faction[idx] != self.faction {
                continue;
            }
            if world.units.build_queue[idx].len() >= 2 {
                continue;
            }
            let def = registry.get(world.units.def_id[idx]);
            let factory_id = world.units.unit_id(idx);
            let pick_name = match def.id.as_str() {
                "land_factory" => Some(land_pool[((world.tick as usize + idx) / 3) % land_pool.len()]),
                "naval_shipyard" => Some(sea_pool[((world.tick as usize + idx) / 3) % sea_pool.len()]),
                "airfield" => Some(air_pool[((world.tick as usize + idx) / 3) % air_pool.len()]),
                _ => None,
            };
            if let Some(name) = pick_name {
                if let Some(prod_id) = registry.find_id(name) {
                    if credits >= registry.get(prod_id).cost {
                        out_cmds.push(SimCommand::QueueProduction {
                            faction: self.faction,
                            factory: factory_id,
                            def_id: prod_id,
                            count: 1,
                        });
                    }
                }
            }
        }
    }

    fn launch_attack_wave(&self, world: &SimWorld, registry: &DataRegistry, out_cmds: &mut Vec<SimCommand>) {
        // Find a player target (prefer player's Command Center or any player unit)
        let mut target = Vec2::new(world.map.world_width() * 0.16, world.map.world_height() * 0.16);
        for idx in 0..world.units.len() {
            if world.units.alive[idx] && world.units.faction[idx] != self.faction {
                let def = registry.get(world.units.def_id[idx]);
                if def.id == "command_center" {
                    target = world.units.pos[idx];
                    break;
                }
            }
        }

        let mut attackers = Vec::new();
        for idx in 0..world.units.len() {
            if !world.units.alive[idx] || world.units.faction[idx] != self.faction {
                continue;
            }
            let def = registry.get(world.units.def_id[idx]);
            if !def.is_building && def.build_power <= 0.0 && !def.weapons.is_empty() {
                attackers.push(world.units.unit_id(idx));
            }
        }

        if attackers.len() >= 4 {
            out_cmds.push(SimCommand::Move {
                faction: self.faction,
                units: attackers,
                target,
                attack_move: true,
            });
        }
    }
}
