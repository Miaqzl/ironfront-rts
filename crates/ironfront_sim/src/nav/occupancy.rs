use glam::Vec2;
use ironfront_core::MovementDomain;
use ironfront_data::DataRegistry;

use crate::map::{GameMap, TILE_SIZE};
use crate::world::UnitStore;

/// Dynamic building obstacle grid & soft wall-clearance cost map shared by FlowFields and Steering.
///
/// Rebuilt lazily ONLY when a building is placed, completed, destroyed, or sold (`nav_dirty == true`),
/// adding zero per-tick overhead during 10,000-unit battles!
#[derive(Debug, Clone)]
pub struct NavOccupancy {
    pub width: usize,
    pub height: usize,
    pub version: u64,
    /// True when an alive building's core footprint blocks ground/sea transit through this tile.
    pub building_blocked: Vec<bool>,
    /// Soft clearance cost (0 = open center, 4 = 1 tile from cliff/water/building, 2 = 2 tiles away).
    clearance_land: Vec<u8>,
    clearance_sea: Vec<u8>,
    clearance_amphib: Vec<u8>,
}

impl Default for NavOccupancy {
    fn default() -> Self {
        Self::new(1, 1)
    }
}

impl NavOccupancy {
    pub fn new(width: usize, height: usize) -> Self {
        let total = width.max(1) * height.max(1);
        Self {
            width: width.max(1),
            height: height.max(1),
            version: 1,
            building_blocked: vec![false; total],
            clearance_land: vec![0; total],
            clearance_sea: vec![0; total],
            clearance_amphib: vec![0; total],
        }
    }

    /// Rebuild building occupancy & soft clearance costs from live `UnitStore` + static `GameMap`.
    pub fn rebuild(&mut self, map: &GameMap, units: &UnitStore, registry: &DataRegistry) {
        let w = map.width;
        let h = map.height;
        let total = w * h;
        if self.width != w || self.height != h || self.building_blocked.len() != total {
            self.width = w;
            self.height = h;
            self.building_blocked.resize(total, false);
            self.clearance_land.resize(total, 0);
            self.clearance_sea.resize(total, 0);
            self.clearance_amphib.resize(total, 0);
        }

        self.building_blocked.fill(false);

        // Stamp every alive building's interior footprint tiles (slightly inset so adjacent 1-tile roads stay passable!)
        for idx in 0..units.len() {
            if !units.alive[idx] {
                continue;
            }
            let def = registry.get(units.def_id[idx]);
            if !def.is_building {
                continue;
            }
            let pos = units.pos[idx];
            let [fw, fh] = def.effective_footprint_tiles(TILE_SIZE);
            // Inset footprint generously (8.5px) so buildings never bleed into adjacent navigable corridors!
            let half_w = (fw as f32 * TILE_SIZE * 0.5 - 8.5).max(5.0);
            let half_h = (fh as f32 * TILE_SIZE * 0.5 - 8.5).max(5.0);
            let min_tx = ((pos.x - half_w) / TILE_SIZE).floor().max(0.0) as usize;
            let max_tx = (((pos.x + half_w) / TILE_SIZE).floor() as usize).min(w - 1);
            let min_ty = ((pos.y - half_h) / TILE_SIZE).floor().max(0.0) as usize;
            let max_ty = (((pos.y + half_h) / TILE_SIZE).floor() as usize).min(h - 1);
            for ty in min_ty..=max_ty {
                let row = ty * w;
                for tx in min_tx..=max_tx {
                    self.building_blocked[row + tx] = true;
                }
            }
        }

        // Compute lightweight soft clearance penalties for Land, Sea, and Amphibious domains.
        compute_clearance(map, &self.building_blocked, MovementDomain::Land, &mut self.clearance_land);
        compute_clearance(map, &self.building_blocked, MovementDomain::Sea, &mut self.clearance_sea);
        compute_clearance(
            map,
            &self.building_blocked,
            MovementDomain::Amphibious,
            &mut self.clearance_amphib,
        );

        self.version = self.version.wrapping_add(1).max(1);
    }

    #[inline]
    pub fn is_building_blocked(&self, tx: usize, ty: usize) -> bool {
        if tx >= self.width || ty >= self.height {
            return true;
        }
        self.building_blocked[ty * self.width + tx]
    }

    #[inline]
    pub fn is_tile_passable(
        &self,
        map: &GameMap,
        domain: MovementDomain,
        tx: usize,
        ty: usize,
    ) -> bool {
        if domain == MovementDomain::Air {
            return true;
        }
        if tx >= map.width || ty >= map.height {
            return false;
        }
        map.terrain_at_tile(tx, ty).is_passable(domain) && !self.is_building_blocked(tx, ty)
    }

    #[inline]
    pub fn is_world_passable(&self, map: &GameMap, domain: MovementDomain, world: Vec2) -> bool {
        if domain == MovementDomain::Air {
            return true;
        }
        let (tx, ty) = map.world_to_tile(world);
        self.is_tile_passable(map, domain, tx, ty)
    }

