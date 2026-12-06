use std::path::PathBuf;
use std::time::Instant;

use glam::Vec2;
use ironfront_core::{FactionId, SimCommand, StartingForcePreset, UnitBranch};
use ironfront_data::DataRegistry;
use ironfront_sim::{ReplayInitConfig, ReplayPlayback, SimWorld};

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

#[test]
fn verify_save_load_and_deterministic_replay() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("load TOML registry");

    let mut world = SimWorld::new(120, 120, 999);
    world.init_config = ReplayInitConfig {
        map_cfg: ironfront_core::MapGenConfig {
            width: 120,
            height: 120,
            seed: 999,
            ..Default::default()
        },
        starting_force: StartingForcePreset::SkirmishForce,
        ..Default::default()
    };
    world.setup_match_with_preset(
        &registry,
        &[(FactionId::PLAYER, 0), (FactionId::ENEMY, 1)],
        StartingForcePreset::SkirmishForce,
        Some(FactionId::PLAYER),
    );
    world.set_bot(FactionId::ENEMY, None);

    // Issue a real player Move command at tick 5 and run 60 ticks
    for t in 0..60 {
        if t == 5 {
            let p_units: Vec<_> = (0..world.units.len())
                .filter(|&i| world.units.alive[i] && world.units.faction[i] == FactionId::PLAYER)
                .map(|i| world.units.unit_id(i))
                .collect();
            world.apply_commands(
                &[SimCommand::Move {
                    faction: FactionId::PLAYER,
                    units: p_units,
                    target: Vec2::new(2000.0, 2000.0),
                    attack_move: true,
                }],
                &registry,
            );
        }
        world.step(&registry, 1.0 / 30.0);
    }

    // 1. Test SaveGame JSON round-trip
    let sg = world.to_save_game("test_save");
    let sg_json = serde_json::to_string(&sg).expect("serialize save");
    let sg_back: ironfront_sim::SaveGame = serde_json::from_str(&sg_json).expect("deserialize save");
    let loaded = SimWorld::from_save_game(sg_back);
    assert_eq!(loaded.tick, world.tick);
    assert_eq!(loaded.units.alive_count, world.units.alive_count);
    assert!((loaded.credits(FactionId::PLAYER) - world.credits(FactionId::PLAYER)).abs() < 0.01);

    // 2. Test Deterministic Replay JSON round-trip & playback match
    let rep = world.to_replay_file("test_replay");
    let rep_json = serde_json::to_string(&rep).expect("serialize replay");
    let rep_back: ironfront_sim::ReplayFile =
        serde_json::from_str(&rep_json).expect("deserialize replay");
    let (mut pb, mut rep_world) = ReplayPlayback::start(rep_back, &registry);
    while !pb.is_finished(&rep_world) {
        pb.step_tick(&mut rep_world, &registry, 1.0 / 30.0);
    }
    assert_eq!(rep_world.tick, world.tick);
    assert_eq!(rep_world.units.alive_count, world.units.alive_count);
    assert!((rep_world.credits(FactionId::PLAYER) - world.credits(FactionId::PLAYER)).abs() < 0.01);
}
