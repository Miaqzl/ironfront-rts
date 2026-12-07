use glam::Vec2;
use ironfront_core::{FactionId, TerrainType, MAX_FACTIONS};
use serde::{Deserialize, Serialize};

use crate::map::GameMap;

pub const FOG_UNEXPLORED: u8 = 0;
pub const FOG_EXPLORED: u8 = 1;
pub const FOG_VISIBLE: u8 = 2;

/// Fast half-resolution per-faction Fog of War grid (supports up to 10 factions).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FogGrid {
    pub width: usize,
    pub height: usize,
    pub cell_size: f32,
    pub grids: [Vec<u8>; MAX_FACTIONS],
}

impl FogGrid {
    pub fn new(world_width: f32, _world_height: f32, grid_w: usize, grid_h: usize) -> Self {
        let total = grid_w * grid_h;
        Self {
            width: grid_w,
            height: grid_h,
            cell_size: world_width / grid_w as f32,
            grids: std::array::from_fn(|_| vec![FOG_UNEXPLORED; total]),
        }
    }

    pub fn begin_tick(&mut self) {
        for g in &mut self.grids {
            for cell in g.iter_mut() {
                if *cell == FOG_VISIBLE {
                    *cell = FOG_EXPLORED;
                }
            }
        }
    }

    #[inline]
    pub fn reveal(&mut self, faction: FactionId, pos: Vec2, radius: f32) {
        self.reveal_inner(faction, pos, radius, 3, true, None);
    }

    /// Elevation-aware tactical Fog of War reveal:
    /// - Airborne observers (`is_airborne = true`) and Tier-3 Peak observers see across all terrain cleanly.
    /// - Ground/Sea observers at `observer_tier` CANNOT see past cliffs onto higher plateau interiors
    ///   (`cell_tier > observer_tier`), giving highland defenders true vision dominance!
    #[inline]
    pub fn reveal_with_elevation(
        &mut self,
        faction: FactionId,
        pos: Vec2,
        radius: f32,
        observer_tier: u8,
        is_airborne: bool,
        map: &GameMap,
    ) {
        self.reveal_inner(faction, pos, radius, observer_tier, is_airborne, Some(map));
    }

    fn reveal_inner(
        &mut self,
        faction: FactionId,
        pos: Vec2,
        radius: f32,
        observer_tier: u8,
        is_airborne: bool,
        map_opt: Option<&GameMap>,
    ) {
        let fidx = faction.0 as usize;
        if fidx >= self.grids.len() {
            return;
        }
        let inv = 1.0 / self.cell_size;
        let cx = (pos.x * inv) as i32;
        let cy = (pos.y * inv) as i32;
        let r_cells = (radius * inv).ceil() as i32;
        let r2 = r_cells * r_cells;

        let min_x = (cx - r_cells).max(0) as usize;
        let max_x = (cx + r_cells).min(self.width as i32 - 1) as usize;
        let min_y = (cy - r_cells).max(0) as usize;
        let max_y = (cy + r_cells).min(self.height as i32 - 1) as usize;

        let grid = &mut self.grids[fidx];
        let check_elev = !is_airborne && observer_tier < 3 && map_opt.is_some();
        if !check_elev {
            for y in min_y..=max_y {
                let dy = y as i32 - cy;
                let dy2 = dy * dy;
                let row = y * self.width;
                for x in min_x..=max_x {
                    let dx = x as i32 - cx;
                    if dx * dx + dy2 <= r2 {
                        grid[row + x] = FOG_VISIBLE;
                    }
                }
            }
            return;
        }

        let map = map_opt.unwrap();
        let mw = map.width;
        let mh = map.height;
        let tiles = &map.tiles;
        let tiers = &map.tier;
        let has_tiers = tiers.len() == tiles.len();
        let exact_2x = mw == self.width * 2 && mh == self.height * 2;
        let scale_x = mw as f32 / self.width.max(1) as f32;
        let scale_y = mh as f32 / self.height.max(1) as f32;

        for y in min_y..=max_y {
            let dy = y as i32 - cy;
            let dy2 = dy * dy;
            let row = y * self.width;
            let ty = if exact_2x {
                y << 1
            } else {
                (((y as f32 + 0.5) * scale_y) as usize).min(mh - 1)
            };
            let map_row = ty * mw;
            for x in min_x..=max_x {
                let dx = x as i32 - cx;
                let d2 = dx * dx + dy2;
                if d2 > r2 {
                    continue;
                }
                if d2 <= 2 {
                    grid[row + x] = FOG_VISIBLE;
                    continue;
                }
                let tx = if exact_2x {
                    x << 1
                } else {
                    (((x as f32 + 0.5) * scale_x) as usize).min(mw - 1)
                };
                let midx = map_row + tx;
                let tile = tiles[midx];
                let cell_tier = match tile {
                    TerrainType::DeepWater => 0u8,
                    TerrainType::HighlandGrass
                    | TerrainType::HighlandSnow
                    | TerrainType::Cliff
                    | TerrainType::Ramp => {
                        if has_tiers {
                            tiers[midx]
                        } else {
                            2
                        }
                    }
                    _ => 1u8,
                };
                if cell_tier <= observer_tier
                    || (cell_tier == observer_tier + 1 && tile == TerrainType::Ramp)
                {
                    grid[row + x] = FOG_VISIBLE;
                }
            }
        }
    }

    #[inline]
    pub fn state_at(&self, faction: FactionId, pos: Vec2) -> u8 {
        let fidx = faction.0 as usize;
        if fidx >= self.grids.len() {
            return FOG_VISIBLE;
        }
        let gx = ((pos.x / self.cell_size).floor() as i32).clamp(0, self.width as i32 - 1) as usize;
        let gy = ((pos.y / self.cell_size).floor() as i32).clamp(0, self.height as i32 - 1) as usize;
        self.grids[fidx][gy * self.width + gx]
    }

    #[inline]
    pub fn is_visible(&self, faction: FactionId, pos: Vec2) -> bool {
        self.state_at(faction, pos) == FOG_VISIBLE
    }
}