    /// Radius-aware terrain passability check (prevents battleships & large mechs from clipping halfway into cliffs/shores!).
    #[inline]
    pub fn is_world_passable_radius(
        &self,
        map: &GameMap,
        domain: MovementDomain,
        world: Vec2,
        radius: f32,
        ignore_buildings: bool,
    ) -> bool {
        if domain == MovementDomain::Air {
            return true;
        }
        let check_pt = |p: Vec2| -> bool {
            let (tx, ty) = map.world_to_tile(p);
            if !map.terrain_at_tile(tx, ty).is_passable(domain) {
                return false;
            }
            if !ignore_buildings && self.is_building_blocked(tx, ty) {
                return false;
            }
            true
        };
        if !check_pt(world) {
            return false;
        }
        // Check compact perimeter margin for very large hulls (battleships, cruisers) without snagging narrow alleys
        if radius >= 17.0 {
            let m = (radius * 0.28).min(6.5);
            if !map.is_passable_world(world + Vec2::new(m, 0.0), domain)
                || !map.is_passable_world(world + Vec2::new(-m, 0.0), domain)
                || !map.is_passable_world(world + Vec2::new(0.0, m), domain)
                || !map.is_passable_world(world + Vec2::new(0.0, -m), domain)
            {
                return false;
            }
        }
        true
    }

    #[inline]
    pub fn clearance_cost(&self, domain: MovementDomain, tx: usize, ty: usize) -> u8 {
        if tx >= self.width || ty >= self.height {
            return 0;
        }
        let idx = ty * self.width + tx;
        match domain {
            MovementDomain::Land => self.clearance_land[idx],
            MovementDomain::Sea => self.clearance_sea[idx],
            MovementDomain::Amphibious => self.clearance_amphib[idx],
            MovementDomain::Air | MovementDomain::Building => 0,
        }
    }

    /// Find the nearest tile passable by `domain` AND not blocked by an existing building.
    pub fn find_nearest_passable(
        &self,
        map: &GameMap,
        world: Vec2,
        domain: MovementDomain,
    ) -> Vec2 {
        if domain == MovementDomain::Air {
            return Vec2::new(
                world.x.clamp(24.0, map.world_width() - 24.0),
                world.y.clamp(24.0, map.world_height() - 24.0),
            );
        }
        let (sx, sy) = map.world_to_tile(world);
        if self.is_tile_passable(map, domain, sx, sy) {
            return world;
        }
        for r in 1..=28i32 {
            let mut best: Option<(Vec2, f32)> = None;
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let nx = sx as i32 + dx;
                    let ny = sy as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= map.width as i32 || ny >= map.height as i32 {
                        continue;
                    }
                    if self.is_tile_passable(map, domain, nx as usize, ny as usize) {
                        let center = map.tile_to_world_center(nx as usize, ny as usize);
                        let d2 = center.distance_squared(world);
                        if best.map_or(true, |(_, bd)| d2 < bd) {
                            best = Some((center, d2));
                        }
                    }
                }
            }
            if let Some((pos, _)) = best {
                return pos;
            }
        }
        map.find_nearest_passable(world, domain)
    }

    /// Fast grid line-of-sight corridor check: returns true if a unit can travel straight from
    /// `start` to `end` without hitting cliffs, water, or buildings!
    pub fn has_clear_los(
        &self,
        map: &GameMap,
        domain: MovementDomain,
        start: Vec2,
        end: Vec2,
        radius: f32,
    ) -> bool {
        if domain == MovementDomain::Air {
            return true;
        }
        let delta = end - start;
        let dist = delta.length();
        if dist < 12.0 {
            return true;
        }
        let step_len = TILE_SIZE * 0.85;
        let steps = (dist / step_len).ceil().max(1.0) as usize;
        let check_sides = radius >= 15.0;
        let side_perp = if check_sides {
            let dir = delta / dist;
            Vec2::new(-dir.y, dir.x) * (radius * 0.45).min(11.0)
        } else {
            Vec2::ZERO
        };

        let mut prev_tile = map.world_to_tile(start);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p = start + delta * t;
            let cur_tile = map.world_to_tile(p);
            if !self.is_world_passable(map, domain, p)
                || !map.can_step_between(domain, prev_tile, cur_tile)
            {
                return false;
            }
            if check_sides && i < steps {
                if !self.is_world_passable(map, domain, p + side_perp)
                    || !self.is_world_passable(map, domain, p - side_perp)
                {
                    return false;
                }
            }
            prev_tile = cur_tile;
        }
        true
    }
}

fn compute_clearance(
    map: &GameMap,
    building_blocked: &[bool],
    domain: MovementDomain,
    out: &mut [u8],
) {
    let w = map.width;
    let h = map.height;
    out.fill(0);
    const DIRS8: [(i32, i32); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let passable = map.terrain_at_tile(x, y).is_passable(domain) && !building_blocked[idx];
            if !passable {
                continue;
            }
            let mut near_wall = false;
            for (dx, dy) in DIRS8 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    near_wall = true;
                    break;
                }
                let nidx = ny as usize * w + nx as usize;
                if !map.terrain_at_tile(nx as usize, ny as usize).is_passable(domain)
                    || building_blocked[nidx]
                {
                    near_wall = true;
                    break;
                }
            }
            if near_wall {
                out[idx] = 4;
            }
        }
    }
}
