use std::path::PathBuf;
use std::time::Instant;

use glam::Vec2;
use ironfront_core::{FactionId, SimCommand, UnitBranch};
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

#[test]
fn verify_v1_1_pathfinding_buildings_formations_and_arrival() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("Load data registry");
    let mbt_id = registry.find_id("main_battle_tank").expect("main_battle_tank");
    let arty_id = registry.find_id("rocket_artillery").expect("rocket_artillery");
    let turret_id = registry.find_id("turret_autocannon").expect("turret_autocannon");

    // Create flat open grass test arena so terrain never interferes with building-wall & formation assertions
    let mut world = SimWorld::new(80, 80, 42);
    world.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world.set_bot(FactionId::ENEMY, None);
    world.faction_stats[0].active = true;

    // 1. Building Wall Bypass: place a vertical wall of 5 turrets at x = 960, y = 768..1152
    for row in 0..5 {
        let wall_pos = Vec2::new(960.0, 800.0 + row as f32 * 64.0);
        world.units.spawn(turret_id, &registry, FactionId::PLAYER, wall_pos, 0.0);
    }
    world.nav_dirty = true;

    // Spawn MBT directly left of the building wall and order it straight across to the right side!
    let start_pos = Vec2::new(760.0, 928.0);
    let goal_pos = Vec2::new(1180.0, 928.0);
    let scout = world.units.spawn(mbt_id, &registry, FactionId::PLAYER, start_pos, 0.0);
    world.apply_commands(
        &[SimCommand::Move {
            faction: FactionId::PLAYER,
            units: vec![scout],
            target: goal_pos,
            attack_move: false,
        }],
        &registry,
    );
    // Verify dynamic NavOccupancy blocked the wall tiles so LOS is FALSE and weighted FlowField routes around!
    assert!(
        !world.nav_occ.has_clear_los(
            &world.map,
            ironfront_core::MovementDomain::Land,
            start_pos,
            goal_pos,
            15.0
        ),
        "Building wall must block direct LOS so unit routes around!"
    );

    for _ in 0..420 {
        world.step(&registry, 1.0 / 30.0);
    }
    let final_pos = world.units.pos[scout.index as usize];
    assert!(
        final_pos.distance(goal_pos) < 55.0,
        "Tank must successfully route AROUND building wall to goal (final_pos={final_pos:?}, dist={:.1})",
        final_pos.distance(goal_pos)
    );
    assert_eq!(
        world.units.order[scout.index as usize],
        ironfront_sim::OrderKind::Idle,
        "Tank must settle into Idle upon reaching goal"
    );

    // 2. Role-Sorted Formation + AttackMove Arrival + No-Clump Jitter Test:
    // Spawn 6 MBTs + 6 Rocket Artillery at bottom-left, AttackMove all 12 to open plain at (1600, 1400)!
    let mut squad = Vec::new();
    let mut mbt_indices = Vec::new();
    let mut arty_indices = Vec::new();
    for i in 0..6 {
        let u = world.units.spawn(
            mbt_id,
            &registry,
            FactionId::PLAYER,
            Vec2::new(1200.0 + (i % 3) as f32 * 36.0, 1400.0 + (i / 3) as f32 * 36.0),
            0.0,
        );
        mbt_indices.push(u.index as usize);
        squad.push(u);
    }
    for i in 0..6 {
        let u = world.units.spawn(
            arty_id,
            &registry,
            FactionId::PLAYER,
            Vec2::new(1200.0 + (i % 3) as f32 * 36.0, 1480.0 + (i / 3) as f32 * 36.0),
            0.0,
        );
        arty_indices.push(u.index as usize);
        squad.push(u);
    }
    let form_target = Vec2::new(1680.0, 1440.0);
    world.apply_commands(
        &[SimCommand::Move {
            faction: FactionId::PLAYER,
            units: squad.clone(),
            target: form_target,
            attack_move: true,
        }],
        &registry,
    );

    // Verify front/rear tactical formation assignment: MBTs must have higher average X (closer to east front) than Artillery!
    let avg_mbt_target_x: f32 =
        mbt_indices.iter().map(|&i| world.units.move_target[i].x).sum::<f32>() / 6.0;
    let avg_arty_target_x: f32 =
        arty_indices.iter().map(|&i| world.units.move_target[i].x).sum::<f32>() / 6.0;
    assert!(
        avg_mbt_target_x > avg_arty_target_x + 15.0,
        "Frontline MBTs (avg_x={avg_mbt_target_x:.1}) must be placed ahead of rear Rocket Artillery (avg_x={avg_arty_target_x:.1})"
    );

    for _ in 0..420 {
        world.step(&registry, 1.0 / 30.0);
    }
    let idle_cnt = squad
        .iter()
        .filter(|u| world.units.order[u.index as usize] == ironfront_sim::OrderKind::Idle)
        .count();
    assert_eq!(
        idle_cnt,
        squad.len(),
        "ALL 12 AttackMove formation units must cleanly settle into Idle without destination jitter! ({idle_cnt}/12 idle)"
    );
}

