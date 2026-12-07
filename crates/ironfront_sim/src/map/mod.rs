mod generator;
mod los;
mod validator;

use glam::Vec2;
use ironfront_core::{
    ElevationTier, MapGenConfig, MapPreset, MovementDomain, TerrainType, MAX_FACTIONS,
};
use serde::{Deserialize, Serialize};

pub const TILE_SIZE: f32 = 32.0;

/// Multi-biome, flexible multi-tier RTS map supporting both 2-tier (`0/1/2`) and 3-tier (`0/1/2/3`) highlands:
/// - `tier 0`: Deep ocean / submarine trench
/// - `tier 1`: Plains, beaches, urban avenues, shallow water
/// - `tier 2`: Mid-level elevated plateau
/// - `tier 3`: Peak summit mesa towering above mid-highlands
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameMap {
    pub width: usize,
    pub height: usize,
    pub preset: MapPreset,
    pub tiles: Vec<TerrainType>,
    /// Authoritative discrete elevation tier per tile (`0=Lower, 1=Ground, 2=Upper, 3=Peak`).
    /// Backfilled seamlessly for legacy saves that predate V1.3.
    #[serde(default)]
    pub tier: Vec<u8>,
    pub elevation: Vec<f32>,
    pub moisture: Vec<f32>,
    pub ramp_mask: Vec<f32>,
    /// Guaranteed buildable, open spawn world coordinates for up to 10 factions.
    pub spawn_points: [Vec2; MAX_FACTIONS],
    /// Strategic resource mineral vein coordinates (snapped to 32px grid for 2x2 extractors).
    #[serde(default)]
    pub resource_nodes: Vec<Vec2>,
}

impl GameMap {
    pub fn generate_skirmish(width: usize, height: usize, seed: u64) -> Self {
        Self::generate_with_config(MapGenConfig {
            width,
            height,
            seed,
            ..Default::default()
        })
    }

    pub fn generate(width: usize, height: usize, seed: u64, preset: MapPreset) -> Self {
        Self::generate_with_config(MapGenConfig {
            width,
            height,
            seed,
            preset,
            ..Default::default()
        })
    }

    pub fn generate_with_config(cfg: MapGenConfig) -> Self {
        generator::generate_with_config(cfg)
    }

    /// Ensures `tier` array is populated (useful after deserializing pre-V1.3 save files).
    pub fn ensure_derived_fields(&mut self) {
        let total = self.width * self.height;
        if self.tier.len() != total {
            self.tier = self
                .tiles
                .iter()
                .map(|&t| match t {
                    TerrainType::DeepWater => 0,
                    TerrainType::HighlandGrass | TerrainType::HighlandSnow | TerrainType::Cliff | TerrainType::Ramp => 2,
                    _ => 1,
                })
                .collect();
        }
    }

    /// Snaps a world coordinate to the exact 32px grid intersection used by 2x2 Resource Extractors.
    #[inline]
    pub fn snap_resource_node(pos: Vec2) -> Vec2 {
        Vec2::new(
            (pos.x / TILE_SIZE).round() * TILE_SIZE,
            (pos.y / TILE_SIZE).round() * TILE_SIZE,
        )
    }

