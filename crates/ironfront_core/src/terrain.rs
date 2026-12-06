use serde::{Deserialize, Serialize};

use crate::MovementDomain;

/// 3-tier vertical elevation bands for tactical RTS maps:
/// - Lower (下层): Deep ocean trenches, sunken basins, underwater submarine corridors
/// - Ground (平层): Standard plains, beaches, shallow water fords
/// - Upper (上层): Elevated plateaus, mountain ridges, cliffs with natural ramps
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
pub enum ElevationTier {
    Lower = 0,
    #[default]
    Ground = 1,
    Upper = 2,
}

/// Terrain biome types that drive passability, cliff physics, and terrain-aware VFX.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TerrainType {
    #[default]
    Grass = 0,
    Dirt = 1,
    Sand = 2,
    Snow = 3,
    ShallowWater = 4,
    DeepWater = 5,
    Cliff = 6,
    HighlandGrass = 7,
    HighlandSnow = 8,
    Ramp = 9,
}

impl TerrainType {
    #[inline]
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Grass,
            1 => Self::Dirt,
            2 => Self::Sand,
            3 => Self::Snow,
            4 => Self::ShallowWater,
            5 => Self::DeepWater,
            6 => Self::Cliff,
            7 => Self::HighlandGrass,
            8 => Self::HighlandSnow,
            9 => Self::Ramp,
            _ => Self::Cliff,
        }
    }

    #[inline]
    pub fn elevation_tier(self) -> ElevationTier {
        match self {
            Self::DeepWater => ElevationTier::Lower,
            Self::HighlandGrass | Self::HighlandSnow => ElevationTier::Upper,
            _ => ElevationTier::Ground,
        }
    }

    #[inline]
    pub fn is_water(self) -> bool {
        matches!(self, Self::ShallowWater | Self::DeepWater)
    }

    #[inline]
    pub fn is_passable(self, domain: MovementDomain) -> bool {
        match domain {
            MovementDomain::Land => matches!(
                self,
                Self::Grass
                    | Self::Dirt
                    | Self::Sand
                    | Self::Snow
                    | Self::ShallowWater
                    | Self::HighlandGrass
                    | Self::HighlandSnow
                    | Self::Ramp
            ),
            MovementDomain::Sea => matches!(self, Self::ShallowWater | Self::DeepWater),
            MovementDomain::Amphibious => !matches!(self, Self::Cliff),
            MovementDomain::Air => true,
            MovementDomain::Building => matches!(
                self,
                Self::Grass
                    | Self::Dirt
                    | Self::Sand
                    | Self::Snow
                    | Self::HighlandGrass
                    | Self::HighlandSnow
            ),
        }
    }

    /// Movement speed multiplier on this terrain for a given domain.
    #[inline]
    pub fn speed_multiplier(self, domain: MovementDomain) -> f32 {
        match (domain, self) {
            (MovementDomain::Land, Self::ShallowWater) => 0.55,
            (MovementDomain::Land, Self::Ramp) => 0.80,
            (MovementDomain::Land, Self::Sand | Self::Snow | Self::HighlandSnow) => 0.88,
            (MovementDomain::Sea, Self::ShallowWater) => 0.82,
            _ => 1.0,
        }
    }
}
