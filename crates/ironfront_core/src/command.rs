use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{FactionId, UnitDefId, UnitId, MAX_FACTIONS};

/// Official hand-crafted maps + Custom Procedural Seed map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MapPreset {
    #[default]
    ArchipelagoStrait,
    TwinShores,
    UrbanCitadel,
    HighlandValleys,
    OceanicIslands,
    FrozenFrontier,
    CustomSeed,
}

impl MapPreset {
    pub const ALL: [Self; 7] = [
        Self::ArchipelagoStrait,
        Self::TwinShores,
        Self::UrbanCitadel,
        Self::HighlandValleys,
        Self::OceanicIslands,
        Self::FrozenFrontier,
        Self::CustomSeed,
    ];

    pub fn is_custom_seed(self) -> bool {
        self == Self::CustomSeed
    }

    /// Fixed canonical seed for official maps (so official maps are deterministic & never need a seed box).
    pub fn canonical_seed(self) -> u64 {
        match self {
            Self::ArchipelagoStrait => 2026_0101,
            Self::TwinShores => 2026_0202,
            Self::UrbanCitadel => 2026_0303,
            Self::HighlandValleys => 2026_0404,
            Self::OceanicIslands => 2026_0505,
            Self::FrozenFrontier => 2026_0606,
            Self::CustomSeed => 2026_1206,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ArchipelagoStrait => "官方图: 海峡群岛 (海陆空均衡)",
            Self::TwinShores => "官方图: 双岸对峙 (跨海大桥/登陆)",
            Self::UrbanCitadel => "官方图: 钢铁都会 (城市街道/要塞)",
            Self::HighlandValleys => "官方图: 高地峡谷 (陆战/斜坡高地)",
            Self::OceanicIslands => "官方图: 群岛海战 (海空决战)",
            Self::FrozenFrontier => "官方图: 极地冻原 (雪原装甲会战)",
            Self::CustomSeed => "自定义种子地图 (自由调节参数)",
        }
    }

    /// Hand-crafted, balanced, guaranteed-open normalized (0..1) spawn coordinates for up to 10 players.
    /// Pair ordering: (P1, P2) are primary opposite corners/sides, then P3..P10 fill symmetrically.
    pub fn official_spawns(self) -> [[f32; 2]; MAX_FACTIONS] {
        match self {
            Self::ArchipelagoStrait => [
                [0.14, 0.14], // P1 NW Mainland
                [0.86, 0.86], // P2 SE Mainland
                [0.14, 0.44], // P3 W Coast
                [0.86, 0.56], // P4 E Coast
                [0.44, 0.14], // P5 N Coast
                [0.56, 0.86], // P6 S Coast
                [0.14, 0.76], // P7 SW Island
                [0.86, 0.24], // P8 NE Island
                [0.28, 0.28], // P9 NW Forward
                [0.72, 0.72], // P10 SE Forward
            ],
            Self::TwinShores => [
                [0.15, 0.22], // P1 West North
                [0.85, 0.78], // P2 East South
                [0.15, 0.78], // P3 West South
                [0.85, 0.22], // P4 East North
                [0.14, 0.50], // P5 West Mid
                [0.86, 0.50], // P6 East Mid
                [0.28, 0.16], // P7 NW Bridgehead
                [0.72, 0.84], // P8 SE Bridgehead
                [0.28, 0.84], // P9 SW Bridgehead
                [0.72, 0.16], // P10 NE Bridgehead
            ],
            Self::UrbanCitadel => [
                [0.14, 0.14],
                [0.86, 0.86],
                [0.86, 0.14],
                [0.14, 0.86],
                [0.50, 0.12],
                [0.50, 0.88],
                [0.12, 0.50],
                [0.88, 0.50],
                [0.24, 0.24],
                [0.76, 0.76],
            ],
            Self::HighlandValleys => [
                [0.15, 0.15],
                [0.85, 0.85],
                [0.16, 0.52],
                [0.84, 0.48],
                [0.52, 0.16],
                [0.48, 0.84],
                [0.18, 0.82],
                [0.82, 0.18],
                [0.30, 0.22],
                [0.70, 0.78],
            ],
            Self::OceanicIslands => [
                [0.14, 0.50],
                [0.86, 0.50],
                [0.22, 0.20],
                [0.78, 0.80],
                [0.22, 0.80],
                [0.78, 0.20],
                [0.50, 0.14],
                [0.50, 0.86],
                [0.32, 0.15],
                [0.68, 0.85],
            ],
            Self::FrozenFrontier => [
                [0.14, 0.50],
                [0.86, 0.50],
                [0.16, 0.20],
                [0.84, 0.80],
                [0.16, 0.80],
                [0.84, 0.20],
                [0.32, 0.14],
                [0.68, 0.86],
                [0.32, 0.86],
                [0.68, 0.14],
            ],
            Self::CustomSeed => [
                [0.14, 0.14],
                [0.86, 0.86],
                [0.86, 0.14],
                [0.14, 0.86],
                [0.50, 0.14],
                [0.50, 0.86],
                [0.14, 0.50],
                [0.86, 0.50],
                [0.30, 0.16],
                [0.70, 0.84],
            ],
        }
    }
}

