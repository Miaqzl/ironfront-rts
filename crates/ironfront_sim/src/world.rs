use std::collections::VecDeque;

use glam::Vec2;
use ironfront_core::{
    angle_diff, angle_to_vec2, rotate_towards, ElevationTier, FactionId, FastRng, FlightState,
    LayerId, MapGenConfig, MapPreset, MovementDomain, SimCommand, StartingForcePreset, UnitDefId,
    UnitId, MAX_FACTIONS,
};
use ironfront_data::{BarrelFireMode, DataRegistry, MovementVfxKind, ProjectileKind, WeaponDef};
use rayon::prelude::*;

use crate::bot_api::{build_bot_observation, BotController, BotProfile, BuiltinTacticalBot};
use crate::events::VfxEvent;
use crate::flowfield::FlowFieldCache;
use crate::fog::FogGrid;
use crate::map::GameMap;
use crate::spatial::SpatialHashGrid;

pub const AIRBORNE_ALTITUDE_THRESHOLD: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OrderKind {
    #[default]
    Idle,
    Move,
    AttackMove,
    AttackTarget,
    Patrol,
    HoldPosition,
}

/// Independent runtime state for secondary/extra turrets on multi-turret units (weapons 1..N).
#[derive(Debug, Clone, Copy, Default)]
pub struct ExtraTurretState {
    pub angle: f32,
    pub cooldown: f32,
    pub charge: f32,
    pub barrel_cursor: u8,
}

/// Structure-of-Arrays (SoA) storage for 10,000+ units & buildings.
#[derive(Debug, Default)]
pub struct UnitStore {
    pub alive: Vec<bool>,
    pub generation: Vec<u32>,
    pub def_id: Vec<UnitDefId>,
    pub faction: Vec<FactionId>,

    pub pos: Vec<Vec2>,
    pub vel: Vec<Vec2>,
    pub heading: Vec<f32>,
    pub turret_angle: Vec<f32>,
    pub extra_turrets: Vec<Vec<ExtraTurretState>>,
    pub altitude: Vec<f32>,
    pub flight_state: Vec<FlightState>,
    pub anim_phase: Vec<f32>,
    pub barrel_cursor: Vec<u8>,

    pub hp: Vec<f32>,
    pub shield: Vec<f32>,
    pub shield_delay: Vec<f32>,
    pub shield_flash: Vec<f32>,
    /// 1.0 = completed; < 1.0 = under construction by engineers.
    pub build_completion: Vec<f32>,
    /// Combat experience & veterancy rank (0 = Rookie, 1 = Veteran, 2 = Elite, 3 = Heroic).
    pub xp: Vec<f32>,
    pub rank: Vec<u8>,

    pub weapon_cd: Vec<f32>,
    pub weapon_charge: Vec<f32>,
    pub pd_cd: Vec<f32>,
    pub vfx_timer: Vec<f32>,

    pub order: Vec<OrderKind>,
    pub move_target: Vec<Vec2>,
    pub patrol_waypoints: Vec<Vec<Vec2>>,
    pub patrol_cursor: Vec<usize>,
    pub attack_target: Vec<UnitId>,

    pub build_queue: Vec<VecDeque<UnitDefId>>,
    pub build_progress: Vec<f32>,
    pub rally_point: Vec<Vec2>,

    free_slots: Vec<u32>,
    pub alive_count: usize,
}

