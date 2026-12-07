use glam::Vec2;
use ironfront_core::{
    FactionId, FlightState, MovementDomain, StartingForcePreset, UnitDefId, MAX_FACTIONS,
};
use ironfront_data::{DataRegistry, VictoryMode};

use super::{FactionMatchStats, MatchOutcome, OrderKind, SimWorld};

impl SimWorld {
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

        spawn_named(self, &su.extractor, Vec2::new(-128.0, 64.0));
        spawn_named(self, &su.extractor, Vec2::new(64.0, -128.0));
        spawn_named(self, &su.land_factory, Vec2::new(160.0, 0.0));
        spawn_named(self, "airfield", Vec2::new(0.0, 160.0));

        spawn_named(self, "turret_autocannon", Vec2::new(288.0, 96.0));
        spawn_named(self, "turret_sam", Vec2::new(128.0, 288.0));
        spawn_named(self, "turret_point_defense", Vec2::new(224.0, 224.0));
        spawn_named(self, "turret_railgun", Vec2::new(320.0, 224.0));
        spawn_named(self, "turret_artillery", Vec2::new(320.0, -64.0));
        spawn_named(self, "radar_tower", Vec2::new(-128.0, -96.0));
        spawn_named(self, "repair_bay", Vec2::new(160.0, -128.0));
        spawn_named(self, "wall_segment", Vec2::new(384.0, 64.0));
        spawn_named(self, "wall_segment", Vec2::new(384.0, 96.0));
        spawn_named(self, "shield_generator", Vec2::new(160.0, 128.0));

        let water_hint = origin + Vec2::new(520.0, 520.0) * dir;
        let sea_pos = self.map.find_nearest_passable(water_hint, MovementDomain::Sea);
        if self.map.terrain_at_world(sea_pos).is_water() {
            if let Some(id) = registry.find_id("naval_shipyard") {
                self.units.spawn(id, registry, faction, sea_pos, 0.0);
            }
            for (i, ship) in [
                "naval_engineer",
                "amphibious_transport",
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
                        Vec2::new(((i % 4) as f32 - 1.5) * 80.0, (i / 4) as f32 * 82.0 + 82.0)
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
            "scout_buggy",
            "mobile_flak",
            "main_battle_tank",
            "hover_tank",
            "rocket_artillery",
            "heavy_tank",
            "aegis_mech",
        ];
        for (i, u) in land_units.iter().enumerate() {
            let off = Vec2::new(448.0 + (i % 5) as f32 * 56.0, 20.0 + (i / 5) as f32 * 64.0);
            spawn_named(self, u, off);
        }

        let air_units = [
            "air_constructor",
            "recon_drone",
            "heavy_dropship",
            "interceptor",
            "assault_gunship",
            "heavy_bomber",
            "shield_frigate",
            "flying_fortress",
        ];
        for (i, u) in air_units.iter().enumerate() {
            let off = Vec2::new(32.0 + (i % 4) as f32 * 84.0, 360.0 + (i / 4) as f32 * 84.0);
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


    pub(super) fn update_match_outcome(&mut self, registry: &DataRegistry) {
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

}
