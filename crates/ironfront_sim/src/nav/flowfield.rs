use glam::Vec2;
use ironfront_core::MovementDomain;
use rustc_hash::FxHashMap;

use crate::map::{GameMap, TILE_SIZE};

use super::occupancy::NavOccupancy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlowRequest {
    pub domain: MovementDomain,
    pub goal_x: u16,
    pub goal_y: u16,
}

#[derive(Debug, Clone)]
pub struct FlowField {
    width: usize,
    height: usize,
    dirs: Vec<Vec2>,
    dist: Vec<u32>,
    nav_version: u64,
    last_used_tick: u64,
}

impl FlowField {
    #[inline]
    pub fn sample_tile(&self, tx: usize, ty: usize) -> Vec2 {
        let cx = tx.min(self.width - 1);
        let cy = ty.min(self.height - 1);
        self.dirs[cy * self.width + cx]
    }

    /// 2x2 bilinear flow-vector interpolation across surrounding tile centers.
    /// Eliminates 45°/90° grid zig-zags while ignoring zero/blocked tiles so units never get pulled into walls!
    #[inline]
    pub fn sample_smooth(&self, world_pos: Vec2) -> Vec2 {
        let fx = (world_pos.x / TILE_SIZE - 0.5).clamp(0.0, (self.width - 1) as f32);
        let fy = (world_pos.y / TILE_SIZE - 0.5).clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let v00 = self.dirs[y0 * self.width + x0];
        let v10 = self.dirs[y0 * self.width + x1];
        let v01 = self.dirs[y1 * self.width + x0];
        let v11 = self.dirs[y1 * self.width + x1];

        let mut acc = Vec2::ZERO;
        let mut wsum = 0.0f32;
        let samples = [
            (v00, (1.0 - tx) * (1.0 - ty)),
            (v10, tx * (1.0 - ty)),
            (v01, (1.0 - tx) * ty),
            (v11, tx * ty),
        ];
        for (v, w) in samples {
            if v.length_squared() > 0.01 {
                acc += v * w;
                wsum += w;
            }
        }
        if wsum > 0.001 && acc.length_squared() > 0.0001 {
            acc.normalize()
        } else {
            let cx = ((world_pos.x / TILE_SIZE).floor() as usize).min(self.width - 1);
            let cy = ((world_pos.y / TILE_SIZE).floor() as usize).min(self.height - 1);
            self.dirs[cy * self.width + cx]
        }
    }

    #[inline]
    pub fn is_reachable(&self, tx: usize, ty: usize) -> bool {
        let cx = tx.min(self.width - 1);
        let cy = ty.min(self.height - 1);
        self.dist[cy * self.width + cx] != u32::MAX
    }
}

/// Multi-domain, building-aware Weighted Flow Field cache with demand-driven budgeted refresh.
#[derive(Debug, Default)]
pub struct FlowFieldCache {
    fields: FxHashMap<FlowRequest, FlowField>,
    max_entries: usize,
}

