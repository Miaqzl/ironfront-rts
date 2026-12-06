use std::collections::VecDeque;

use glam::Vec2;
use ironfront_core::MovementDomain;
use rustc_hash::FxHashMap;

use crate::GameMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FlowKey {
    domain: MovementDomain,
    goal_x: u16,
    goal_y: u16,
}

#[derive(Debug, Clone)]
pub struct FlowField {
    width: usize,
    height: usize,
    dirs: Vec<Vec2>,
    dist: Vec<u32>,
    last_used_tick: u64,
}

impl FlowField {
    #[inline]
    pub fn sample(&self, tx: usize, ty: usize) -> Vec2 {
        let cx = tx.min(self.width - 1);
        let cy = ty.min(self.height - 1);
        self.dirs[cy * self.width + cx]
    }

    #[inline]
    pub fn is_reachable(&self, tx: usize, ty: usize) -> bool {
        let cx = tx.min(self.width - 1);
        let cy = ty.min(self.height - 1);
        self.dist[cy * self.width + cx] != u32::MAX
    }
}

/// Multi-domain Flow Field cache.
/// When 5,000 units are ordered to the same target, only ONE BFS flow field is computed.
#[derive(Debug, Default)]
pub struct FlowFieldCache {
    fields: FxHashMap<FlowKey, FlowField>,
    max_entries: usize,
}

impl FlowFieldCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            fields: FxHashMap::default(),
            max_entries,
        }
    }

    pub fn ensure_field(
        &mut self,
        map: &GameMap,
        domain: MovementDomain,
        goal_tile: (usize, usize),
        tick: u64,
    ) {
        if domain == MovementDomain::Air || domain == MovementDomain::Building {
            return;
        }
        let key = FlowKey {
            domain,
            goal_x: goal_tile.0 as u16,
            goal_y: goal_tile.1 as u16,
        };
        if let Some(existing) = self.fields.get_mut(&key) {
            existing.last_used_tick = tick;
            return;
        }

        if self.fields.len() >= self.max_entries {
            if let Some(oldest_key) = self
                .fields
                .iter()
                .min_by_key(|(_, v)| v.last_used_tick)
                .map(|(&k, _)| k)
            {
                self.fields.remove(&oldest_key);
            }
        }

        let field = compute_flow_field(map, domain, goal_tile, tick);
        self.fields.insert(key, field);
    }

    #[inline]
    pub fn sample(
        &self,
        domain: MovementDomain,
        goal_tile: (usize, usize),
        curr_tile: (usize, usize),
    ) -> Option<Vec2> {
        let key = FlowKey {
            domain,
            goal_x: goal_tile.0 as u16,
            goal_y: goal_tile.1 as u16,
        };
        self.fields.get(&key).map(|f| f.sample(curr_tile.0, curr_tile.1))
    }

    /// Returns true if a BFS flow field exists for `goal_tile` AND proves `curr_tile` has NO connected path to it.
    #[inline]
    pub fn is_unreachable(
        &self,
        domain: MovementDomain,
        goal_tile: (usize, usize),
        curr_tile: (usize, usize),
    ) -> bool {
        let key = FlowKey {
            domain,
            goal_x: goal_tile.0 as u16,
            goal_y: goal_tile.1 as u16,
        };
        self.fields
            .get(&key)
            .map_or(false, |f| !f.is_reachable(curr_tile.0, curr_tile.1))
    }
}

fn compute_flow_field(
    map: &GameMap,
    domain: MovementDomain,
    goal: (usize, usize),
    tick: u64,
) -> FlowField {
    let w = map.width;
    let h = map.height;
    let total = w * h;
    let mut dist = vec![u32::MAX; total];
    let mut queue = VecDeque::with_capacity(4096);

    // Snap goal to nearest passable tile so clicking inside water/cliffs still builds a full valid flow field!
    let raw_world = map.tile_to_world_center(goal.0.min(w - 1), goal.1.min(h - 1));
    let passable_world = map.find_nearest_passable(raw_world, domain);
    let (gx, gy) = map.world_to_tile(passable_world);
    let gidx = gy * w + gx;
    dist[gidx] = 0;
    queue.push_back((gx, gy));

    const CARDINALS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

    while let Some((x, y)) = queue.pop_front() {
        let d = dist[y * w + x];
        for (dx, dy) in CARDINALS {
            let nx = x as i32 + dx;
            let ny = y as i32 + dy;
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                continue;
            }
            let ux = nx as usize;
            let uy = ny as usize;
            let nidx = uy * w + ux;
            if dist[nidx] != u32::MAX {
                continue;
            }
            if !map.terrain_at_tile(ux, uy).is_passable(domain) {
                continue;
            }
            dist[nidx] = d + 1;
            queue.push_back((ux, uy));
        }
    }

    let mut dirs = vec![Vec2::ZERO; total];
    const NEIGHBORS8: [(i32, i32); 8] = [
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
            let best_d = dist[idx];
            if best_d == 0 || best_d == u32::MAX {
                continue;
            }
            let mut min_d = best_d;
            let mut best_vec = Vec2::ZERO;
            for (dx, dy) in NEIGHBORS8 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let ux = nx as usize;
                let uy = ny as usize;
                // Avoid cutting corners through impassable tiles on diagonals
                if dx != 0 && dy != 0 {
                    if !map.terrain_at_tile((x as i32 + dx) as usize, y).is_passable(domain)
                        || !map.terrain_at_tile(x, (y as i32 + dy) as usize).is_passable(domain)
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
        last_used_tick: tick,
    }
}
