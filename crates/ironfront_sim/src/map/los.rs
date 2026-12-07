use glam::Vec2;
use ironfront_core::TerrainType;
use ironfront_data::AmmoCategory;

use super::{GameMap, TILE_SIZE};

/// Gun barrel height above the unit's current terrain surface (world units).
const TURRET_BARREL_HEIGHT: f32 = 10.0;
/// Minimum ballistic arc height required to lob shells cleanly over a vertical cliff wall.
pub const INDIRECT_ARC_THRESHOLD: f32 = 14.0;

impl GameMap {
    /// Returns true if a weapon fired from `shooter_pos` has a clear tactical Line of Fire to `target_pos`.
    ///
    /// Rules by ordnance & unit domain:
    /// - **Airborne shooter or airborne target**: Always clear (cruising altitude towers over cliffs).
    /// - **Guided `Missile`**: Automatically climbs over cliffs and ridges -> Always clear.
    /// - **`Artillery` or high-arc `HeavyShell` (`ballistic_arc >= 14.0`)**: Parabolic trajectory lobs cleanly over cliffs -> Clear.
    /// - **`Torpedo`**: Water-locked -> Every tile along the path MUST be water (`ShallowWater`/`DeepWater`).
    /// - **Direct fire (`Light`, `Medium`, `HeavyRailgun`, `Beam`, flat `HeavyShell`)**:
    ///   Traces a true 3D ray from `(shooter_pos, shooter_z)` to `(target_pos, target_z)`.
    ///   - Shooting downhill from a highland edge to a valley is CLEAR.
    ///   - Shooting up/down a wide Ramp is CLEAR.
    ///   - Shooting through an intervening highland/cliff ridge or firing straight into the base of a cliff wall is BLOCKED!
    pub fn has_line_of_fire(
        &self,
        shooter_pos: Vec2,
        shooter_airborne: bool,
        target_pos: Vec2,
        target_airborne: bool,
        category: AmmoCategory,
        ballistic_arc: f32,
    ) -> bool {
        if shooter_airborne || target_airborne {
            return true;
        }
        match category {
            AmmoCategory::Missile => return true,
            AmmoCategory::Artillery => return true,
            AmmoCategory::HeavyShell if ballistic_arc >= INDIRECT_ARC_THRESHOLD => return true,
            AmmoCategory::Torpedo => return self.has_clear_water_lane(shooter_pos, target_pos),
            _ => {}
        }

        let delta = target_pos - shooter_pos;
        let dist = delta.length();
        if dist <= TILE_SIZE * 0.75 {
            return true;
        }

        let z0 = self.surface_height_at_world(shooter_pos) + TURRET_BARREL_HEIGHT;
        let z1 = self.surface_height_at_world(target_pos) + TURRET_BARREL_HEIGHT;

        // Fast fixed-step 3D terrain raycast (~22px step < 32px tile -> never skips cliffs, <= 24 steps!)
        let step_px = 22.0f32;
        let steps = ((dist / step_px).ceil() as usize).clamp(2, 36);
        let inv_steps = 1.0 / steps as f32;
        let inv_tile = 1.0 / TILE_SIZE;
        let max_tx = self.width - 1;
        let max_ty = self.height - 1;
        let mw = self.width;
        let tiles = &self.tiles;
        let tiers = &self.tier;
        let has_tiers = tiers.len() == tiles.len();

        for s in 1..steps {
            let t = s as f32 * inv_steps;
            let px = shooter_pos.x + delta.x * t;
            let py = shooter_pos.y + delta.y * t;
            let tx = ((px * inv_tile) as usize).min(max_tx);
            let ty = ((py * inv_tile) as usize).min(max_ty);
            let idx = ty * mw + tx;
            let terrain = tiles[idx];
            if terrain == TerrainType::Cliff
                || terrain == TerrainType::HighlandGrass
                || terrain == TerrainType::HighlandSnow
            {
                let tr = if has_tiers { tiers[idx].clamp(2, 3) } else { 2 };
                let wall_z = if tr >= 3 { 52.0 } else { 26.0 };
                let ray_z = z0 + (z1 - z0) * t;
                if wall_z > ray_z + 1.5 {
                    return false;
                }
            }
        }
        true
    }

    /// Checks whether a water-only lane exists between `from` and `to` (for torpedoes).
    pub fn has_clear_water_lane(&self, from: Vec2, to: Vec2) -> bool {
        let delta = to - from;
        let dist = delta.length();
        if dist <= TILE_SIZE * 0.5 {
            return self.terrain_at_world(to).is_water();
        }
        let steps = ((dist / 14.0).ceil() as usize).clamp(2, 48);
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let p = from + delta * t;
            if !self.terrain_at_world(p).is_water() {
                return false;
            }
        }
        true
    }

    /// Mid-flight terrain impact check along segment `prev_pos -> pos` at projectile altitude `proj_z`.
    /// Returns `Some((impact_pos, on_water))` if the projectile slams into a cliff wall or shoreline!
    pub fn check_projectile_terrain_hit(
        &self,
        prev_pos: Vec2,
        pos: Vec2,
        proj_z: f32,
        category: AmmoCategory,
        ballistic_arc: f32,
    ) -> Option<(Vec2, bool)> {
        // Missiles climb over terrain; high-arc artillery clears cliffs cleanly
        if matches!(category, AmmoCategory::Missile | AmmoCategory::Artillery) {
            return None;
        }
        if category == AmmoCategory::HeavyShell && ballistic_arc >= INDIRECT_ARC_THRESHOLD {
            return None;
        }

        let delta = pos - prev_pos;
        let seg_len = delta.length();
        let samples = ((seg_len / 10.0).ceil() as usize).clamp(1, 8);

        if category == AmmoCategory::Torpedo {
            for s in 1..=samples {
                let p = prev_pos + delta * (s as f32 / samples as f32);
                if !self.terrain_at_world(p).is_water() {
                    return Some((p, true));
                }
            }
            return None;
        }

        // Direct-fire ordnance (`Light`, `Medium`, `HeavyRailgun`, flat `HeavyShell`)
        for s in 1..=samples {
            let p = prev_pos + delta * (s as f32 / samples as f32);
            let (tx, ty) = self.world_to_tile(p);
            let terrain = self.terrain_at_tile(tx, ty);
            if terrain == TerrainType::Cliff || terrain.is_highland() {
                let wall_z = self.surface_height_at_tile(tx, ty);
                if wall_z > proj_z + 2.0 {
                    return Some((p, false));
                }
            }
        }
        None
    }
}