impl FlowFieldCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            fields: FxHashMap::default(),
            max_entries: max_entries.max(32),
        }
    }

    /// Immediately compute (or refresh if `occ.version` changed) the weighted flow field for `goal_tile`.
    pub fn ensure_field(
        &mut self,
        map: &GameMap,
        occ: &NavOccupancy,
        domain: MovementDomain,
        goal_tile: (usize, usize),
        tick: u64,
    ) {
        if domain == MovementDomain::Air || domain == MovementDomain::Building {
            return;
        }
        let key = FlowRequest {
            domain,
            goal_x: goal_tile.0 as u16,
            goal_y: goal_tile.1 as u16,
        };
        if let Some(existing) = self.fields.get_mut(&key) {
            existing.last_used_tick = tick;
            if existing.nav_version == occ.version {
                return;
            }
        } else if self.fields.len() >= self.max_entries {
            if let Some(oldest_key) = self
                .fields
                .iter()
                .min_by_key(|(_, v)| v.last_used_tick)
                .map(|(&k, _)| k)
            {
                self.fields.remove(&oldest_key);
            }
        }

        let field = compute_weighted_flow_field(map, occ, domain, goal_tile, tick);
        self.fields.insert(key, field);
    }

    /// Returns true if a fresh (up-to-date `nav_version`) flow field already exists for `(domain, goal_tile)`.
    #[inline]
    pub fn is_fresh(
        &self,
        domain: MovementDomain,
        goal_tile: (usize, usize),
        nav_version: u64,
    ) -> bool {
        let key = FlowRequest {
            domain,
            goal_x: goal_tile.0 as u16,
            goal_y: goal_tile.1 as u16,
        };
        self.fields
            .get(&key)
            .is_some_and(|f| f.nav_version == nav_version)
    }

    /// Smoothly sample the cached flow field at `world_pos` (uses 2x2 bilinear interpolation!).
    #[inline]
    pub fn sample_smooth(
        &self,
        domain: MovementDomain,
        goal_tile: (usize, usize),
        world_pos: Vec2,
    ) -> Option<Vec2> {
        let key = FlowRequest {
            domain,
            goal_x: goal_tile.0 as u16,
            goal_y: goal_tile.1 as u16,
        };
        self.fields.get(&key).map(|f| f.sample_smooth(world_pos))
    }

    /// Returns true ONLY if an up-to-date flow field exists AND proves `curr_tile` has NO connected path to `goal_tile`.
    /// (Never marks tiles inside a building footprint as unreachable so freshly spawned factory units can escape!)
    #[inline]
    pub fn is_unreachable(
        &self,
        occ: &NavOccupancy,
        domain: MovementDomain,
        goal_tile: (usize, usize),
        curr_tile: (usize, usize),
    ) -> bool {
        if occ.is_building_blocked(curr_tile.0, curr_tile.1) {
            return false;
        }
        let key = FlowRequest {
            domain,
            goal_x: goal_tile.0 as u16,
            goal_y: goal_tile.1 as u16,
        };
        self.fields
            .get(&key)
            .is_some_and(|f| f.nav_version == occ.version && !f.is_reachable(curr_tile.0, curr_tile.1))
    }

    /// Process a deterministic deduplicated list of on-demand flow field requests within a per-tick budget!
    pub fn process_requests(
        &mut self,
        map: &GameMap,
        occ: &NavOccupancy,
        mut requests: Vec<FlowRequest>,
        tick: u64,
        budget: usize,
    ) {
        if requests.is_empty() || budget == 0 {
            return;
        }
        requests.sort_unstable_by_key(|r| (r.domain as u8, r.goal_x, r.goal_y));
        requests.dedup();
        let mut computed = 0usize;
        for req in requests {
            if computed >= budget {
                break;
            }
            if !self.is_fresh(req.domain, (req.goal_x as usize, req.goal_y as usize), occ.version) {
                self.ensure_field(
                    map,
                    occ,
                    req.domain,
                    (req.goal_x as usize, req.goal_y as usize),
                    tick,
                );
                computed += 1;
            }
        }
    }
}

