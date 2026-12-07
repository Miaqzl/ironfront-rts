mod decisions;
mod movement;
mod turrets;

use glam::Vec2;
use ironfront_core::{LayerId, MovementDomain};
use ironfront_data::WeaponDef;


#[inline]
pub(super) fn compute_lead_aim_point(
    shooter_pos: Vec2,
    target_pos: Vec2,
    target_vel: Vec2,
    weapon: &WeaponDef,
    rank: u8,
    rules: &ironfront_data::GameRules,
) -> Vec2 {
    if !weapon.effective_ammo_category().uses_target_leading()
        || weapon.hitscan
        || target_vel.length_squared() < 4.0
    {
        return target_pos;
    }
    let lead_factor = rules
        .veterancy
        .lead_accuracy_by_rank
        .get(rank.min(3) as usize)
        .copied()
        .unwrap_or(0.25)
        .clamp(0.0, 1.0);
    if lead_factor <= 0.001 {
        return target_pos;
    }
    let speed = weapon.projectile_speed.max(60.0);
    let t1 = (shooter_pos.distance(target_pos) / speed).clamp(0.0, 2.2);
    let p1 = target_pos + target_vel * (t1 * lead_factor);
    let t2 = (shooter_pos.distance(p1) / speed).clamp(0.0, 2.2);
    target_pos + target_vel * (t2 * lead_factor)
}

#[inline]
pub(super) fn can_weapon_hit(weapon: &WeaponDef, target: &ironfront_data::UnitDef, target_layer: LayerId) -> bool {
    if let Some(min_l) = weapon.min_target_layer {
        if target_layer.0 < min_l {
            return false;
        }
    }
    if let Some(max_l) = weapon.max_target_layer {
        if target_layer.0 > max_l {
            return false;
        }
    }
    if target_layer <= LayerId::SUBMERGED {
        return weapon.can_hit_submerged;
    }
    if target_layer >= LayerId::LOW_AIR {
        return weapon.can_hit_air;
    }
    match target.domain {
        MovementDomain::Land
        | MovementDomain::Amphibious
        | MovementDomain::Building
        | MovementDomain::Air => weapon.can_hit_land,
        MovementDomain::Sea => weapon.can_hit_sea,
    }
}

