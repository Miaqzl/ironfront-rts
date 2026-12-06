use glam::Vec2;
use ironfront_core::{FactionId, MAX_FACTIONS};
use serde::{Deserialize, Serialize};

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
