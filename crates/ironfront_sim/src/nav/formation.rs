use glam::Vec2;
use ironfront_core::MovementDomain;

use crate::map::GameMap;

use super::occupancy::NavOccupancy;

/// Input descriptor for computing clean multi-unit tactical formation slots.
#[derive(Debug, Clone, Copy)]
pub struct FormationUnitInput {
    pub unit_idx: usize,
    pub pos: Vec2,
    pub radius: f32,
    pub weapon_range: f32,
    pub max_hp: f32,
    pub domain: MovementDomain,
}

/// Compute non-overlapping tactical formation destinations around `target` for a selected group.
///
/// Automatically puts short-range / high-HP frontline units (tanks, mechs, shock troopers) in the
/// forward ranks facing the march direction, and long-range artillery / support units in the rear!
/// Every unit still shares ONE group FlowField during long marches and fans out into its personal
/// slot upon approaching the destination, eliminating终点 clumping and jitter!
pub fn compute_formation_slots(
    map: &GameMap,
    occ: &NavOccupancy,
    units: &[FormationUnitInput],
    target: Vec2,
) -> Vec<(usize, Vec2)> {
    if units.is_empty() {
        return Vec::new();
    }
    if units.len() == 1 {
        let u = units[0];
        let dest = occ.find_nearest_passable(map, target, u.domain);
        return vec![(u.unit_idx, dest)];
    }

    // 1. Compute group centroid & march direction
    let mut centroid = Vec2::ZERO;
    let mut avg_radius = 0.0f32;
    for u in units {
        centroid += u.pos;
        avg_radius += u.radius;
    }
    centroid /= units.len() as f32;
    avg_radius /= units.len() as f32;

    let forward = (target - centroid).normalize_or_zero();
    let forward = if forward.length_squared() > 0.01 {
        forward
    } else {
        Vec2::X
    };
    let right = Vec2::new(-forward.y, forward.x);

    // 2. Deterministic tactical sorting: Frontline (shorter range, higher HP) -> Rear (artillery, builders)
    let mut sorted: Vec<FormationUnitInput> = units.to_vec();
    sorted.sort_by(|a, b| {
        let score = |u: &FormationUnitInput| -> i32 {
            // Unarmed/builder units go to the very back; otherwise shorter weapon range + higher HP goes front!
            if u.weapon_range < 10.0 {
                100_000
            } else {
                (u.weapon_range * 10.0) as i32 - (u.max_hp * 0.6) as i32
            }
        };
        score(a)
            .cmp(&score(b))
            .then_with(|| a.unit_idx.cmp(&b.unit_idx))
    });

    // 3. Adaptive compact rectangular tactical formation
    let n = sorted.len();
    let cols = ((n as f32 * 1.45).sqrt().ceil() as usize).clamp(2, 12);
    let rows = (n + cols - 1) / cols;
    let spacing = (avg_radius * 2.55).clamp(24.0, 56.0);
    let half_rows = (rows as f32 - 1.0) * 0.5;

    let mut out = Vec::with_capacity(n);
    for (i, u) in sorted.iter().enumerate() {
        let row = i / cols;
        let col = i % cols;
        let row_len = if row + 1 == rows {
            n - row * cols
        } else {
            cols
        };
        let half_cols = (row_len as f32 - 1.0) * 0.5;

        // Row 0 is the front line (+forward), later rows step backward (-forward)
        let fwd_off = (half_rows - row as f32) * spacing;
        let lat_off = (col as f32 - half_cols) * spacing;
        let raw_slot = target + forward * fwd_off + right * lat_off;
        let clamped = Vec2::new(
            raw_slot.x.clamp(24.0, map.world_width() - 24.0),
            raw_slot.y.clamp(24.0, map.world_height() - 24.0),
        );
        let final_slot = occ.find_nearest_passable(map, clamped, u.domain);
        out.push((u.unit_idx, final_slot));
    }
    out
}
