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

#[test]
fn verify_modder_detail_engine_and_grid_snap() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("load TOML registry");

    // 1. Verify official effect templates loaded & all TOML references are valid (zero dangling ids!)
    assert!(
        registry.effect_count() >= 10,
        "Expected >= 10 official effects, got {}",
        registry.effect_count()
    );
    for def in registry.all() {
        for em in &def.emitters {
            assert!(
                registry.effect(&em.effect).is_some(),
                "Unit '{}' emitter '{}' references missing effect '{}'",
                def.id,
                em.name,
                em.effect
            );
        }
        for w in &def.weapons {
            if let Some(ref e) = w.casing_effect {
                assert!(
                    registry.effect(e).is_some(),
                    "Unit '{}' weapon '{}' missing casing_effect '{}'",
                    def.id,
                    w.name,
                    e
                );
            }
            if let Some(ref e) = w.trail_effect {
                assert!(
                    registry.effect(e).is_some(),
                    "Unit '{}' weapon '{}' missing trail_effect '{}'",
                    def.id,
                    w.name,
                    e
                );
            }
            if let Some(ref e) = w.impact_effect {
                assert!(
                    registry.effect(e).is_some(),
                    "Unit '{}' weapon '{}' missing impact_effect '{}'",
                    def.id,
                    w.name,
                    e
                );
            }
        }
    }

    // 2. Verify tank recoil + hull_kick + casing ejection event on fire
    let mbt_id = registry.find_id("main_battle_tank").expect("main_battle_tank");
    let mbt_def = registry.get(mbt_id);
    assert!(!mbt_def.emitters.is_empty(), "MBT should have exhaust/damage emitters");
    assert!(mbt_def.weapons[0].recoil_distance > 0.0);
    assert!(mbt_def.weapons[0].hull_kick > 0.0);
    assert!(mbt_def.weapons[0].casing_effect.is_some());

    let mut world = SimWorld::new(80, 80, 7);
    let p_pos = world.map.find_nearest_passable(Vec2::new(400.0, 400.0), mbt_def.domain);
    let shooter = world.units.spawn(mbt_id, &registry, FactionId::PLAYER, p_pos, 0.0);
    let _target = world.units.spawn(mbt_id, &registry, FactionId::ENEMY, p_pos + Vec2::new(150.0, 0.0), std::f32::consts::PI);
    let mut saw_recoil = false;
    let mut saw_casing = false;
    for _ in 0..45 {
        world.step(&registry, 1.0 / 30.0);
        if world.units.turret_recoil[shooter.index as usize] > 0.1
            && world.units.hull_recoil[shooter.index as usize] > 0.05
        {
            saw_recoil = true;
        }
        for ev in &world.vfx_events {
            if matches!(
                ev,
                ironfront_sim::VfxEvent::NamedEffect {
                    slot: ironfront_sim::NamedEffectSlot::Casing,
                    ..
                }
            ) {
                saw_casing = true;
            }
        }
    }
    assert!(saw_recoil, "Expected MBT firing to trigger turret & hull recoil");
    assert!(saw_casing, "Expected MBT firing to emit brass casing VFX event");

    // 3. Verify authoritative sim-side strategic resource vein snapping, overlap rejection & SellBuilding refund!
    let eng_id = registry.find_id("combat_engineer").expect("combat_engineer");
    let ext_id = registry.find_id("resource_extractor").expect("resource_extractor");
    let lf_id = registry.find_id("land_factory").expect("land_factory");
    let mbt_cost = registry.get(mbt_id).cost;
    world.faction_credits[FactionId::PLAYER.0 as usize] = 5000.0;
    assert!(
        !world.map.resource_nodes.is_empty(),
        "Generated map must include strategic resource veins"
    );
    let vein = world.map.resource_nodes[0];
    let eng = world.units.spawn(eng_id, &registry, FactionId::PLAYER, vein + Vec2::new(64.0, 0.0), 0.0);
    // Slightly unaligned click near a vein snaps directly onto the exact 32px mineral vein!
    let raw_pos = vein + Vec2::new(13.7, -11.2);
    world.apply_commands(
        &[SimCommand::BuildStructure {
            faction: FactionId::PLAYER,
            builders: vec![eng],
            def_id: ext_id,
            pos: raw_pos,
        }],
        &registry,
    );
    let built: Vec<usize> = (0..world.units.len())
        .filter(|&i| world.units.alive[i] && world.units.def_id[i] == ext_id)
        .collect();
    assert_eq!(built.len(), 1, "First extractor on free mineral vein should succeed");
    let snapped = world.units.pos[built[0]];
    assert!(
        snapped.distance(vein) < 0.01 && (snapped.x % 32.0).abs() < 0.001 && (snapped.y % 32.0).abs() < 0.001,
        "2x2 extractor must snap cleanly onto mineral vein at 32px grid intersection, got {snapped:?}"
    );
    // Second building on same vein must be rejected (anti-stacking for players & bots!)
    world.apply_commands(
        &[SimCommand::BuildStructure {
            faction: FactionId::PLAYER,
            builders: vec![eng],
            def_id: ext_id,
            pos: snapped + Vec2::new(5.0, -4.0),
        }],
        &registry,
    );
    let built_after: usize = (0..world.units.len())
        .filter(|&i| world.units.alive[i] && world.units.def_id[i] == ext_id)
        .count();
    assert_eq!(
        built_after, 1,
        "Overlapping BuildStructure on occupied vein must be rejected"
    );

    // 4. Verify CancelProduction (100% refund) & SellBuilding (75% refund for completed factory!)
    let fac_uid = world.units.spawn(lf_id, &registry, FactionId::PLAYER, vein + Vec2::new(192.0, 0.0), 0.0);
    let credits_before_q = world.credits(FactionId::PLAYER);
    world.apply_commands(
        &[SimCommand::QueueProduction {
            faction: FactionId::PLAYER,
            factory: fac_uid,
            def_id: mbt_id,
            count: 2,
        }],
        &registry,
    );
    assert!((world.credits(FactionId::PLAYER) - (credits_before_q - mbt_cost * 2.0)).abs() < 0.01);
    world.apply_commands(
        &[SimCommand::CancelProduction {
            faction: FactionId::PLAYER,
            factory: fac_uid,
            def_id: mbt_id,
        }],
        &registry,
    );
    assert!(
        (world.credits(FactionId::PLAYER) - (credits_before_q - mbt_cost)).abs() < 0.01,
        "CancelProduction must refund 100% of unit cost"
    );
    let credits_before_sell = world.credits(FactionId::PLAYER);
    let lf_cost = registry.get(lf_id).cost;
    world.apply_commands(
        &[SimCommand::SellBuilding {
            faction: FactionId::PLAYER,
            buildings: vec![fac_uid],
        }],
        &registry,
    );
    assert!(
        (world.credits(FactionId::PLAYER) - (credits_before_sell + lf_cost * 0.75 + mbt_cost)).abs() < 0.01,
        "SellBuilding must refund 75% building cost + 100% remaining queued units"
    );
}
