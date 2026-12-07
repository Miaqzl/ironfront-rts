use glam::Vec2;
use ironfront_data::{DataRegistry, UnitDef};
use ironfront_sim::SimWorld;

/// Mandatory Rusted-Warfare-style tactical grid snapping for all buildings.
/// Odd-tile widths snap to cell centers; even-tile widths snap to grid intersections.
pub fn snap_building_to_grid(
    world_pos: Vec2,
    _enabled: bool,
    grid_size: f32,
    footprint: [u32; 2],
) -> Vec2 {
    let g = grid_size.max(8.0);
    let sx = if footprint[0] % 2 == 1 {
        (world_pos.x / g).floor() * g + g * 0.5
    } else {
        (world_pos.x / g).round() * g
    };
    let sy = if footprint[1] % 2 == 1 {
        (world_pos.y / g).floor() * g + g * 0.5
    } else {
        (world_pos.y / g).round() * g
    };
    Vec2::new(sx, sy)
}

/// Computes a clean grid-aligned row or column of non-overlapping building centers when drag-placing.
pub fn compute_build_line_positions(
    start_world: Vec2,
    end_world: Vec2,
    grid_size: f32,
    footprint: [u32; 2],
) -> Vec<Vec2> {
    let g = grid_size.max(8.0);
    let p0 = snap_building_to_grid(start_world, true, g, footprint);
    let p1 = snap_building_to_grid(end_world, true, g, footprint);
    let step_x = footprint[0].max(1) as f32 * g;
    let step_y = footprint[1].max(1) as f32 * g;
    let delta = p1 - p0;
    if delta.x.abs() < step_x * 0.6 && delta.y.abs() < step_y * 0.6 {
        return vec![p0];
    }
    let mut out = Vec::new();
    let max_count = 16usize;
    if delta.x.abs() >= delta.y.abs() {
        let dir = delta.x.signum();
        let count = ((delta.x.abs() / step_x).floor() as usize + 1).min(max_count);
        for i in 0..count {
            out.push(Vec2::new(p0.x + dir * step_x * i as f32, p0.y));
        }
    } else {
        let dir = delta.y.signum();
        let count = ((delta.y.abs() / step_y).floor() as usize + 1).min(max_count);
        for i in 0..count {
            out.push(Vec2::new(p0.x, p0.y + dir * step_y * i as f32));
        }
    }
    out
}

/// Snap building cursor to grid OR directly onto the nearest strategic mineral vein if `requires_resource_node`.
pub fn snap_building_for_def(
    world: &SimWorld,
    world_pos: Vec2,
    grid_size: f32,
    def: &UnitDef,
) -> Vec2 {
    if def.requires_resource_node {
        if let Some(vein) = world.map.find_nearest_resource_node(world_pos, 115.0) {
            return vein;
        }
    }
    snap_building_to_grid(world_pos, true, grid_size, def.effective_footprint_tiles(grid_size))
}

/// Checks terrain passability across every cell of the building's footprint, strategic resource vein requirement,
/// AND non-overlap with existing structures.
pub fn is_building_placement_valid(
    world: &SimWorld,
    registry: &DataRegistry,
    center: Vec2,
    def: &UnitDef,
    grid_size: f32,
) -> bool {
    if def.requires_resource_node
        && world.map.find_nearest_resource_node(center, 24.0).is_none()
    {
        return false;
    }
    let [fw, fh] = def.effective_footprint_tiles(grid_size);
    let g = grid_size.max(8.0);
    let start_x = center.x - (fw as f32 * g) * 0.5 + g * 0.5;
    let start_y = center.y - (fh as f32 * g) * 0.5 + g * 0.5;
    for ty in 0..fh.min(8) {
        for tx in 0..fw.min(8) {
            let cell = Vec2::new(start_x + tx as f32 * g, start_y + ty as f32 * g);
            if !world.map.is_passable_world(cell, def.domain) {
                return false;
            }
        }
    }
    let mut blocked = false;
    world.unit_grid.query_radius(center, def.radius + 64.0, |u_u32| {
        if blocked {
            return;
        }
        let idx = u_u32 as usize;
        if world.units.alive[idx] {
            let odef = registry.get(world.units.def_id[idx]);
            if odef.is_building {
                let min_d = (def.radius + odef.radius) * 0.92;
                if world.units.pos[idx].distance_squared(center) < min_d * min_d {
                    blocked = true;
                }
            }
        }
    });
    !blocked
}