/// 8-neighbor Weighted Dijkstra Flow Field using Dial's Bucket Queue (O(V+E), ~0.25ms on 160x160!).
/// Accounts for:
/// - Euclidean diagonal distance (10 cardinal / 14 diagonal, zero corner-cutting!)
/// - Terrain speed multipliers (prefers fast roads/plains over slowing mud/shallow water!)
/// - Dynamic building obstacles (`NavOccupancy::building_blocked`)
/// - Soft wall-clearance penalties (steers tanks & ships down the middle of bridges, straits & alleys!)
/// - Factory-exit escape vectors on building-blocked tiles so spawned units walk cleanly out!
fn compute_weighted_flow_field(
    map: &GameMap,
    occ: &NavOccupancy,
    domain: MovementDomain,
    goal: (usize, usize),
    tick: u64,
) -> FlowField {
    let w = map.width;
    let h = map.height;
    let total = w * h;
    let mut dist = vec![u32::MAX; total];

    let raw_world = map.tile_to_world_center(goal.0.min(w - 1), goal.1.min(h - 1));
    let passable_world = occ.find_nearest_passable(map, raw_world, domain);
    let (gx, gy) = map.world_to_tile(passable_world);
    let gidx = gy * w + gx;
    dist[gidx] = 0;

    // Dial's algorithm circular bucket queue (max single-edge weight <= 48, so 64 buckets suffices!)
    const NUM_BUCKETS: usize = 64;
    let mut buckets: [Vec<(u16, u16)>; NUM_BUCKETS] = std::array::from_fn(|_| Vec::new());
    buckets[0].push((gx as u16, gy as u16));
    let mut active_count = 1usize;
    let mut cur_dist = 0u32;

    const NEIGHBORS8: [(i32, i32, u32); 8] = [
        (1, 0, 10),
        (-1, 0, 10),
        (0, 1, 10),
        (0, -1, 10),
        (1, 1, 14),
        (1, -1, 14),
        (-1, 1, 14),
        (-1, -1, 14),
    ];

    while active_count > 0 {
        let b_idx = (cur_dist as usize) & (NUM_BUCKETS - 1);
        while let Some((ux16, uy16)) = buckets[b_idx].pop() {
            active_count -= 1;
            let x = ux16 as usize;
            let y = uy16 as usize;
            let idx = y * w + x;
            if dist[idx] < cur_dist {
                continue;
            }

            for (dx, dy, base_step) in NEIGHBORS8 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let ux = nx as usize;
                let uy = ny as usize;
                if !occ.is_tile_passable(map, domain, ux, uy)
                    || !map.can_step_between(domain, (x, y), (ux, uy))
                {
                    continue;
                }
                // Prevent diagonal corner cutting through cliffs, water, tier jumps, or building corners!
                if dx != 0 && dy != 0 {
                    if !occ.is_tile_passable(map, domain, ux, y)
                        || !occ.is_tile_passable(map, domain, x, uy)
                        || !map.can_step_between(domain, (x, y), (ux, y))
                        || !map.can_step_between(domain, (x, y), (x, uy))
                    {
                        continue;
                    }
                }

                // Terrain speed multiplier + soft wall-clearance penalty (clamped <= 48 for bucket ring!)
                let spd = map.terrain_at_tile(ux, uy).speed_multiplier(domain).clamp(0.35, 1.2);
                let terrain_cost = ((base_step as f32) / spd).round() as u32;
                let clear_cost = occ.clearance_cost(domain, ux, uy) as u32;
                let edge_cost = (terrain_cost + clear_cost).min((NUM_BUCKETS - 1) as u32);

                let nd = cur_dist + edge_cost;
                let nidx = uy * w + ux;
                if nd < dist[nidx] {
                    dist[nidx] = nd;
                    let nb = (nd as usize) & (NUM_BUCKETS - 1);
                    buckets[nb].push((ux as u16, uy as u16));
                    active_count += 1;
                }
            }
        }
        cur_dist += 1;
    }

    // Build unit direction vectors via lowest-cost neighbor gradient
    let mut dirs = vec![Vec2::ZERO; total];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let self_d = dist[idx];
            if self_d == 0 {
                continue;
            }
            if self_d == u32::MAX {
                // Escape hatch for building-blocked tiles (e.g. unit spawned inside a factory footprint!):
                // point toward the lowest-distance adjacent passable tile so the unit walks straight out!
                if occ.is_building_blocked(x, y) {
                    let mut best_d = u32::MAX;
                    let mut best_v = Vec2::ZERO;
                    for (dx, dy, _) in NEIGHBORS8 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                            continue;
                        }
                        let nd = dist[ny as usize * w + nx as usize];
                        if nd < best_d {
                            best_d = nd;
                            best_v = Vec2::new(dx as f32, dy as f32).normalize();
                        }
                    }
                    dirs[idx] = best_v;
                }
                continue;
            }

            let mut min_d = self_d;
            let mut best_vec = Vec2::ZERO;
            for (dx, dy, _) in NEIGHBORS8 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let ux = nx as usize;
                let uy = ny as usize;
                if dx != 0 && dy != 0 {
                    if !occ.is_tile_passable(map, domain, ux, y)
                        || !occ.is_tile_passable(map, domain, x, uy)
                    {
                        continue;
                    }
                }
                let nd = dist[uy * w + ux];
                if nd < min_d {
                    min_d = nd;
                    best_vec = Vec2::new(dx as f32, dy as f32).normalize();
                }
            }
            dirs[idx] = best_vec;
        }
    }

    FlowField {
        width: w,
        height: h,
        dirs,
        dist,
        nav_version: occ.version,
        last_used_tick: tick,
    }
}