    /// Finds the nearest strategic resource vein within `max_dist` world units.
    pub fn find_nearest_resource_node(&self, pos: Vec2, max_dist: f32) -> Option<Vec2> {
        let max_d2 = max_dist * max_dist;
        let mut best: Option<(Vec2, f32)> = None;
        for &n in &self.resource_nodes {
            let d2 = n.distance_squared(pos);
            if d2 <= max_d2 && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((n, d2));
            }
        }
        best.map(|(p, _)| p)
    }

    #[inline]
    pub fn world_width(&self) -> f32 {
        self.width as f32 * TILE_SIZE
    }

    #[inline]
    pub fn world_height(&self) -> f32 {
        self.height as f32 * TILE_SIZE
    }

    #[inline]
    pub fn world_to_tile(&self, pos: Vec2) -> (usize, usize) {
        let tx = (pos.x / TILE_SIZE).floor().clamp(0.0, (self.width - 1) as f32) as usize;
        let ty = (pos.y / TILE_SIZE).floor().clamp(0.0, (self.height - 1) as f32) as usize;
        (tx, ty)
    }

    #[inline]
    pub fn tile_to_world_center(&self, tx: usize, ty: usize) -> Vec2 {
        Vec2::new((tx as f32 + 0.5) * TILE_SIZE, (ty as f32 + 0.5) * TILE_SIZE)
    }

    #[inline]
    pub fn terrain_at_tile(&self, tx: usize, ty: usize) -> TerrainType {
        self.tiles[ty * self.width + tx]
    }

    #[inline]
    pub fn terrain_at_world(&self, pos: Vec2) -> TerrainType {
        let (tx, ty) = self.world_to_tile(pos);
        self.terrain_at_tile(tx, ty)
    }

    /// Authoritative discrete tier at tile `(tx, ty)`:
    /// - `DeepWater` -> `0`
    /// - `ShallowWater | Grass | Dirt | Sand | Snow` -> `1`
    /// - `HighlandGrass | HighlandSnow | Cliff | Ramp` -> `2` (Upper) or `3` (Peak)
    #[inline]
    pub fn tier_at_tile(&self, tx: usize, ty: usize) -> u8 {
        let idx = ty * self.width + tx;
        match self.tiles[idx] {
            TerrainType::DeepWater => 0,
            TerrainType::ShallowWater
            | TerrainType::Grass
            | TerrainType::Dirt
            | TerrainType::Sand
            | TerrainType::Snow => 1,
            TerrainType::HighlandGrass
            | TerrainType::HighlandSnow
            | TerrainType::Cliff
            | TerrainType::Ramp => self.tier.get(idx).copied().unwrap_or(2).clamp(2, 3),
        }
    }

    #[inline]
    pub fn tier_at_world(&self, pos: Vec2) -> u8 {
        let (tx, ty) = self.world_to_tile(pos);
        self.tier_at_tile(tx, ty)
    }

    #[inline]
    pub fn elevation_tier_at_tile(&self, tx: usize, ty: usize) -> ElevationTier {
        ElevationTier::from_u8(self.tier_at_tile(tx, ty))
    }

    #[inline]
    pub fn elevation_tier_at_world(&self, pos: Vec2) -> ElevationTier {
        ElevationTier::from_u8(self.tier_at_world(pos))
    }

    /// Effective 3D surface height in world units at tile `(tx, ty)` for line-of-fire and rendering.
    /// - Tier 0/1: `0.0`
    /// - Tier 2 plateau / cliff: `26.0`
    /// - Tier 3 peak / cliff: `52.0`
    /// - `Ramp` connecting `(tier - 1) <-> tier`: midpoint `(tier - 1.5) * 26.0`
    #[inline]
    pub fn surface_height_at_tile(&self, tx: usize, ty: usize) -> f32 {
        let t = self.terrain_at_tile(tx, ty);
        let tr = self.tier_at_tile(tx, ty);
        if t == TerrainType::Ramp {
            let low = ElevationTier::from_u8(tr.saturating_sub(1)).height_units();
            let high = ElevationTier::from_u8(tr).height_units();
            (low + high) * 0.5
        } else {
            ElevationTier::from_u8(tr).height_units()
        }
    }

    #[inline]
    pub fn surface_height_at_world(&self, pos: Vec2) -> f32 {
        let (tx, ty) = self.world_to_tile(pos);
        self.surface_height_at_tile(tx, ty)
    }

    #[inline]
    pub fn elevation_at_world(&self, pos: Vec2) -> f32 {
        let (tx, ty) = self.world_to_tile(pos);
        self.elevation[ty * self.width + tx]
    }

    #[inline]
    pub fn is_passable_world(&self, pos: Vec2, domain: MovementDomain) -> bool {
        self.terrain_at_world(pos).is_passable(domain)
    }

    /// Strict elevation-aware movement transition check between adjacent tiles `(x0, y0)` and `(x1, y1)`.
    /// Guarantees units NEVER teleport up/down vertical cliffs: any change between land tiers (`1 <-> 2` or `2 <-> 3`)
    /// MUST pass through a matching `TerrainType::Ramp` tile!
    #[inline]
    pub fn can_step_between(
        &self,
        domain: MovementDomain,
        from: (usize, usize),
        to: (usize, usize),
    ) -> bool {
        if domain == MovementDomain::Air {
            return true;
        }
        if to.0 >= self.width || to.1 >= self.height {
            return false;
        }
        let t_to = self.terrain_at_tile(to.0, to.1);
        if !t_to.is_passable(domain) {
            return false;
        }
        if domain == MovementDomain::Sea {
            return true;
        }
        let t_from = self.terrain_at_tile(from.0, from.1);
        let tier_from = self.tier_at_tile(from.0, from.1);
        let tier_to = self.tier_at_tile(to.0, to.1);

        // Ramp tiles connect ONLY `(ramp_tier - 1)` and `ramp_tier` (or adjacent ramps of same tier)
        if t_from == TerrainType::Ramp && t_to == TerrainType::Ramp {
            return tier_from == tier_to;
        }
        if t_from == TerrainType::Ramp {
            return tier_to == tier_from || tier_to == tier_from.saturating_sub(1);
        }
        if t_to == TerrainType::Ramp {
            return tier_from == tier_to || tier_from == tier_to.saturating_sub(1);
        }

        // Neither tile is a ramp: land/amphibious units can step freely between DeepWater(0) & ShallowWater/Land(1),
        // but NEVER across highland tier boundaries (`1 <-> 2`, `2 <-> 3`, `1 <-> 3`)!
        let land_tier_from = tier_from.max(1);
        let land_tier_to = tier_to.max(1);
        land_tier_from == land_tier_to
    }

    /// Checks whether all tiles inside a building's `[fw, fh]` footprint centered at `center`
    /// are passable for `domain` AND sit on the exact same elevation tier (no cliff/ramp straddling!).
    pub fn is_footprint_valid_and_level(
        &self,
        center: Vec2,
        domain: MovementDomain,
        footprint: [u32; 2],
    ) -> bool {
        let g = TILE_SIZE;
        let fw = footprint[0].clamp(1, 8);
        let fh = footprint[1].clamp(1, 8);
        let start_x = center.x - (fw as f32 * g) * 0.5 + g * 0.5;
        let start_y = center.y - (fh as f32 * g) * 0.5 + g * 0.5;
        let mut expected_tier: Option<u8> = None;
        for ty in 0..fh {
            for tx in 0..fw {
                let cell = Vec2::new(start_x + tx as f32 * g, start_y + ty as f32 * g);
                if cell.x < 0.0
                    || cell.y < 0.0
                    || cell.x >= self.world_width()
                    || cell.y >= self.world_height()
                {
                    return false;
                }
                let (cx, cy) = self.world_to_tile(cell);
                let terrain = self.terrain_at_tile(cx, cy);
                if !terrain.is_passable(domain) {
                    return false;
                }
                // Sea buildings (Naval Shipyard) can sit on DeepWater(0) or ShallowWater(1) freely;
                // land structures MUST sit on a single uniform elevation tier!
                if domain != MovementDomain::Sea {
                    let tr = self.tier_at_tile(cx, cy);
                    if let Some(exp) = expected_tier {
                        if tr != exp {
                            return false;
                        }
                    } else {
                        expected_tier = Some(tr);
                    }
                }
            }
        }
        true
    }

    pub fn find_nearest_passable(&self, origin: Vec2, domain: MovementDomain) -> Vec2 {
        if self.is_passable_world(origin, domain) {
            return origin;
        }
        let (ox, oy) = self.world_to_tile(origin);
        for r in 1..=28i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let nx = ox as i32 + dx;
                    let ny = oy as i32 + dy;
                    if nx >= 0
                        && ny >= 0
                        && (nx as usize) < self.width
                        && (ny as usize) < self.height
                    {
                        let t = self.terrain_at_tile(nx as usize, ny as usize);
                        if t.is_passable(domain) {
                            return self.tile_to_world_center(nx as usize, ny as usize);
                        }
                    }
                }
            }
        }
        origin
    }
}
