use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{FactionId, UnitDefId, UnitId};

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
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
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
    SetRallyPoint {
        faction: FactionId,
        factory: UnitId,
        target: Vec2,
    },
    SpawnStressArmy {
        faction: FactionId,
        center: Vec2,
        count: usize,
        spread: f32,
    },
}
