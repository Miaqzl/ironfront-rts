use serde::{Deserialize, Serialize};

/// Generational index for units in SoA storage (prevents ABA stale-handle bugs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct UnitId {
    pub index: u32,
    pub generation: u32,
}

impl UnitId {
    pub const INVALID: Self = Self {
        index: u32::MAX,
        generation: 0,
    };

    #[inline]
    pub fn is_valid(self) -> bool {
        self.index != u32::MAX
    }
}

/// Maximum supported factions in a match (supports up to 5v5 or 10-player FFA!).
pub const MAX_FACTIONS: usize = 10;

/// Maximum custom economy resources supported simultaneously (slot 0 is always `credits`).
pub const MAX_RESOURCES: usize = 8;

/// Faction / Team identifier (0..10 active factions, 255 = Neutral).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct FactionId(pub u8);

impl FactionId {
    pub const PLAYER: Self = Self(0);
    pub const ENEMY: Self = Self(1);
    pub const NEUTRAL: Self = Self(255);

    /// 10 distinct realistic military faction colors.
    pub fn primary_color(self) -> [f32; 4] {
        match self.0 {
            0 => [0.24, 0.58, 0.92, 1.0], // Steel Blue
            1 => [0.88, 0.24, 0.22, 1.0], // Crimson Red
            2 => [0.24, 0.78, 0.36, 1.0], // Military Green
            3 => [0.92, 0.74, 0.20, 1.0], // Desert Gold
            4 => [0.68, 0.34, 0.88, 1.0], // Imperial Violet
            5 => [0.20, 0.82, 0.84, 1.0], // Arctic Cyan
            6 => [0.94, 0.48, 0.16, 1.0], // Hazard Orange
            7 => [0.88, 0.40, 0.68, 1.0], // Signal Magenta
            8 => [0.62, 0.78, 0.26, 1.0], // Olive Lime
            9 => [0.82, 0.84, 0.88, 1.0], // Arctic White
            _ => [0.64, 0.66, 0.70, 1.0], // Neutral Gray
        }
    }
}

/// Compact handle into the DataRegistry's UnitDef table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct UnitDefId(pub u16);

/// Movement domain for pathfinding, terrain interaction, and weapon targeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MovementDomain {
    #[default]
    Land,
    Sea,
    Air,
    Amphibious,
    Building,
}

/// Extensible vertical layer / altitude band.
/// Modders can assign custom numeric layers (e.g., -10 submerged, 0 ground, 10 highland, 20 low_air, 30 high_air, 40 orbit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LayerId(pub i16);

impl LayerId {
    pub const SUBMERGED: Self = Self(-10);
    pub const SURFACE: Self = Self(0);
    pub const HIGHLAND: Self = Self(10);
    pub const LOW_AIR: Self = Self(20);
    pub const HIGH_AIR: Self = Self(30);
    pub const ORBIT: Self = Self(40);
}

impl Default for LayerId {
    fn default() -> Self {
        Self::SURFACE
    }
}

/// Dynamic flight / transition state for aircraft, VTOLs, and submarines.
/// While `TakingOff` or `Landing` below the airborne threshold, ground weapons can still engage them!
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FlightState {
    #[default]
    Grounded,
    TakingOff,
    Airborne,
    Landing,
}

/// Military branch for roster categorization & factory production rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UnitBranch {
    #[default]
    Land,
    Sea,
    Air,
    Builder,
    Defense,
    Economy,
    Production,
}
