use std::path::PathBuf;
use std::time::Instant;

use glam::Vec2;
use ironfront_core::{FactionId, UnitBranch};
use ironfront_data::DataRegistry;
use ironfront_sim::SimWorld;

#[test]
fn verify_roster_and_10k_unit_performance() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("load TOML registry");

    let land_count = registry
        .all()
        .iter()
        .filter(|d| d.branch == UnitBranch::Land)
        .count();
    let sea_count = registry
        .all()
        .iter()
        .filter(|d| d.branch == UnitBranch::Sea)
        .count();
    let air_count = registry
        .all()
        .iter()
        .filter(|d| d.branch == UnitBranch::Air)
        .count();
    let defense_count = registry
        .all()
        .iter()
        .filter(|d| d.branch == UnitBranch::Defense)
        .count();

    assert!(land_count >= 5, "Need >= 5 land units, got {land_count}");
    assert!(sea_count >= 5, "Need >= 5 sea units, got {sea_count}");
    assert!(air_count >= 5, "Need >= 5 air units, got {air_count}");
    assert!(defense_count >= 5, "Need >= 5 defense turrets, got {defense_count}");

    let mut world = SimWorld::new(160, 160, 42);
    let ww = world.map.world_width();
    let wh = world.map.world_height();
    world.spawn_stress_army(&registry, FactionId::PLAYER, Vec2::new(ww * 0.3, wh * 0.3), 5000, 1200.0);
    world.spawn_stress_army(&registry, FactionId::ENEMY, Vec2::new(ww * 0.7, wh * 0.7), 5000, 1200.0);
    assert_eq!(world.units.alive_count, 10_000);

    // Warm up 2 ticks, then measure 20 ticks of 10,000 units simultaneously moving & fighting
    for _ in 0..2 {
        world.step(&registry, 1.0 / 30.0);
    }
    let t0 = Instant::now();
    for _ in 0..20 {
        world.step(&registry, 1.0 / 30.0);
    }
    let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;
    println!(
        "10,000-unit simulation benchmark: avg {:.2} ms/tick (units={}, projectiles={}, pd_intercepts={})",
        avg_ms,
        world.metrics.unit_count,
        world.metrics.projectile_count,
        world.metrics.interceptions_total
    );
}