/// Distinct terrain generator templates for Custom Seed maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CustomMapArchetype {
    #[default]
    Continents,
    Archipelago,
    RiverValley,
    HighlandPlateau,
    PangeaLand,
    RingAtoll,
}

impl CustomMapArchetype {
    pub const ALL: [Self; 6] = [
        Self::Continents,
        Self::Archipelago,
        Self::RiverValley,
        Self::HighlandPlateau,
        Self::PangeaLand,
        Self::RingAtoll,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Continents => "随机大陆 (海陆均衡)",
            Self::Archipelago => "碎裂群岛 (多岛海空战)",
            Self::RiverValley => "双河裂谷 (河道桥头堡)",
            Self::HighlandPlateau => "高原山地 (多高地斜坡)",
            Self::PangeaLand => "广袤陆原 (纯陆地装甲战)",
            Self::RingAtoll => "环形礁湖 (环海中央岛)",
        }
    }
}

/// Starting unit/building loadout preset selectable in the Match Room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StartingForcePreset {
    /// Clean classic RTS opening: 1 Command HQ + 1 Builder.
    #[default]
    StandardBase,
    /// Fast economy start: HQ + 2 Extractors + 2 Builders.
    BaseAndExtractors,
    /// Skirmish opening: HQ + Land Factory + 2 Builders + small vanguard.
    SkirmishForce,
    /// Full unit & building showcase sandbox (for testing mods/units).
    SandboxShowcase,
}

impl StartingForcePreset {
    pub const ALL: [Self; 4] = [
        Self::StandardBase,
        Self::BaseAndExtractors,
        Self::SkirmishForce,
        Self::SandboxShowcase,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::StandardBase => "标准开局 (仅基地 + 1 建造者)",
            Self::BaseAndExtractors => "快速经济 (基地 + 2 矿井 + 2 建造者)",
            Self::SkirmishForce => "前线遭遇 (基地 + 兵工厂 + 先锋小队)",
            Self::SandboxShowcase => "全兵种测试沙盒 (所有建筑与单位)",
        }
    }
}

/// Customizable seed map generator parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapGenConfig {
    pub width: usize,
    pub height: usize,
    pub seed: u64,
    pub preset: MapPreset,
    /// Terrain archetype used when `preset == MapPreset::CustomSeed`.
    #[serde(default)]
    pub custom_archetype: CustomMapArchetype,
    /// Offset applied to water threshold (-0.15 = drier, +0.15 = more ocean).
    pub water_bias: f32,
    /// Multiplier for highland plateaus (0.0 = flat, 1.0 = normal, 1.6 = mountainous).
    pub highland_scale: f32,
    /// When true, uses `custom_spawns` normalized (0..1) coordinates instead of preset defaults.
    #[serde(default)]
    pub use_custom_spawns: bool,
    /// Custom normalized spawn points (0.08..=0.92) for up to 10 factions.
    #[serde(default = "default_custom_spawns")]
    pub custom_spawns: [[f32; 2]; MAX_FACTIONS],
    /// When true, uses `custom_resource_nodes` normalized (0..1) coordinates instead of generated veins.
    #[serde(default)]
    pub use_custom_resource_nodes: bool,
    /// Map-author custom strategic mineral vein coordinates (normalized 0.04..=0.96).
    #[serde(default)]
    pub custom_resource_nodes: Vec<[f32; 2]>,
}