#[test]
fn verify_v1_1_1_core_logic_bugfixes_and_anti_cheat() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("Load data registry");
    let lf_id = registry.find_id("land_factory").expect("land_factory");
    let mbt_id = registry.find_id("main_battle_tank").expect("main_battle_tank");
    let ff_id = registry.find_id("flying_fortress").expect("flying_fortress");
    let trooper_id = registry.find_id("shock_trooper").expect("shock_trooper");
    let pd_id = registry.find_id("turret_point_defense").expect("turret_point_defense");

    let mut world = SimWorld::new(80, 80, 101);
    world.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world.set_bot(FactionId::ENEMY, None);
    world.faction_stats[0].active = true;
    world.faction_stats[1].active = true;
    world.faction_credits[0] = 50_000.0;

    // 1. Anti-cheat: Land Factory MUST reject queuing Air units (`flying_fortress`)!
    let fac = world.units.spawn(lf_id, &registry, FactionId::PLAYER, Vec2::new(640.0, 640.0), 0.0);
    assert!(
        !world.units.has_rally_point[fac.index as usize],
        "Fresh factory must NOT have a preset rally point!"
    );
    let credits_pre = world.credits(FactionId::PLAYER);
    world.apply_commands(
        &[SimCommand::QueueProduction {
            faction: FactionId::PLAYER,
            factory: fac,
            def_id: ff_id,
            count: 1,
        }],
        &registry,
    );
    assert!(world.units.build_queue[fac.index as usize].is_empty());
    assert!((world.credits(FactionId::PLAYER) - credits_pre).abs() < 0.01);

    // 2. Anti-cheat: BuildStructure MUST reject non-building unit OR empty builders list!
    let count_pre = world.units.alive_count;
    world.apply_commands(
        &[
            SimCommand::BuildStructure {
                faction: FactionId::PLAYER,
                builders: vec![],
                def_id: lf_id,
                pos: Vec2::new(800.0, 640.0),
            },
            SimCommand::BuildStructure {
                faction: FactionId::PLAYER,
                builders: vec![fac],
                def_id: mbt_id,
                pos: Vec2::new(864.0, 640.0),
            },
        ],
        &registry,
    );
    assert_eq!(world.units.alive_count, count_pre, "Illegal BuildStructure commands must be rejected");

    // 3. PD De-duplication: 2 PD turrets facing 2 enemy missiles on the SAME tick must intercept BOTH!
    world.units.spawn(pd_id, &registry, FactionId::PLAYER, Vec2::new(1000.0, 1000.0), 0.0);
    world.units.spawn(pd_id, &registry, FactionId::PLAYER, Vec2::new(1040.0, 1000.0), 0.0);
    for oy in [-15.0f32, 15.0] {
        world.projectiles.push(ironfront_sim::Projectile {
            alive: true,
            faction: FactionId::ENEMY,
            source_unit: ironfront_core::UnitId::INVALID,
            source_def: mbt_id,
            weapon_idx: 0,
            pos: Vec2::new(1080.0, 1000.0 + oy),
            prev_pos: Vec2::new(1080.0, 1000.0 + oy),
            vel: Vec2::new(-120.0, 0.0),
            target_pos: Vec2::new(1000.0, 1000.0),
            target_unit: ironfront_core::UnitId::INVALID,
            speed: 120.0,
            max_speed: 120.0,
            accel: 0.0,
            turn_rate: 7.5,
            damage: 50.0,
            armor_pen: 0.0,
            shield_pierce: 0.0,
            splash_radius: 0.0,
            kind: ironfront_data::ProjectileKind::Missile,
            category: ironfront_data::AmmoCategory::Missile,
            trail_style: ironfront_data::TrailStyle::MissilePlume,
            impact_style: ironfront_data::ImpactStyle::MissileBlast,
            pierce_remaining: 0,
            last_pierced_unit: ironfront_core::UnitId::INVALID,
            visual_size: [10.0, 3.0],
            interceptable: true,
            can_hit_air: false,
            can_hit_submerged: false,
            ballistic_arc: 0.0,
            total_flight_time: 1.0,
            elapsed_flight: 0.0,
            height: 0.0,
            start_z: 10.0,
            target_z: 10.0,
            life: 2.0,
        });
    }
    world.step(&registry, 1.0 / 30.0);
    assert_eq!(
        world.faction_stats[0].pd_intercepts, 2,
        "2 PD turrets must split targets and intercept BOTH missiles in 1 tick!"
    );

    // 4. Continuous swept segment collision: ultra-fast railgun shot (1500 px/s = 50px/tick) MUST NOT tunnel through tiny trooper!
    let target_inf = world.units.spawn(trooper_id, &registry, FactionId::ENEMY, Vec2::new(1525.0, 1500.0), 0.0);
    let hp_pre = world.units.hp[target_inf.index as usize];
    world.projectiles.push(ironfront_sim::Projectile {
        alive: true,
        faction: FactionId::PLAYER,
        source_unit: ironfront_core::UnitId::INVALID,
        source_def: mbt_id,
        weapon_idx: 0,
        pos: Vec2::new(1500.0, 1500.0),
        prev_pos: Vec2::new(1500.0, 1500.0),
        vel: Vec2::new(1500.0, 0.0), // Jumps from x=1500 to x=1550 in 1 tick, leaping right across x=1525!
        target_pos: Vec2::new(1525.0, 1500.0),
        target_unit: target_inf,
        speed: 1500.0,
        max_speed: 1500.0,
        accel: 0.0,
        turn_rate: 7.5,
        damage: 40.0,
        armor_pen: 10.0,
        shield_pierce: 0.0,
        splash_radius: 0.0,
        kind: ironfront_data::ProjectileKind::Railgun,
        category: ironfront_data::AmmoCategory::HeavyRailgun,
        trail_style: ironfront_data::TrailStyle::RailgunIon,
        impact_style: ironfront_data::ImpactStyle::RailgunArc,
        pierce_remaining: 0,
        last_pierced_unit: ironfront_core::UnitId::INVALID,
        visual_size: [20.0, 3.0],
        interceptable: false,
        can_hit_air: false,
        can_hit_submerged: false,
        ballistic_arc: 0.0,
        total_flight_time: 0.2,
        elapsed_flight: 0.0,
        height: 0.0,
        start_z: 10.0,
        target_z: 10.0,
        life: 0.5,
    });
    world.step(&registry, 1.0 / 30.0);
    assert!(
        !world.units.alive[target_inf.index as usize]
            || world.units.hp[target_inf.index as usize] < hp_pre,
        "High-speed railgun shell must hit tiny infantry via swept segment collision (no tunneling!)"
    );

    // 5. AttackTarget cleanup: when locked target dies, attacker reverts cleanly to Idle!
    let attacker = world.units.spawn(mbt_id, &registry, FactionId::PLAYER, Vec2::new(400.0, 400.0), 0.0);
    let dead_enemy = world.units.spawn(trooper_id, &registry, FactionId::ENEMY, Vec2::new(500.0, 400.0), 0.0);
    world.apply_commands(
        &[SimCommand::AttackTarget {
            faction: FactionId::PLAYER,
            units: vec![attacker],
            target: dead_enemy,
        }],
        &registry,
    );
    world.units.despawn(dead_enemy.index as usize);
    world.step(&registry, 1.0 / 30.0);
    assert_eq!(
        world.units.order[attacker.index as usize],
        ironfront_sim::OrderKind::Idle,
        "Unit with AttackTarget on dead enemy must revert cleanly to Idle"
    );
}