impl UnitStore {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            alive: Vec::with_capacity(cap),
            generation: Vec::with_capacity(cap),
            def_id: Vec::with_capacity(cap),
            faction: Vec::with_capacity(cap),
            pos: Vec::with_capacity(cap),
            vel: Vec::with_capacity(cap),
            heading: Vec::with_capacity(cap),
            turret_angle: Vec::with_capacity(cap),
            extra_turrets: Vec::with_capacity(cap),
            altitude: Vec::with_capacity(cap),
            flight_state: Vec::with_capacity(cap),
            anim_phase: Vec::with_capacity(cap),
            barrel_cursor: Vec::with_capacity(cap),
            hp: Vec::with_capacity(cap),
            shield: Vec::with_capacity(cap),
            shield_delay: Vec::with_capacity(cap),
            shield_flash: Vec::with_capacity(cap),
            build_completion: Vec::with_capacity(cap),
            xp: Vec::with_capacity(cap),
            rank: Vec::with_capacity(cap),
            weapon_cd: Vec::with_capacity(cap),
            weapon_charge: Vec::with_capacity(cap),
            pd_cd: Vec::with_capacity(cap),
            vfx_timer: Vec::with_capacity(cap),
            order: Vec::with_capacity(cap),
            move_target: Vec::with_capacity(cap),
            patrol_waypoints: Vec::with_capacity(cap),
            patrol_cursor: Vec::with_capacity(cap),
            attack_target: Vec::with_capacity(cap),
            build_queue: Vec::with_capacity(cap),
            build_progress: Vec::with_capacity(cap),
            rally_point: Vec::with_capacity(cap),
            free_slots: Vec::new(),
            alive_count: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.alive.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.alive_count == 0
    }

    #[inline]
    pub fn unit_id(&self, idx: usize) -> UnitId {
        UnitId {
            index: idx as u32,
            generation: self.generation[idx],
        }
    }

    #[inline]
    pub fn resolve(&self, id: UnitId) -> Option<usize> {
        let idx = id.index as usize;
        if idx < self.alive.len() && self.alive[idx] && self.generation[idx] == id.generation {
            Some(idx)
        } else {
            None
        }
    }

    #[inline]
    pub fn effective_max_hp(&self, idx: usize, def: &ironfront_data::UnitDef) -> f32 {
        def.max_hp * (1.0 + self.rank[idx] as f32 * 0.12)
    }

    #[inline]
    pub fn effective_layer(&self, idx: usize, def: &ironfront_data::UnitDef) -> LayerId {
        if def.domain == MovementDomain::Air {
            if self.altitude[idx] < AIRBORNE_ALTITUDE_THRESHOLD {
                LayerId::SURFACE
            } else {
                def.default_layer()
            }
        } else {
            def.default_layer()
        }
    }

    pub fn spawn(
        &mut self,
        def_id: UnitDefId,
        registry: &DataRegistry,
        faction: FactionId,
        pos: Vec2,
        heading: f32,
    ) -> UnitId {
        self.spawn_with_completion(def_id, registry, faction, pos, heading, 1.0)
    }

    pub fn spawn_with_completion(
        &mut self,
        def_id: UnitDefId,
        registry: &DataRegistry,
        faction: FactionId,
        pos: Vec2,
        heading: f32,
        completion: f32,
    ) -> UnitId {
        let def = registry.get(def_id);
        // Buildings are ALWAYS aligned upright (0.0 rad) on the tactical grid — never rotated 45°!
        let heading = if def.is_building { 0.0 } else { heading };
        let comp = completion.clamp(0.05, 1.0);
        let max_shield = if comp >= 0.99 {
            def.shield.as_ref().map_or(0.0, |s| s.max_shield)
        } else {
            0.0
        };
        let rally = pos + Vec2::new(def.radius + 48.0, def.radius + 24.0);

        if let Some(slot) = self.free_slots.pop() {
            let idx = slot as usize;
            self.alive[idx] = true;
            self.generation[idx] = self.generation[idx].wrapping_add(1);
            self.def_id[idx] = def_id;
            self.faction[idx] = faction;
            self.pos[idx] = pos;
            self.vel[idx] = Vec2::ZERO;
            self.heading[idx] = heading;
            self.turret_angle[idx] = heading;
            self.extra_turrets[idx].clear();
            for _ in 1..def.weapons.len() {
                self.extra_turrets[idx].push(ExtraTurretState {
                    angle: heading,
                    cooldown: 0.0,
                    charge: 0.0,
                    barrel_cursor: 0,
                });
            }
            self.altitude[idx] = 0.0;
            self.flight_state[idx] = FlightState::Grounded;
            self.anim_phase[idx] = 0.0;
            self.barrel_cursor[idx] = 0;
            self.hp[idx] = def.max_hp * comp;
            self.shield[idx] = max_shield;
            self.shield_delay[idx] = 0.0;
            self.shield_flash[idx] = 0.0;
            self.build_completion[idx] = comp;
            self.xp[idx] = 0.0;
            self.rank[idx] = 0;
            self.weapon_cd[idx] = 0.0;
            self.weapon_charge[idx] = 0.0;
            self.pd_cd[idx] = 0.0;
            self.vfx_timer[idx] = 0.0;
            self.order[idx] = OrderKind::Idle;
            self.move_target[idx] = pos;
            self.patrol_waypoints[idx].clear();
            self.patrol_cursor[idx] = 0;
            self.attack_target[idx] = UnitId::INVALID;
            self.build_queue[idx].clear();
            self.build_progress[idx] = 0.0;
            self.rally_point[idx] = rally;
            self.alive_count += 1;
            self.unit_id(idx)
        } else {
            let idx = self.alive.len();
            self.alive.push(true);
            self.generation.push(1);
            self.def_id.push(def_id);
            self.faction.push(faction);
            self.pos.push(pos);
            self.vel.push(Vec2::ZERO);
            self.heading.push(heading);
            self.turret_angle.push(heading);
            let mut extras = Vec::new();
            for _ in 1..def.weapons.len() {
                extras.push(ExtraTurretState {
                    angle: heading,
                    cooldown: 0.0,
                    charge: 0.0,
                    barrel_cursor: 0,
                });
            }
            self.extra_turrets.push(extras);
            self.altitude.push(0.0);
            self.flight_state.push(FlightState::Grounded);
            self.anim_phase.push(0.0);
            self.barrel_cursor.push(0);
            self.hp.push(def.max_hp * comp);
            self.shield.push(max_shield);
            self.shield_delay.push(0.0);
            self.shield_flash.push(0.0);
            self.build_completion.push(comp);
            self.xp.push(0.0);
            self.rank.push(0);
            self.weapon_cd.push(0.0);
            self.weapon_charge.push(0.0);
            self.pd_cd.push(0.0);
            self.vfx_timer.push(0.0);
            self.order.push(OrderKind::Idle);
            self.move_target.push(pos);
            self.patrol_waypoints.push(Vec::new());
            self.patrol_cursor.push(0);
            self.attack_target.push(UnitId::INVALID);
            self.build_queue.push(VecDeque::new());
            self.build_progress.push(0.0);
            self.rally_point.push(rally);
            self.alive_count += 1;
            self.unit_id(idx)
        }
    }

    pub fn despawn(&mut self, idx: usize) {
        if self.alive[idx] {
            self.alive[idx] = false;
            self.alive_count = self.alive_count.saturating_sub(1);
            self.free_slots.push(idx as u32);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Projectile {
    pub alive: bool,
    pub faction: FactionId,
    pub source_unit: UnitId,
    pub pos: Vec2,
    pub prev_pos: Vec2,
    pub vel: Vec2,
    pub target_pos: Vec2,
    pub target_unit: UnitId,
    pub speed: f32,
    pub damage: f32,
    pub armor_pen: f32,
    pub shield_pierce: f32,
    pub splash_radius: f32,
    pub kind: ProjectileKind,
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

#[derive(Debug, Clone, Copy, Default)]
struct UnitDecision {
    desired_vel: Vec2,
    desired_heading: f32,
    desired_turret: f32,
    fire_target: Option<(usize, Vec2)>,
    arrived: bool,
    patrol_flip: bool,
    unreachable: bool,
    wants_airborne: bool,
}

#[derive(Debug, Clone, Copy)]
struct ShieldAura {
    unit_idx: usize,
    faction: FactionId,
    pos: Vec2,
    radius_sq: f32,
}

#[derive(Debug, Clone, Default)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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
    pub unit_grid: SpatialHashGrid,
    pub proj_grid: SpatialHashGrid,
    pub flow_fields: FlowFieldCache,
    pub faction_credits: [f32; MAX_FACTIONS],
    pub faction_income: [f32; MAX_FACTIONS],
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
    pub match_outcome: MatchOutcome,
    pub bots: [Option<Box<dyn BotController>>; MAX_FACTIONS],
    pub metrics: SimMetrics,
    rng: FastRng,
    decisions_scratch: Vec<UnitDecision>,
    shield_auras_scratch: Vec<ShieldAura>,
    bot_cmd_scratch: Vec<SimCommand>,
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
        let map = GameMap::generate_with_config(cfg);
        let ww = map.world_width();
        let wh = map.world_height();
        let fog = FogGrid::new(ww, wh, map.width / 2, map.height / 2);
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
            unit_grid: SpatialHashGrid::new(ww, wh, 64.0),
            proj_grid: SpatialHashGrid::new(ww, wh, 64.0),
            flow_fields: FlowFieldCache::new(32),
            faction_credits: [2500.0; MAX_FACTIONS],
            faction_income: [0.0; MAX_FACTIONS],
            faction_teams: std::array::from_fn(|i| i as u8),
            shared_ally_vision: true,
            shared_ally_control: false,
            economy_multiplier: 1.0,
            human_faction: Some(FactionId::PLAYER),
            faction_stats: std::array::from_fn(|_| FactionMatchStats::default()),
            match_outcome: MatchOutcome::Ongoing,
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
                let pos = this.map.find_nearest_passable(desired, def.domain);
                let heading = if dir > 0.0 { 0.78 } else { -2.35 };
                this.units.spawn(id, registry, faction, pos, heading);
            }
        };

        spawn_named(self, "command_center", Vec2::new(0.0, 0.0));
        match preset {
            StartingForcePreset::StandardBase => {
                spawn_named(self, "combat_engineer", Vec2::new(72.0, 48.0));
                return;
            }
            StartingForcePreset::BaseAndExtractors => {
                spawn_named(self, "resource_extractor", Vec2::new(-90.0, 50.0));
                spawn_named(self, "resource_extractor", Vec2::new(50.0, -90.0));
                spawn_named(self, "combat_engineer", Vec2::new(72.0, 48.0));
                spawn_named(self, "combat_engineer", Vec2::new(48.0, 72.0));
                return;
            }
            StartingForcePreset::SkirmishForce => {
                spawn_named(self, "resource_extractor", Vec2::new(-90.0, 50.0));
                spawn_named(self, "resource_extractor", Vec2::new(50.0, -90.0));
                spawn_named(self, "land_factory", Vec2::new(112.0, 24.0));
                spawn_named(self, "combat_engineer", Vec2::new(72.0, 64.0));
                spawn_named(self, "combat_engineer", Vec2::new(40.0, 88.0));
                for (i, u) in [
                    "main_battle_tank",
                    "main_battle_tank",
                    "shock_trooper",
                    "shock_trooper",
                    "shock_trooper",
                    "shock_trooper",
                ]
                .iter()
                .enumerate()
                {
                    let off = Vec2::new(180.0 + (i % 3) as f32 * 36.0, 40.0 + (i / 3) as f32 * 38.0);
                    spawn_named(self, u, off);
                }
                return;
            }
            StartingForcePreset::SandboxShowcase => {}
        }

        spawn_named(self, "resource_extractor", Vec2::new(-90.0, 50.0));
        spawn_named(self, "resource_extractor", Vec2::new(50.0, -90.0));
        spawn_named(self, "land_factory", Vec2::new(110.0, 20.0));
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

    pub fn apply_commands(&mut self, commands: &[SimCommand], registry: &DataRegistry) {
        for cmd in commands {
            match cmd {
                SimCommand::Move {
                    faction,
                    units,
                    target,
                    attack_move,
                } => {
                    let goal_tile = self.map.world_to_tile(*target);
                    let mut used_land = false;
                    let mut used_sea = false;
                    let mut used_amphib = false;
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if !self.can_control(*faction, self.units.faction[idx]) {
                                continue;
                            }
                            let def = registry.get(self.units.def_id[idx]);
                            if def.is_building {
                                self.units.rally_point[idx] = *target;
                                continue;
                            }
                            self.units.order[idx] = if *attack_move {
                                OrderKind::AttackMove
                            } else {
                                OrderKind::Move
                            };
                            self.units.move_target[idx] = *target;
                            self.units.attack_target[idx] = UnitId::INVALID;
                            match def.domain {
                                MovementDomain::Land => used_land = true,
                                MovementDomain::Sea => used_sea = true,
                                MovementDomain::Amphibious => used_amphib = true,
                                _ => {}
                            }
                        }
                    }
                    if used_land {
                        self.flow_fields
                            .ensure_field(&self.map, MovementDomain::Land, goal_tile, self.tick);
                    }
                    if used_sea {
                        self.flow_fields
                            .ensure_field(&self.map, MovementDomain::Sea, goal_tile, self.tick);
                    }
                    if used_amphib {
                        self.flow_fields.ensure_field(
                            &self.map,
                            MovementDomain::Amphibious,
                            goal_tile,
                            self.tick,
                        );
                    }
                }
                SimCommand::Patrol {
                    faction,
                    units,
                    target,
                    append,
                } => {
                    let goal_tile = self.map.world_to_tile(*target);
                    let mut domains_used = [false; 3];
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            let def = registry.get(self.units.def_id[idx]);
                            if self.can_control(*faction, self.units.faction[idx]) && !def.is_building {
                                match def.domain {
                                    MovementDomain::Land => domains_used[0] = true,
                                    MovementDomain::Sea => domains_used[1] = true,
                                    MovementDomain::Amphibious => domains_used[2] = true,
                                    _ => {}
                                }
                                if *append && self.units.order[idx] == OrderKind::Patrol {
                                    self.units.patrol_waypoints[idx].push(*target);
                                } else {
                                    let orig = self.units.pos[idx];
                                    let orig_tile = self.map.world_to_tile(orig);
                                    if def.domain != MovementDomain::Air {
                                        self.flow_fields.ensure_field(&self.map, def.domain, orig_tile, self.tick);
                                    }
                                    self.units.patrol_waypoints[idx].clear();
                                    self.units.patrol_waypoints[idx].push(orig);
                                    self.units.patrol_waypoints[idx].push(*target);
                                    self.units.patrol_cursor[idx] = 1;
                                    self.units.move_target[idx] = *target;
                                    self.units.order[idx] = OrderKind::Patrol;
                                    self.units.attack_target[idx] = UnitId::INVALID;
                                }
                            }
                        }
                    }
                    if domains_used[0] {
                        self.flow_fields.ensure_field(&self.map, MovementDomain::Land, goal_tile, self.tick);
                    }
                    if domains_used[1] {
                        self.flow_fields.ensure_field(&self.map, MovementDomain::Sea, goal_tile, self.tick);
                    }
                    if domains_used[2] {
                        self.flow_fields.ensure_field(&self.map, MovementDomain::Amphibious, goal_tile, self.tick);
                    }
                }
                SimCommand::HoldPosition { faction, units } => {
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if self.can_control(*faction, self.units.faction[idx]) {
                                self.units.order[idx] = OrderKind::HoldPosition;
                                self.units.attack_target[idx] = UnitId::INVALID;
                            }
                        }
                    }
                }
                SimCommand::AttackTarget {
                    faction,
                    units,
                    target,
                } => {
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if self.can_control(*faction, self.units.faction[idx]) {
                                self.units.order[idx] = OrderKind::AttackTarget;
                                self.units.attack_target[idx] = *target;
                            }
                        }
                    }
                }
                SimCommand::Stop { faction, units } => {
                    for &uid in units {
                        if let Some(idx) = self.units.resolve(uid) {
                            if self.can_control(*faction, self.units.faction[idx]) {
                                self.units.order[idx] = OrderKind::Idle;
                                self.units.attack_target[idx] = UnitId::INVALID;
                            }
                        }
                    }
                }
                SimCommand::BuildStructure {
                    faction,
                    builders,
                    def_id,
                    pos,
                } => {
                    let def = registry.get(*def_id);
                    let fidx = faction.0 as usize;
                    if fidx < self.faction_credits.len() && self.faction_credits[fidx] >= def.cost {
                        let valid_pos = self.map.find_nearest_passable(*pos, def.domain);
                        self.faction_credits[fidx] -= def.cost;
                        self.faction_stats[fidx].credits_spent += def.cost as f64;
                        self.faction_stats[fidx].buildings_built += 1;
                        self.units
                            .spawn_with_completion(*def_id, registry, *faction, valid_pos, 0.0, 0.05);
                        for &buid in builders {
                            if let Some(bidx) = self.units.resolve(buid) {
                                let bdef = registry.get(self.units.def_id[bidx]);
                                if self.can_control(*faction, self.units.faction[bidx])
                                    && bdef.build_power > 0.0
                                {
                                    // Smart stand-off positioning: if already moving to an earlier build site,
                                    // keep heading there — the idle auto-seek will build the whole row sequentially!
                                    if self.units.order[bidx] == OrderKind::Idle {
                                        let bpos = self.units.pos[bidx];
                                        let dist = bpos.distance(valid_pos);
                                        let stand_off = (bdef.build_range * 0.78)
                                            .max(def.radius + bdef.radius + 18.0);
                                        if dist > bdef.build_range * 0.92 {
                                            let dir = (bpos - valid_pos).normalize_or_zero();
                                            let stop_pt = valid_pos + dir * stand_off;
                                            self.units.order[bidx] = OrderKind::Move;
                                            self.units.move_target[bidx] = stop_pt;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                SimCommand::QueueProduction {
                    faction,
                    factory,
                    def_id,
                    count,
                } => {
                    if let Some(idx) = self.units.resolve(*factory) {
                        let owner = self.units.faction[idx];
                        if self.can_control(*faction, owner)
                            && self.units.build_completion[idx] >= 0.99
                        {
                            let def = registry.get(*def_id);
                            let fidx = owner.0 as usize;
                            for _ in 0..*count {
                                if fidx < self.faction_credits.len()
                                    && self.faction_credits[fidx] >= def.cost
                                {
                                    self.faction_credits[fidx] -= def.cost;
                                    self.faction_stats[fidx].credits_spent += def.cost as f64;
                                    self.units.build_queue[idx].push_back(*def_id);
                                }
                            }
                        }
                    }
                }
                SimCommand::SetRallyPoint {
                    faction,
                    factory,
                    target,
                } => {
                    if let Some(idx) = self.units.resolve(*factory) {
                        if self.can_control(*faction, self.units.faction[idx]) {
                            self.units.rally_point[idx] = *target;
                        }
                    }
                }
                SimCommand::SpawnStressArmy {
                    faction,
                    center,
                    count,
                    spread,
                } => {
                    self.spawn_stress_army(registry, *faction, *center, *count, *spread);
                }
            }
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
        }
    }

    pub fn step(&mut self, registry: &DataRegistry, dt: f32) {
        let t0 = std::time::Instant::now();
        self.tick += 1;
        self.vfx_events.clear();

        // 0. Update Fog of War every 3rd tick (or tick 1) for <0.1ms amortized overhead
        if self.tick == 1 || self.tick % 3 == 0 {
            self.update_fog(registry);
        }

        // 1. Run active Bot controllers (supports Human vs Bot AND Bot vs Bot!)
        self.run_bots(registry);

        // 2. Rebuild flat spatial hash grids
        self.rebuild_spatial_grids();

        // 3. Economy, shield regen, veteran self-repair, factory production & engineer nano-beams
        self.update_economy_engineers_and_shields(registry, dt);

        // 4. Parallel steering, separation, patrol, & target acquisition
        self.compute_unit_decisions_parallel(registry, dt);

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

        self.metrics.unit_count = self.units.alive_count;
        self.metrics.projectile_count = self.projectiles.len();
        self.metrics.last_tick_ms = t0.elapsed().as_secs_f32() * 1000.0;
    }

    fn update_match_outcome(&mut self, registry: &DataRegistry) {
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
                1.20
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

    fn update_economy_engineers_and_shields(&mut self, registry: &DataRegistry, dt: f32) {
        self.faction_income = [0.0; MAX_FACTIONS];
        self.shield_auras_scratch.clear();
        let mut spawned_from_factories: Vec<(UnitDefId, FactionId, Vec2, Vec2)> = Vec::new();
        let mut nano_work: Vec<(usize, usize, f32, bool)> = Vec::new();

        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            let completed = self.units.build_completion[idx] >= 0.99;
            let fidx = self.units.faction[idx].0 as usize;

            if completed && def.income_per_sec > 0.0 && fidx < self.faction_credits.len() {
                let inc = def.income_per_sec * self.economy_multiplier.max(0.1);
                self.faction_income[fidx] += inc;
                self.faction_credits[fidx] += inc * dt;
                self.faction_stats[fidx].credits_earned += (inc * dt) as f64;
            }

            // Veteran passive self-repair (+2.5 HP/s per rank)
            if completed && self.units.rank[idx] > 0 {
                let max_hp = self.units.effective_max_hp(idx, def);
                if self.units.hp[idx] < max_hp {
                    self.units.hp[idx] =
                        (self.units.hp[idx] + self.units.rank[idx] as f32 * 2.5 * dt).min(max_hp);
                }
            }

            if self.units.shield_flash[idx] > 0.0 {
                self.units.shield_flash[idx] = (self.units.shield_flash[idx] - dt * 3.5).max(0.0);
            }
            if completed {
                if let Some(sh) = &def.shield {
                    if self.units.shield_delay[idx] > 0.0 {
                        self.units.shield_delay[idx] =
                            (self.units.shield_delay[idx] - dt).max(0.0);
                    } else if self.units.shield[idx] < sh.max_shield {
                        self.units.shield[idx] =
                            (self.units.shield[idx] + sh.regen_per_sec * dt).min(sh.max_shield);
                    }
                    if sh.aura_radius > 0.0 && self.units.shield[idx] > 1.0 {
                        self.shield_auras_scratch.push(ShieldAura {
                            unit_idx: idx,
                            faction: self.units.faction[idx],
                            pos: self.units.pos[idx],
                            radius_sq: sh.aura_radius * sh.aura_radius,
                        });
                    }
                }
            }

            if self.units.weapon_cd[idx] > 0.0 {
                self.units.weapon_cd[idx] = (self.units.weapon_cd[idx] - dt).max(0.0);
            }
            if self.units.pd_cd[idx] > 0.0 {
                self.units.pd_cd[idx] = (self.units.pd_cd[idx] - dt).max(0.0);
            }

            // Engineer Nano-Construction & Auto-Repair scan (using unit's own build_range!)
            if def.build_power > 0.0 {
                let my_pos = self.units.pos[idx];
                let my_fac = self.units.faction[idx];
                let work_r = def.build_range;
                let work_r2 = work_r * work_r;
                let mut best_build: Option<(usize, f32)> = None;
                let mut best_repair: Option<(usize, f32)> = None;

                self.unit_grid.query_radius(my_pos, work_r, |c_u32| {
                    let cidx = c_u32 as usize;
                    if cidx == idx || !self.units.alive[cidx] || !self.is_ally(self.units.faction[cidx], my_fac)
                    {
                        return;
                    }
                    let d2 = my_pos.distance_squared(self.units.pos[cidx]);
                    if d2 > work_r2 {
                        return;
                    }
                    if self.units.build_completion[cidx] < 0.99 {
                        if best_build.map_or(true, |(_, bd)| d2 < bd) {
                            best_build = Some((cidx, d2));
                        }
                    } else {
                        let cdef = registry.get(self.units.def_id[cidx]);
                        let max_hp = self.units.effective_max_hp(cidx, cdef);
                        if self.units.hp[cidx] < max_hp - 1.0
                            && best_repair.map_or(true, |(_, bd)| d2 < bd)
                        {
                            best_repair = Some((cidx, d2));
                        }
                    }
                });

                if let Some((tidx, _)) = best_build {
                    nano_work.push((idx, tidx, def.build_power, false));
                } else if let Some((tidx, _)) = best_repair {
                    nano_work.push((idx, tidx, def.build_power, true));
                } else if self.units.order[idx] == OrderKind::Idle && self.tick % 10 == 0 {
                    // Auto-seek next unfinished allied building in a drag-placed row (sequential building!)
                    let mut next_site: Option<(usize, f32)> = None;
                    self.unit_grid.query_radius(my_pos, 720.0, |c_u32| {
                        let cidx = c_u32 as usize;
                        if cidx == idx
                            || !self.units.alive[cidx]
                            || !self.is_ally(self.units.faction[cidx], my_fac)
                        {
                            return;
                        }
                        if self.units.build_completion[cidx] < 0.99 {
                            let d2 = my_pos.distance_squared(self.units.pos[cidx]);
                            if next_site.map_or(true, |(_, bd)| d2 < bd) {
                                next_site = Some((cidx, d2));
                            }
                        }
                    });
                    if let Some((sidx, _)) = next_site {
                        let spos = self.units.pos[sidx];
                        let sdef = registry.get(self.units.def_id[sidx]);
                        let stand_off =
                            (def.build_range * 0.76).max(sdef.radius + def.radius + 18.0);
                        let dir = (my_pos - spos).normalize_or_zero();
                        let stop_pt = spos + dir * stand_off;
                        self.units.order[idx] = OrderKind::Move;
                        self.units.move_target[idx] = stop_pt;
                    }
                }
            }

            // Factory production queue (only when building is completed!)
            if completed {
                if let Some(&next_def_id) = self.units.build_queue[idx].front() {
                    let prod_def = registry.get(next_def_id);
                    self.units.build_progress[idx] += dt;
                    if self.units.build_progress[idx] >= prod_def.build_time {
                        self.units.build_progress[idx] = 0.0;
                        self.units.build_queue[idx].pop_front();
                        let spawn_pos = self.map.find_nearest_passable(
                            self.units.pos[idx]
                                + Vec2::new(def.radius + prod_def.radius + 8.0, 0.0),
                            prod_def.domain,
                        );
                        spawned_from_factories.push((
                            next_def_id,
                            self.units.faction[idx],
                            spawn_pos,
                            self.units.rally_point[idx],
                        ));
                    }
                }
            }
        }

        // Apply Engineer construction & repair + emit NanoBeam VFX
        for (eidx, tidx, power, is_repair) in nano_work {
            let tdef = registry.get(self.units.def_id[tidx]);
            if is_repair {
                let max_hp = self.units.effective_max_hp(tidx, tdef);
                self.units.hp[tidx] = (self.units.hp[tidx] + power * 0.8 * dt).min(max_hp);
            } else {
                let step = dt / tdef.build_time.max(1.0);
                let prev = self.units.build_completion[tidx];
                let next = (prev + step).min(1.0);
                self.units.build_completion[tidx] = next;
                self.units.hp[tidx] =
                    (self.units.hp[tidx] + tdef.max_hp * (next - prev)).min(tdef.max_hp);
                if next >= 1.0 && prev < 1.0 {
                    if let Some(sh) = &tdef.shield {
                        self.units.shield[tidx] = sh.max_shield;
                    }
                }
            }
            if self.vfx_events.len() < 7500 {
                self.vfx_events.push(VfxEvent::NanoBeam {
                    from: self.units.pos[eidx],
                    to: self.units.pos[tidx],
                    is_repair,
                });
            }
        }

        for (def_id, faction, spawn_pos, rally) in spawned_from_factories {
            let heading = (rally - spawn_pos).to_angle();
            let uid = self.units.spawn(def_id, registry, faction, spawn_pos, heading);
            let idx = uid.index as usize;
            self.units.order[idx] = OrderKind::AttackMove;
            self.units.move_target[idx] = rally;
            let fidx = faction.0 as usize;
            if fidx < MAX_FACTIONS {
                self.faction_stats[fidx].units_produced += 1;
            }
        }
    }

    fn compute_unit_decisions_parallel(&mut self, registry: &DataRegistry, dt: f32) {
        let count = self.units.len();
        self.decisions_scratch.resize(count, UnitDecision::default());

        let units = &self.units;
        let map = &self.map;
        let grid = &self.unit_grid;
        let flow_fields = &self.flow_fields;
        let teams = self.faction_teams;
        let is_enemy_fac = |a: FactionId, b: FactionId| -> bool {
            let ai = a.0 as usize;
            let bi = b.0 as usize;
            if a == b {
                false
            } else if ai < MAX_FACTIONS && bi < MAX_FACTIONS {
                teams[ai] != teams[bi]
            } else {
                true
            }
        };

        self.decisions_scratch
            .par_iter_mut()
            .enumerate()
            .for_each(|(idx, dec)| {
                if !units.alive[idx] {
                    return;
                }
                let def = registry.get(units.def_id[idx]);
                let completed = units.build_completion[idx] >= 0.99;
                let my_pos = units.pos[idx];
                let my_faction = units.faction[idx];
                let my_heading = units.heading[idx];
                let my_turret = units.turret_angle[idx];

                let on_highland =
                    map.terrain_at_world(my_pos).elevation_tier() == ElevationTier::Upper;
                let range_bonus = if on_highland && def.domain != MovementDomain::Air {
                    1.12
                } else {
                    1.0
                };

                // 1. Target acquisition (only if completed & armed)
                let mut best_target: Option<(usize, Vec2, f32)> = None;
                if completed {
                    if let Some(weapon) = def.weapons.first() {
                        let eff_range = weapon.range * range_bonus;
                        let scan_range = eff_range.max(def.sight_range * 0.85);
                        let scan_range_sq = scan_range * scan_range;

                        if let Some(tidx) = units.resolve(units.attack_target[idx]) {
                            let tdef = registry.get(units.def_id[tidx]);
                            let tlayer = units.effective_layer(tidx, tdef);
                            if is_enemy_fac(units.faction[tidx], my_faction)
                                && can_weapon_hit(weapon, tdef, tlayer)
                            {
                                let d2 = my_pos.distance_squared(units.pos[tidx]);
                                if d2 <= scan_range_sq * 1.4 {
                                    best_target = Some((tidx, units.pos[tidx], d2));
                                }
                            }
                        }

                        if best_target.is_none() {
                            let mut best_d2 = scan_range_sq;
                            let mut found_idx = usize::MAX;
                            grid.query_radius(my_pos, scan_range, |cand_u32| {
                                let cidx = cand_u32 as usize;
                                if cidx == idx || !is_enemy_fac(units.faction[cidx], my_faction) {
                                    return;
                                }
                                let d2 = my_pos.distance_squared(units.pos[cidx]);
                                if d2 < best_d2 {
                                    let cdef = registry.get(units.def_id[cidx]);
                                    let clayer = units.effective_layer(cidx, cdef);
                                    if can_weapon_hit(weapon, cdef, clayer) {
                                        best_d2 = d2;
                                        found_idx = cidx;
                                    }
                                }
                            });
                            if found_idx != usize::MAX {
                                best_target = Some((found_idx, units.pos[found_idx], best_d2));
                            }
                        }
                    }
                }

                // 2. Turret aiming & firing readiness
                let mut desired_turret = my_turret;
                let mut fire_target = None;
                let can_fire_now = completed
                    && (def.domain != MovementDomain::Air
                        || units.altitude[idx] >= AIRBORNE_ALTITUDE_THRESHOLD * 0.6);

                if let (Some(weapon), Some((tidx, tpos, d2))) = (def.weapons.first(), best_target) {
                    let eff_range = weapon.range * range_bonus;
                    let aim_angle = (tpos - my_pos).to_angle();
                    let is_fixed = weapon.turret_fixed || weapon.turret_turn_rate <= 0.0;
                    if !is_fixed {
                        desired_turret =
                            rotate_towards(my_turret, aim_angle, weapon.turret_turn_rate * dt);
                    } else {
                        desired_turret = my_heading;
                    }
                    let in_range = d2 <= eff_range * eff_range;
                    let arc_tol = if is_fixed {
                        weapon.effective_firing_arc_rad()
                    } else {
                        weapon.effective_firing_arc_rad().min(0.35)
                    };
                    let aligned = angle_diff(desired_turret, aim_angle).abs() <= arc_tol;
                    if can_fire_now && in_range && aligned && units.weapon_cd[idx] <= 0.0 {
                        fire_target = Some((tidx, tpos));
                    }
                } else if !def.is_building {
                    desired_turret = rotate_towards(my_turret, my_heading, 2.5 * dt);
                }

                // 3. Movement, Patrol, HoldPosition & Flight State
                if def.is_building || def.speed <= 0.0 {
                    *dec = UnitDecision {
                        desired_vel: Vec2::ZERO,
                        desired_heading: my_heading,
                        desired_turret,
                        fire_target,
                        arrived: false,
                        patrol_flip: false,
                        unreachable: false,
                        wants_airborne: false,
                    };
                    return;
                }

                let mut move_dir = Vec2::ZERO;
                let mut arrived = false;
                let mut patrol_flip = false;
                let mut unreachable = false;
                let order = units.order[idx];
                let is_fixed_wing = def.domain == MovementDomain::Air && !def.vtol;
                let wants_airborne = if is_fixed_wing {
                    units.altitude[idx] > 1.0 || order != OrderKind::Idle || best_target.is_some()
                } else {
                    def.domain == MovementDomain::Air
                        && (order != OrderKind::Idle || best_target.is_some())
                };

                let goal_opt = match order {
                    OrderKind::HoldPosition => None,
                    OrderKind::Move => Some(units.move_target[idx]),
                    OrderKind::AttackMove | OrderKind::Patrol => {
                        if let Some((_, tpos, d2)) = best_target {
                            let w_range = def.weapons.first().map_or(150.0, |w| w.range);
                            // Attack-Move / March leash: engage enemies along route, return to route if target pulls too far
                            let route_dist = my_pos.distance(units.move_target[idx]);
                            let enemy_dist_to_route = tpos.distance(units.move_target[idx]);
                            let too_far_off_route = order == OrderKind::AttackMove
                                && enemy_dist_to_route > route_dist + w_range * 1.45
                                && d2 > (w_range * 1.15).powi(2);
                            if too_far_off_route {
                                Some(units.move_target[idx])
                            } else if d2 <= (w_range * 0.88).powi(2) {
                                if def.domain == MovementDomain::Air {
                                    let tangent = (tpos - my_pos).perp().normalize_or_zero();
                                    Some(my_pos + tangent * 80.0)
                                } else {
                                    None
                                }
                            } else {
                                Some(tpos)
                            }
                        } else {
                            Some(units.move_target[idx])
                        }
                    }
                    OrderKind::AttackTarget => {
                        if let Some((_, tpos, d2)) = best_target {
                            let w_range = def.weapons.first().map_or(150.0, |w| w.range);
                            if d2 > (w_range * 0.85).powi(2) {
                                Some(tpos)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    OrderKind::Idle => None,
                };

                if let Some(goal) = goal_opt {
                    let to_goal = goal - my_pos;
                    let dist = to_goal.length();
                    if order == OrderKind::Patrol && dist < def.radius + 20.0 {
                        patrol_flip = true;
                    } else if dist < def.radius + 14.0 && order == OrderKind::Move && !is_fixed_wing
                    {
                        arrived = true;
                    } else if is_fixed_wing && dist < 85.0 && order == OrderKind::Move {
                        let radial = if dist > 1.0 { to_goal / dist } else { Vec2::X };
                        let tangent = Vec2::new(-radial.y, radial.x);
                        move_dir = (tangent + radial * 0.25).normalize();
                    } else if dist > 1.0 {
                        let gt = map.world_to_tile(goal);
                        let ct = map.world_to_tile(my_pos);
                        // If BFS flow field proves NO connected path exists (e.g. across ocean/cliffs), cancel!
                        if def.domain != MovementDomain::Air
                            && flow_fields.is_unreachable(def.domain, gt, ct)
                        {
                            unreachable = true;
                        } else {
                            let sampled = if def.domain != MovementDomain::Air && dist > 40.0 {
                                flow_fields.sample(def.domain, gt, ct)
                            } else {
                                None
                            };
                            let mut dir = match sampled {
                                Some(v) if v.length_squared() > 0.01 => v,
                                _ => to_goal / dist,
                            };
                            // Local obstacle avoidance fallback if immediate step ahead is blocked by water/cliff
                            if def.domain != MovementDomain::Air
                                && !map.is_passable_world(my_pos + dir * (def.radius + 20.0), def.domain)
                            {
                                let base_a = dir.to_angle();
                                for offset in [0.65f32, -0.65, 1.25, -1.25, 1.8, -1.8] {
                                    let cand = angle_to_vec2(base_a + offset);
                                    if map.is_passable_world(my_pos + cand * (def.radius + 20.0), def.domain) {
                                        dir = cand;
                                        break;
                                    }
                                }
                            }
                            move_dir = dir;
                        }
                    }
                } else if is_fixed_wing && units.altitude[idx] > 1.0 {
                    let anchor = units.move_target[idx];
                    let to_anchor = anchor - my_pos;
                    let d = to_anchor.length();
                    let radial = if d > 1.0 { to_anchor / d } else { Vec2::X };
                    let tangent = Vec2::new(-radial.y, radial.x);
                    let pull = ((d - 90.0) / 90.0).clamp(-0.6, 0.8);
                    move_dir = (tangent + radial * pull).normalize_or_zero();
                }

                // Mass-weighted Boids separation (infantry can NEVER push heavy tanks/mechs!)
                let my_mass = def.effective_mass();
                let sep_radius = def.radius * 2.25;
                let mut sep_force = Vec2::ZERO;
                let mut neighbors = 0u32;
                grid.query_radius(my_pos, sep_radius, |other_u32| {
                    let oidx = other_u32 as usize;
                    if oidx == idx || neighbors >= 10 {
                        return;
                    }
                    let odef = registry.get(units.def_id[oidx]);
                    if (def.domain == MovementDomain::Air) != (odef.domain == MovementDomain::Air) {
                        return;
                    }
                    let delta = my_pos - units.pos[oidx];
                    let d2 = delta.length_squared();
                    let min_sep = def.radius + odef.radius;
                    let o_mass = odef.effective_mass();
                    let mass_weight = (o_mass / (my_mass + o_mass)) * 2.0;
                    if d2 < min_sep * min_sep && d2 > 0.0001 {
                        let d = d2.sqrt();
                        sep_force += (delta / d) * ((min_sep - d) / min_sep) * mass_weight;
                        neighbors += 1;
                    } else if d2 < 0.0001 {
                        sep_force += Vec2::new((idx as f32).sin(), (idx as f32).cos()) * 0.5 * mass_weight;
                        neighbors += 1;
                    }
                });

                let combined = if order == OrderKind::HoldPosition {
                    Vec2::ZERO
                } else {
                    move_dir + sep_force * 1.45
                };
                let terrain_mult = map.terrain_at_world(my_pos).speed_multiplier(def.domain);
                let takeoff_speed_scale = if def.domain == MovementDomain::Air {
                    let frac = (units.altitude[idx] / def.effective_cruise_altitude().max(1.0))
                        .clamp(0.0, 1.0);
                    0.25 + 0.75 * frac
                } else {
                    1.0
                };

                let desired_vel = if combined.length_squared() > 0.001
                    && (def.domain != MovementDomain::Air
                        || units.altitude[idx] > 1.5
                        || wants_airborne)
                {
                    let speed_scale = if move_dir.length_squared() > 0.01 {
                        1.0
                    } else {
                        0.45
                    };
                    combined.normalize()
                        * (def.speed * terrain_mult * speed_scale * takeoff_speed_scale)
                } else {
                    Vec2::ZERO
                };

                let desired_heading = if desired_vel.length_squared() > 16.0 {
                    rotate_towards(my_heading, desired_vel.to_angle(), def.turn_rate * dt)
                } else if let (Some(weapon), Some((_, tpos, _))) =
                    (def.weapons.first(), best_target)
                {
                    // Fixed-hull weapons rotate the entire unit hull to aim at the target!
                    if weapon.turret_fixed || weapon.turret_turn_rate <= 0.0 {
                        rotate_towards(my_heading, (tpos - my_pos).to_angle(), def.turn_rate * dt)
                    } else {
                        my_heading
                    }
                } else {
                    my_heading
                };

                *dec = UnitDecision {
                    desired_vel,
                    desired_heading,
                    desired_turret,
                    fire_target,
                    arrived,
                    patrol_flip,
                    unreachable,
                    wants_airborne,
                };
            });
    }

    fn apply_unit_decisions(&mut self, registry: &DataRegistry, dt: f32) {
        let ww = self.map.world_width() - 16.0;
        let wh = self.map.world_height() - 16.0;

        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let dec = self.decisions_scratch[idx];
            let def = registry.get(self.units.def_id[idx]);

            self.units.heading[idx] = dec.desired_heading;
            self.units.turret_angle[idx] = dec.desired_turret;
            if dec.unreachable {
                if self.units.order[idx] == OrderKind::Patrol {
                    let cur = self.units.patrol_cursor[idx];
                    if cur < self.units.patrol_waypoints[idx].len() {
                        self.units.patrol_waypoints[idx].remove(cur);
                    }
                    if self.units.patrol_waypoints[idx].len() < 2 {
                        self.units.patrol_waypoints[idx].clear();
                        self.units.order[idx] = OrderKind::Idle;
                    } else {
                        let next = cur % self.units.patrol_waypoints[idx].len();
                        self.units.patrol_cursor[idx] = next;
                        self.units.move_target[idx] = self.units.patrol_waypoints[idx][next];
                    }
                } else {
                    // Truly unreachable destination -> cleanly cancel Move / AttackMove order!
                    self.units.order[idx] = OrderKind::Idle;
                }
            } else if dec.arrived {
                self.units.order[idx] = OrderKind::Idle;
            } else if dec.patrol_flip {
                let wps = &self.units.patrol_waypoints[idx];
                if !wps.is_empty() {
                    let next = (self.units.patrol_cursor[idx] + 1) % wps.len();
                    self.units.patrol_cursor[idx] = next;
                    self.units.move_target[idx] = wps[next];
                }
            }

            if def.domain == MovementDomain::Air {
                let target_alt = if dec.wants_airborne {
                    def.effective_cruise_altitude()
                } else {
                    0.0
                };
                let cur_alt = self.units.altitude[idx];
                if cur_alt < target_alt {
                    let next_alt = (cur_alt + def.climb_rate * dt).min(target_alt);
                    self.units.altitude[idx] = next_alt;
                    self.units.flight_state[idx] = if next_alt >= target_alt - 0.5 {
                        FlightState::Airborne
                    } else {
                        FlightState::TakingOff
                    };
                } else if cur_alt > target_alt {
                    let next_alt = (cur_alt - def.climb_rate * 0.75 * dt).max(0.0);
                    self.units.altitude[idx] = next_alt;
                    self.units.flight_state[idx] = if next_alt <= 0.2 {
                        FlightState::Grounded
                    } else {
                        FlightState::Landing
                    };
                }
            }

            // Silky-smooth velocity acceleration/deceleration & heading interpolation!
            if !def.is_building {
                let smooth_v = self.units.vel[idx]
                    .lerp(dec.desired_vel, (def.acceleration * dt).min(1.0));
                if smooth_v.length_squared() > 0.04 {
                    let prev = self.units.pos[idx];
                    let next_pos = Vec2::new(
                        (prev.x + smooth_v.x * dt).clamp(16.0, ww),
                        (prev.y + smooth_v.y * dt).clamp(16.0, wh),
                    );
                    if self.map.is_passable_world(next_pos, def.domain) {
                        self.units.pos[idx] = next_pos;
                        self.units.vel[idx] = smooth_v;
                    } else {
                        let try_x = Vec2::new(next_pos.x, prev.y);
                        let try_y = Vec2::new(prev.x, next_pos.y);
                        if self.map.is_passable_world(try_x, def.domain) {
                            self.units.pos[idx] = try_x;
                            self.units.vel[idx] = Vec2::new(smooth_v.x, 0.0);
                        } else if self.map.is_passable_world(try_y, def.domain) {
                            self.units.pos[idx] = try_y;
                            self.units.vel[idx] = Vec2::new(0.0, smooth_v.y);
                        } else {
                            self.units.vel[idx] = Vec2::ZERO;
                        }
                    }

                    let moved = self.units.pos[idx].distance(prev);
                    self.units.anim_phase[idx] += moved * 0.18;

                    if def.vfx_kind != MovementVfxKind::None
                        && (def.domain != MovementDomain::Air || self.units.altitude[idx] > 2.0)
                    {
                        self.units.vfx_timer[idx] -= dt;
                        if self.units.vfx_timer[idx] <= 0.0 {
                            let load_scale = if self.units.alive_count > 3000 { 2.5 } else { 1.0 };
                            let base_interval = match def.vfx_kind {
                                MovementVfxKind::InfantryFootsteps => 0.24,
                                MovementVfxKind::WheeledTracks | MovementVfxKind::TankTreads => 0.14,
                                MovementVfxKind::MechStomp => 0.34,
                                MovementVfxKind::NavalLightWake | MovementVfxKind::NavalHeavyWake => 0.10,
                                MovementVfxKind::SubmarineBubbles => 0.18,
                                MovementVfxKind::JetContrail => 0.08,
                                MovementVfxKind::RotorWash | MovementVfxKind::HoverGlow => 0.14,
                                MovementVfxKind::None => 1.0,
                            };
                            self.units.vfx_timer[idx] = base_interval * load_scale;
                            if self.vfx_events.len() < 4096 {
                                let terrain = self.map.terrain_at_world(self.units.pos[idx]);
                                self.vfx_events.push(VfxEvent::MovementTrail {
                                    pos: self.units.pos[idx],
                                    heading: self.units.heading[idx],
                                    vfx_kind: def.vfx_kind,
                                    terrain,
                                    size: def.visual_size,
                                });
                            }
                        }
                    }
                } else {
                    self.units.vel[idx] = Vec2::ZERO;
                }
            }

            // Fire primary weapon (supports charge_time, custom barrel_fire_order, barrel_delay & fixed-hull!)
            if let (Some(weapon), Some((tidx, tpos))) = (def.weapons.first(), dec.fire_target) {
                let vet_cd_mult = 1.0 / (1.0 + self.units.rank[idx] as f32 * 0.12);
                let mut ready = true;
                if weapon.charge_time > 0.0 {
                    self.units.weapon_charge[idx] += dt;
                    if self.units.weapon_charge[idx] < weapon.charge_time {
                        ready = false;
                    } else {
                        self.units.weapon_charge[idx] = 0.0;
                    }
                }
                if ready {
                    let hull_fwd = angle_to_vec2(self.units.heading[idx]);
                    let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
                    let mount_world = self.units.pos[idx]
                        + hull_fwd * weapon.mount_offset[0]
                        + hull_right * weapon.mount_offset[1];
                    let is_fixed = weapon.turret_fixed || weapon.turret_turn_rate <= 0.0;
                    let fire_angle = if is_fixed {
                        self.units.heading[idx]
                    } else {
                        self.units.turret_angle[idx]
                    };
                    let shots = if weapon.fire_mode == BarrelFireMode::Alternating {
                        1
                    } else {
                        weapon.burst_count
                    };
                    let cursor = self.units.barrel_cursor[idx];
                    self.fire_weapon_mount(idx, weapon, mount_world, fire_angle, tidx, tpos, cursor, shots);
                    let next_cursor = cursor.wrapping_add(shots);
                    self.units.barrel_cursor[idx] = next_cursor;

                    let seq_len = if !weapon.barrel_fire_order.is_empty() {
                        weapon.barrel_fire_order.len()
                    } else {
                        weapon.muzzle_points.len().max(1)
                    };
                    let use_stagger = weapon.fire_mode == BarrelFireMode::Alternating
                        && weapon.barrel_delay > 0.0
                        && seq_len > 1
                        && (next_cursor as usize) % seq_len != 0;
                    self.units.weapon_cd[idx] = if use_stagger {
                        weapon.barrel_delay * vet_cd_mult
                    } else {
                        weapon.cooldown * vet_cd_mult
                    };
                }
            } else if self.units.weapon_charge[idx] > 0.0 {
                self.units.weapon_charge[idx] = (self.units.weapon_charge[idx] - dt * 2.0).max(0.0);
            }

            // Update & fire independent EXTRA TURRETS (weapons 1..N, e.g. Battleship rear 406mm & AA deck gun!)
            if def.weapons.len() > 1 && self.units.build_completion[idx] >= 0.99 {
                let hull_fwd = angle_to_vec2(self.units.heading[idx]);
                let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
                let my_fac = self.units.faction[idx];
                let vet_cd_mult = 1.0 / (1.0 + self.units.rank[idx] as f32 * 0.12);

                for w_i in 1..def.weapons.len() {
                    let weapon = &def.weapons[w_i];
                    let extra_idx = w_i - 1;
                    if extra_idx >= self.units.extra_turrets[idx].len() {
                        break;
                    }
                    if self.units.extra_turrets[idx][extra_idx].cooldown > 0.0 {
                        self.units.extra_turrets[idx][extra_idx].cooldown =
                            (self.units.extra_turrets[idx][extra_idx].cooldown - dt).max(0.0);
                    }
                    let mount_world = self.units.pos[idx]
                        + hull_fwd * weapon.mount_offset[0]
                        + hull_right * weapon.mount_offset[1];
                    let range_sq = weapon.range * weapon.range;
                    let mut best: Option<(usize, Vec2, f32)> = None;
                    self.unit_grid.query_radius(mount_world, weapon.range, |c_u32| {
                        let cidx = c_u32 as usize;
                        if cidx == idx || !self.units.alive[cidx] || !self.is_enemy(self.units.faction[cidx], my_fac) {
                            return;
                        }
                        let d2 = mount_world.distance_squared(self.units.pos[cidx]);
                        if d2 <= range_sq && best.map_or(true, |(_, _, bd)| d2 < bd) {
                            let cdef = registry.get(self.units.def_id[cidx]);
                            let clayer = self.units.effective_layer(cidx, cdef);
                            if can_weapon_hit(weapon, cdef, clayer) {
                                best = Some((cidx, self.units.pos[cidx], d2));
                            }
                        }
                    });

                    if let Some((tidx, tpos, _)) = best {
                        let aim = (tpos - mount_world).to_angle();
                        let is_fixed = weapon.turret_fixed || weapon.turret_turn_rate <= 0.0;
                        let cur_ang = self.units.extra_turrets[idx][extra_idx].angle;
                        let new_ang = if is_fixed {
                            self.units.heading[idx]
                        } else {
                            rotate_towards(cur_ang, aim, weapon.turret_turn_rate * dt)
                        };
                        self.units.extra_turrets[idx][extra_idx].angle = new_ang;
                        let arc_tol = if is_fixed {
                            weapon.effective_firing_arc_rad()
                        } else {
                            weapon.effective_firing_arc_rad().min(0.35)
                        };
                        if angle_diff(new_ang, aim).abs() <= arc_tol
                            && self.units.extra_turrets[idx][extra_idx].cooldown <= 0.0
                        {
                            let mut ready = true;
                            if weapon.charge_time > 0.0 {
                                self.units.extra_turrets[idx][extra_idx].charge += dt;
                                if self.units.extra_turrets[idx][extra_idx].charge < weapon.charge_time {
                                    ready = false;
                                } else {
                                    self.units.extra_turrets[idx][extra_idx].charge = 0.0;
                                }
                            }
                            if ready {
                                let shots = if weapon.fire_mode == BarrelFireMode::Alternating {
                                    1
                                } else {
                                    weapon.burst_count
                                };
                                let cursor = self.units.extra_turrets[idx][extra_idx].barrel_cursor;
                                self.fire_weapon_mount(
                                    idx,
                                    weapon,
                                    mount_world,
                                    new_ang,
                                    tidx,
                                    tpos,
                                    cursor,
                                    shots,
                                );
                                let next_cursor = cursor.wrapping_add(shots);
                                self.units.extra_turrets[idx][extra_idx].barrel_cursor = next_cursor;
                                let seq_len = if !weapon.barrel_fire_order.is_empty() {
                                    weapon.barrel_fire_order.len()
                                } else {
                                    weapon.muzzle_points.len().max(1)
                                };
                                let use_stagger = weapon.fire_mode == BarrelFireMode::Alternating
                                    && weapon.barrel_delay > 0.0
                                    && seq_len > 1
                                    && (next_cursor as usize) % seq_len != 0;
                                self.units.extra_turrets[idx][extra_idx].cooldown = if use_stagger {
                                    weapon.barrel_delay * vet_cd_mult
                                } else {
                                    weapon.cooldown * vet_cd_mult
                                };
                            }
                        }
                    } else {
                        let cur_ang = self.units.extra_turrets[idx][extra_idx].angle;
                        self.units.extra_turrets[idx][extra_idx].angle =
                            rotate_towards(cur_ang, self.units.heading[idx], 2.0 * dt);
                        if self.units.extra_turrets[idx][extra_idx].charge > 0.0 {
                            self.units.extra_turrets[idx][extra_idx].charge =
                                (self.units.extra_turrets[idx][extra_idx].charge - dt * 2.0).max(0.0);
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fire_weapon_mount(
        &mut self,
        idx: usize,
        weapon: &WeaponDef,
        mount_world: Vec2,
        fire_angle: f32,
        tidx: usize,
        tpos: Vec2,
        barrel_cursor: u8,
        shots: u8,
    ) {
        let fwd = angle_to_vec2(fire_angle);
        let right = Vec2::new(-fwd.y, fwd.x);
        let target_uid = self.units.unit_id(tidx);
        let source_uid = self.units.unit_id(idx);
        let proj_size = weapon
            .projectile_size
            .unwrap_or_else(|| default_caliber_size(weapon.projectile_kind));

        for b in 0..shots {
            let barrel_idx = barrel_cursor.wrapping_add(b) as usize;
            let [m_fwd, m_lat] = weapon.muzzle_for_shot(barrel_idx);
            let muzzle_pos = mount_world + fwd * m_fwd + right * m_lat;

            if self.vfx_events.len() < 6000 {
                self.vfx_events.push(VfxEvent::MuzzleFlash {
                    pos: muzzle_pos,
                    angle: fire_angle,
                    kind: weapon.projectile_kind,
                    scale: weapon.muzzle_flash_scale,
                });
            }

            let spread = if weapon.burst_spread > 0.0 {
                self.rng.range_f32(-weapon.burst_spread, weapon.burst_spread)
            } else {
                0.0
            };
            let aim_target = if weapon.inaccuracy_radius > 0.0 {
                let ang = self.rng.range_f32(0.0, std::f32::consts::TAU);
                let rad = self.rng.range_f32(0.0, 1.0).sqrt() * weapon.inaccuracy_radius;
                tpos + Vec2::new(ang.cos() * rad, ang.sin() * rad)
            } else {
                tpos
            };
            let dist = muzzle_pos.distance(aim_target).max(16.0);
            let total_flight_time = (dist / weapon.projectile_speed.max(1.0)).max(0.05);
            let vel = if weapon.ballistic_arc > 0.0 {
                (aim_target - muzzle_pos) / total_flight_time
            } else {
                angle_to_vec2(fire_angle + spread) * weapon.projectile_speed
            };
            let max_life = (weapon.range * 1.45 / weapon.projectile_speed.max(1.0)).min(6.0);
            let life = if weapon.ballistic_arc > 0.0 {
                total_flight_time + 0.05
            } else {
                (total_flight_time + 0.35).min(max_life)
            };
            self.projectiles.push(Projectile {
                alive: true,
                faction: self.units.faction[idx],
                source_unit: source_uid,
                pos: muzzle_pos,
                prev_pos: muzzle_pos,
                vel,
                target_pos: aim_target,
                target_unit: target_uid,
                speed: weapon.projectile_speed,
                damage: weapon.damage,
                armor_pen: weapon.armor_pen,
                shield_pierce: weapon.shield_pierce,
                splash_radius: weapon.splash_radius,
                kind: weapon.projectile_kind,
                visual_size: proj_size,
                interceptable: weapon.interceptable,
                can_hit_air: weapon.can_hit_air,
                can_hit_submerged: weapon.can_hit_submerged,
                ballistic_arc: weapon.ballistic_arc,
                total_flight_time,
                elapsed_flight: 0.0,
                height: 0.0,
                life,
            });
        }
    }

    fn update_point_defense(&mut self, registry: &DataRegistry, _dt: f32) {
        if self.projectiles.is_empty() {
            return;
        }
        let mut intercepted_indices: Vec<(usize, FactionId, Vec2, [f32; 4])> = Vec::new();

        for idx in 0..self.units.len() {
            if !self.units.alive[idx]
                || self.units.build_completion[idx] < 0.99
                || self.units.pd_cd[idx] > 0.0
            {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            let Some(pd) = &def.point_defense else {
                continue;
            };
            let my_pos = self.units.pos[idx];
            let my_faction = self.units.faction[idx];
            let range_sq = pd.range * pd.range;
            let mut shots_left = pd.burst;

            self.proj_grid.query_radius(my_pos, pd.range, |pidx_u32| {
                if shots_left == 0 {
                    return;
                }
                let pidx = pidx_u32 as usize;
                let p = &self.projectiles[pidx];
                if p.alive
                    && p.interceptable
                    && self.is_enemy(p.faction, my_faction)
                    && my_pos.distance_squared(p.pos) <= range_sq
                {
                    intercepted_indices.push((pidx, my_faction, my_pos, pd.beam_color));
                    shots_left -= 1;
                }
            });

            if shots_left < pd.burst {
                self.units.pd_cd[idx] = pd.cooldown;
            }
        }

        for (pidx, pd_fac, from_pos, color) in intercepted_indices {
            if self.projectiles[pidx].alive {
                let to_pos = self.projectiles[pidx].pos;
                self.projectiles[pidx].alive = false;
                self.metrics.interceptions_total += 1;
                if (pd_fac.0 as usize) < MAX_FACTIONS {
                    self.faction_stats[pd_fac.0 as usize].pd_intercepts += 1;
                }
                if self.vfx_events.len() < 7500 {
                    self.vfx_events.push(VfxEvent::PointDefenseBeam {
                        from: from_pos,
                        to: to_pos,
                        color,
                    });
                    self.vfx_events.push(VfxEvent::InterceptionBurst { pos: to_pos });
                }
            }
        }
    }

    fn update_projectiles(&mut self, registry: &DataRegistry, dt: f32) {
        let mut hits: Vec<(
            Vec2,
            FactionId,
            UnitId,
            f32,
            f32,
            f32,
            f32,
            bool,
            bool,
            Option<usize>,
        )> = Vec::new();

        for p in &mut self.projectiles {
            if !p.alive {
                continue;
            }
            p.prev_pos = p.pos;
            p.life -= dt;
            p.elapsed_flight += dt;

            if p.ballistic_arc > 0.0 {
                let t = (p.elapsed_flight / p.total_flight_time.max(0.05)).clamp(0.0, 1.0);
                p.height = 4.0 * p.ballistic_arc * t * (1.0 - t);
                p.pos += p.vel * dt;
                if t >= 1.0 || p.life <= 0.0 {
                    p.alive = false;
                    p.height = 0.0;
                    hits.push((
                        p.pos,
                        p.faction,
                        p.source_unit,
                        p.damage,
                        p.armor_pen,
                        p.shield_pierce,
                        p.splash_radius.max(18.0),
                        p.can_hit_air,
                        p.can_hit_submerged,
                        None,
                    ));
                }
                continue;
            }

            if matches!(p.kind, ProjectileKind::Missile | ProjectileKind::Torpedo) {
                if let Some(tidx) = self.units.resolve(p.target_unit) {
                    p.target_pos = self.units.pos[tidx];
                    let desired = (p.target_pos - p.pos).normalize_or_zero() * p.speed;
                    p.vel = p.vel.lerp(desired, (dt * 7.5).min(1.0)).normalize_or_zero() * p.speed;
                }
            }

            p.pos += p.vel * dt;

            let mut hit_unit: Option<usize> = None;
            if let Some(tidx) = self.units.resolve(p.target_unit) {
                let tr = registry.get(self.units.def_id[tidx]).radius + 6.0;
                if p.pos.distance_squared(self.units.pos[tidx]) <= tr * tr {
                    hit_unit = Some(tidx);
                }
            }

            if hit_unit.is_some() || p.life <= 0.0 {
                p.alive = false;
                hits.push((
                    p.pos,
                    p.faction,
                    p.source_unit,
                    p.damage,
                    p.armor_pen,
                    p.shield_pierce,
                    p.splash_radius,
                    p.can_hit_air,
                    p.can_hit_submerged,
                    hit_unit,
                ));
            }
        }

        for (
            pos,
            src_faction,
            source_unit,
            damage,
            armor_pen,
            shield_pierce,
            splash,
            can_hit_air,
            can_hit_sub,
            direct_idx,
        ) in hits
        {
            if splash > 1.0 {
                let mut victims = Vec::new();
                self.unit_grid.query_radius(pos, splash, |uidx| {
                    let i = uidx as usize;
                    if self.units.alive[i] && self.is_enemy(self.units.faction[i], src_faction) {
                        let d = registry.get(self.units.def_id[i]);
                        let eff_layer = self.units.effective_layer(i, d);
                        let is_airborne = eff_layer >= LayerId::LOW_AIR;
                        if (!is_airborne || can_hit_air)
                            && (!d.is_submersible || can_hit_sub)
                            && self.units.pos[i].distance(pos) <= splash + d.radius
                        {
                            victims.push(i);
                        }
                    }
                });
                for v in victims {
                    let dist = self.units.pos[v].distance(pos);
                    let falloff = (1.0 - (dist / (splash + 12.0)).clamp(0.0, 0.7)).max(0.3);
                    self.apply_damage(
                        v,
                        src_faction,
                        source_unit,
                        damage * falloff,
                        armor_pen,
                        shield_pierce,
                        registry,
                    );
                }
                if self.vfx_events.len() < 8000 {
                    let on_water = self.map.terrain_at_world(pos).is_water();
                    self.vfx_events.push(VfxEvent::Explosion {
                        pos,
                        radius: splash,
                        on_water,
                    });
                }
            } else if let Some(v) = direct_idx {
                self.apply_damage(
                    v,
                    src_faction,
                    source_unit,
                    damage,
                    armor_pen,
                    shield_pierce,
                    registry,
                );
            }
        }

        self.projectiles.retain(|p| p.alive);
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_damage(
        &mut self,
        target_idx: usize,
        src_faction: FactionId,
        attacker_id: UnitId,
        raw_damage: f32,
        armor_pen: f32,
        shield_pierce: f32,
        registry: &DataRegistry,
    ) {
        if !self.units.alive[target_idx] {
            return;
        }
        let target_faction = self.units.faction[target_idx];
        let target_pos = self.units.pos[target_idx];
        let pierce_frac = shield_pierce.clamp(0.0, 1.0);
        let piercing_dmg = raw_damage * pierce_frac;
        let mut shieldable = raw_damage - piercing_dmg;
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
            let effective_armor = (def.armor - armor_pen).max(0.0);
            let mitigated = hull_incoming * (100.0 / (100.0 + effective_armor * 4.5));
            self.units.hp[target_idx] -= mitigated;
            total_dealt += mitigated;
        }

        let sf = src_faction.0 as usize;
        if sf < MAX_FACTIONS {
            self.faction_stats[sf].damage_dealt += total_dealt as f64;
        }

        if self.units.hp[target_idx] <= 0.0 {
            let on_water = self.map.terrain_at_world(target_pos).is_water();
            let exp_r = def.visual_size * 0.75;
            let bounty_xp = def.cost * 0.25;
            let was_building = def.is_building;
            self.units.despawn(target_idx);
            self.metrics.units_destroyed_total += 1;

            let tf = target_faction.0 as usize;
            if tf < MAX_FACTIONS {
                if was_building {
                    self.faction_stats[tf].buildings_lost += 1;
                } else {
                    self.faction_stats[tf].units_lost += 1;
                }
            }
            if sf < MAX_FACTIONS {
                self.faction_stats[sf].units_killed += 1;
            }

            // Award veterancy XP to killer!
            if let Some(kidx) = self.units.resolve(attacker_id) {
                self.units.xp[kidx] += bounty_xp;
                let new_rank = if self.units.xp[kidx] >= 450.0 {
                    3
                } else if self.units.xp[kidx] >= 200.0 {
                    2
                } else if self.units.xp[kidx] >= 75.0 {
                    1
                } else {
                    0
                };
                if new_rank > self.units.rank[kidx] {
                    self.units.rank[kidx] = new_rank;
                    let kdef = registry.get(self.units.def_id[kidx]);
                    self.units.hp[kidx] = (self.units.hp[kidx] + kdef.max_hp * 0.12)
                        .min(self.units.effective_max_hp(kidx, kdef));
                }
            }

            if self.vfx_events.len() < 8000 {
                self.vfx_events.push(VfxEvent::Explosion {
                    pos: target_pos,
                    radius: exp_r,
                    on_water,
                });
            }
        }
    }
}

#[inline]
fn can_weapon_hit(weapon: &WeaponDef, target: &ironfront_data::UnitDef, target_layer: LayerId) -> bool {
    if let Some(min_l) = weapon.min_target_layer {
        if target_layer.0 < min_l {
            return false;
        }
    }
    if let Some(max_l) = weapon.max_target_layer {
        if target_layer.0 > max_l {
            return false;
        }
    }
    if target_layer <= LayerId::SUBMERGED {
        return weapon.can_hit_submerged;
    }
    if target_layer >= LayerId::LOW_AIR {
        return weapon.can_hit_air;
    }
    match target.domain {
        MovementDomain::Land
        | MovementDomain::Amphibious
        | MovementDomain::Building
        | MovementDomain::Air => weapon.can_hit_land,
        MovementDomain::Sea => weapon.can_hit_sea,
    }
}

#[inline]
fn default_caliber_size(kind: ProjectileKind) -> [f32; 2] {
    match kind {
        ProjectileKind::Bullet => [5.0, 1.4],
        ProjectileKind::Shell => [10.0, 2.8],
        ProjectileKind::Missile => [10.5, 2.8],
        ProjectileKind::Torpedo => [10.0, 2.6],
        ProjectileKind::Laser => [18.0, 2.2],
        ProjectileKind::Plasma => [9.0, 4.0],
        ProjectileKind::Railgun => [24.0, 3.2],
        ProjectileKind::Bomb => [7.0, 4.5],
    }
}