fn default_custom_spawns() -> [[f32; 2]; MAX_FACTIONS] {
    MapPreset::CustomSeed.official_spawns()
}

impl Default for MapGenConfig {
    fn default() -> Self {
        Self {
            width: 160,
            height: 160,
            seed: 2026_1206,
            preset: MapPreset::ArchipelagoStrait,
            custom_archetype: CustomMapArchetype::Continents,
            water_bias: 0.0,
            highland_scale: 1.0,
            use_custom_spawns: false,
            custom_spawns: default_custom_spawns(),
            use_custom_resource_nodes: false,
            custom_resource_nodes: Vec::new(),
        }
    }
}

/// High-level player/Bot commands. Serializable to JSON for external AI Bots, replays, and lockstep.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SimCommand {
    Move {
        faction: FactionId,
        units: Vec<UnitId>,
        target: Vec2,
        attack_move: bool,
    },
    Patrol {
        faction: FactionId,
        units: Vec<UnitId>,
        target: Vec2,
        /// If true (Shift-click), appends `target` to the existing multi-point patrol loop!
        #[serde(default)]
        append: bool,
    },
    HoldPosition {
        faction: FactionId,
        units: Vec<UnitId>,
    },
    AttackTarget {
        faction: FactionId,
        units: Vec<UnitId>,
        target: UnitId,
    },
    Stop {
        faction: FactionId,
        units: Vec<UnitId>,
    },
    BuildStructure {
        faction: FactionId,
        builders: Vec<UnitId>,
        def_id: UnitDefId,
        pos: Vec2,
    },
    QueueProduction {
        faction: FactionId,
        factory: UnitId,
        def_id: UnitDefId,
        count: u16,
    },
    /// Cancel 1 queued unit of `def_id` on `factory` and refund 100% of its cost!
    CancelProduction {
        faction: FactionId,
        factory: UnitId,
        def_id: UnitDefId,
    },
    /// Sell / reclaim owned buildings for 75% credit refund (100% if barely started blueprint).
    SellBuilding {
        faction: FactionId,
        buildings: Vec<UnitId>,
    },
    SetRallyPoint {
        faction: FactionId,
        factory: UnitId,
        target: Vec2,
    },
    /// Cast a data-driven or scripted active unit ability (`[[abilities]]` in unit TOML).
    CastAbility {
        faction: FactionId,
        units: Vec<UnitId>,
        ability_id: String,
        #[serde(default)]
        target_pos: Option<Vec2>,
    },
    /// Deterministic Mod UI action triggered by clicking a custom button in a Mod panel (`ui/panels/*.toml`).
    ModUiAction {
        faction: FactionId,
        panel_id: String,
        action_id: String,
        #[serde(default)]
        target_pos: Option<Vec2>,
    },
    /// Order land/amphibious units to board a friendly transport (`transport_capacity > 0`).
    LoadIntoTransport {
        faction: FactionId,
        units: Vec<UnitId>,
        transport: UnitId,
    },
    /// Order friendly transport(s) to unload carried cargo (at `target` or immediately in-place).
    UnloadTransport {
        faction: FactionId,
        transports: Vec<UnitId>,
        #[serde(default)]
        target: Option<Vec2>,
    },
    SpawnStressArmy {
        faction: FactionId,
        center: Vec2,
        count: usize,
        spread: f32,
    },
}
