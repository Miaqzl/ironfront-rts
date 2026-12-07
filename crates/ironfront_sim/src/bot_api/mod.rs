pub mod builtin;
pub mod external;

pub use builtin::BuiltinTacticalBot;
pub use external::{discover_external_bots, BotManifest, DiscoveredBot, ExternalProcessBot};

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
        } else if !respect_fog || world.is_unit_visible_to(idx, faction, registry) {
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
