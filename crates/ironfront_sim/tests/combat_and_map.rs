use std::path::PathBuf;

use glam::Vec2;
use ironfront_core::{FactionId, SimCommand};
use ironfront_data::DataRegistry;
use ironfront_sim::SimWorld;

#[test]
fn verify_v1_2_ordnance_categories_leading_and_piercing() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("load assets");

    // 1. Standalone Ammo Catalog loaded & inherited across official units!
    assert!(
        registry.ammo_count() >= 15,
        "Expected >= 15 standalone ammo defs in assets/projectiles/, got {}",
        registry.ammo_count()
    );
    let trooper_id = registry.find_id("shock_trooper").unwrap();
    let mbt_id = registry.find_id("main_battle_tank").unwrap();
    let railgun_id = registry.find_id("turret_railgun").unwrap();
    let sam_id = registry.find_id("turret_sam").unwrap();
    let cc_id = registry.find_id("command_center").unwrap();
    let interceptor_id = registry.find_id("interceptor").unwrap();
    let buggy_id = registry.find_id("scout_buggy").unwrap();

    assert_eq!(
        registry.get(trooper_id).weapons[0].effective_ammo_category(),
        ironfront_data::AmmoCategory::Light
    );
    assert_eq!(
        registry.get(mbt_id).weapons[0].effective_ammo_category(),
        ironfront_data::AmmoCategory::Medium
    );
    assert_eq!(
        registry.get(railgun_id).weapons[0].effective_ammo_category(),
        ironfront_data::AmmoCategory::HeavyRailgun
    );
    assert!(
        registry.get(railgun_id).weapons[0].pierce_count >= 2,
        "Railgun turret must inherit pierce_count >= 2 from railgun_slug.toml"
    );
    assert!(
        registry.get(cc_id).weapons[0].hitscan,
        "Command Center defense laser must inherit hitscan=true from laser_beam.toml"
    );

    // 2. Tactical AmmoCategory x ArmorClass Damage Matrix
    let matrix = &registry.rules.combat.damage_vs_armor;
    let light_vs_heavy = matrix.multiplier(
        ironfront_data::AmmoCategory::Light,
        ironfront_data::ArmorClass::Heavy,
    );
    let rail_vs_heavy = matrix.multiplier(
        ironfront_data::AmmoCategory::HeavyRailgun,
        ironfront_data::ArmorClass::Heavy,
    );
    assert!(
        light_vs_heavy < 0.6 && rail_vs_heavy > 1.2,
        "Expected Light vs Heavy ({light_vs_heavy}) < 0.6 and HeavyRailgun vs Heavy ({rail_vs_heavy}) > 1.2"
    );

    // 3. Veterancy-scaled Target Leading (Rank 3 leads moving target much further ahead than Rank 0!)
    let mut world = SimWorld::new(96, 96, 1202);
    world.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world.set_bot(FactionId::ENEMY, None);
    let rookie = world.units.spawn(mbt_id, &registry, FactionId::PLAYER, Vec2::new(600.0, 600.0), 0.0);
    let veteran = world.units.spawn(mbt_id, &registry, FactionId::PLAYER, Vec2::new(600.0, 900.0), 0.0);
    world.units.rank[rookie.index as usize] = 0;
    world.units.rank[veteran.index as usize] = 3;
    // Fast laterally moving targets (north-to-south at full buggy speed in +Y)
    let tgt_r = world.units.spawn(buggy_id, &registry, FactionId::ENEMY, Vec2::new(780.0, 600.0), std::f32::consts::FRAC_PI_2);
    let tgt_v = world.units.spawn(buggy_id, &registry, FactionId::ENEMY, Vec2::new(780.0, 900.0), std::f32::consts::FRAC_PI_2);
    world.apply_commands(
        &[
            SimCommand::Move {
                faction: FactionId::ENEMY,
                units: vec![tgt_r],
                target: Vec2::new(780.0, 1800.0),
                attack_move: false,
            },
            SimCommand::Move {
                faction: FactionId::ENEMY,
                units: vec![tgt_v],
                target: Vec2::new(780.0, 2100.0),
                attack_move: false,
            },
        ],
        &registry,
    );
    world.units.vel[tgt_r.index as usize] = Vec2::new(0.0, 120.0);
    world.units.vel[tgt_v.index as usize] = Vec2::new(0.0, 120.0);
    // Pre-slew turrets to 0.15 rad so both can reach their exact desired lead angle within 1 tick
    world.units.turret_angle[rookie.index as usize] = 0.15;
    world.units.turret_angle[veteran.index as usize] = 0.15;
    world.step(&registry, 1.0 / 30.0);
    let mut rookie_vy = None;
    let mut veteran_vy = None;
    for p in &world.projectiles {
        if p.source_unit == rookie {
            rookie_vy = Some(p.vel.y);
        } else if p.source_unit == veteran {
            veteran_vy = Some(p.vel.y);
        }
    }
    let r_vy = rookie_vy.expect("Rookie tank should have fired");
    let v_vy = veteran_vy.expect("Veteran Rank-3 tank should have fired");
    assert!(
        v_vy > r_vy * 3.0 && r_vy > 10.0,
        "Rank 3 veteran must lead moving target far more accurately than Rank 0 rookie (r_vy={r_vy:.2}, v_vy={v_vy:.2})"
    );

    // 4. Heavy Railgun Multi-Target Piercing: 1 slug pierces TWO lined-up enemy tanks!
    let mut world_p = SimWorld::new(96, 96, 1203);
    world_p.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world_p.set_bot(FactionId::ENEMY, None);
    let t1 = world_p.units.spawn(mbt_id, &registry, FactionId::ENEMY, Vec2::new(1050.0, 1000.0), 0.0);
    let t2 = world_p.units.spawn(mbt_id, &registry, FactionId::ENEMY, Vec2::new(1110.0, 1000.0), 0.0);
    let hp1_pre = world_p.units.hp[t1.index as usize];
    let hp2_pre = world_p.units.hp[t2.index as usize];
    world_p.projectiles.push(ironfront_sim::Projectile {
        alive: true,
        faction: FactionId::PLAYER,
        source_unit: ironfront_core::UnitId::INVALID,
        source_def: railgun_id,
        weapon_idx: 0,
        pos: Vec2::new(1000.0, 1000.0),
        prev_pos: Vec2::new(1000.0, 1000.0),
        vel: Vec2::new(1150.0, 0.0),
        target_pos: Vec2::new(1200.0, 1000.0),
        target_unit: t1,
        speed: 1150.0,
        max_speed: 1150.0,
        accel: 0.0,
        turn_rate: 7.5,
        damage: 140.0,
        armor_pen: 40.0,
        shield_pierce: 0.45,
        splash_radius: 0.0,
        kind: ironfront_data::ProjectileKind::Railgun,
        category: ironfront_data::AmmoCategory::HeavyRailgun,
        trail_style: ironfront_data::TrailStyle::RailgunIon,
        impact_style: ironfront_data::ImpactStyle::RailgunArc,
        pierce_remaining: 2,
        last_pierced_unit: ironfront_core::UnitId::INVALID,
        visual_size: [24.0, 3.4],
        interceptable: false,
        can_hit_air: false,
        can_hit_submerged: false,
        ballistic_arc: 0.0,
        total_flight_time: 0.5,
        elapsed_flight: 0.0,
        height: 0.0,
        start_z: 10.0,
        target_z: 10.0,
        life: 0.5,
    });
    for _ in 0..8 {
        world_p.step(&registry, 1.0 / 30.0);
    }
    assert!(
        world_p.units.hp[t1.index as usize] < hp1_pre
            && world_p.units.hp[t2.index as usize] < hp2_pre,
        "Single piercing railgun slug must damage BOTH lined-up tanks! (hp1: {}->{}, hp2: {}->{})",
        hp1_pre,
        world_p.units.hp[t1.index as usize],
        hp2_pre,
        world_p.units.hp[t2.index as usize]
    );

    // 5. Cold-launch Missile Acceleration: SAM missile starts slow (~135) and accelerates smoothly!
    let mut world_m = SimWorld::new(96, 96, 1204);
    world_m.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world_m.set_bot(FactionId::ENEMY, None);
    let sam = world_m.units.spawn(sam_id, &registry, FactionId::PLAYER, Vec2::new(800.0, 800.0), 0.0);
    let jet = world_m.units.spawn(interceptor_id, &registry, FactionId::ENEMY, Vec2::new(1080.0, 800.0), 0.0);
    world_m.units.altitude[jet.index as usize] = 45.0; // Airborne jet!
    world_m.units.turret_angle[sam.index as usize] = 0.0;
    world_m.step(&registry, 1.0 / 30.0);
    let initial_speed = world_m
        .projectiles
        .iter()
        .find(|p| p.source_unit == sam)
        .expect("SAM turret should fire missile")
        .speed;
    for _ in 0..10 {
        world_m.step(&registry, 1.0 / 30.0);
    }
    let boosted_speed = world_m
        .projectiles
        .iter()
        .find(|p| p.source_unit == sam)
        .map(|p| p.speed)
        .unwrap_or(0.0);
    assert!(
        initial_speed < 200.0 && boosted_speed > initial_speed + 100.0,
        "SAM missile must cold-launch slow ({initial_speed:.1}) and accelerate mid-flight ({boosted_speed:.1})"
    );
}

#[test]
fn verify_v1_3_map_elevation_ramps_fog_and_line_of_fire() {
    use ironfront_core::{MapPreset, MovementDomain, TerrainType};
    use ironfront_data::AmmoCategory;
    use ironfront_sim::{GameMap, TILE_SIZE};

    // 1. Verify ALL official maps (at full 160x160 resolution!) obey strict zero-tier-leak topology,
    //    ZERO enclosed donut pits, ZERO unreachable isolated highland islands, AND 3-tier maps produce Tier 1/2/3 + Ramps!
    for &preset in &MapPreset::ALL {
        let map = GameMap::generate(160, 160, 2026_1300, preset);
        assert_eq!(map.tier.len(), map.width * map.height);
        let mut has_tier2 = false;
        let mut has_tier3 = false;
        let mut ramp_count = 0usize;
        for y in 0..map.height {
            for x in 0..map.width {
                let t = map.terrain_at_tile(x, y);
                let tr = map.tier_at_tile(x, y);
                if t.is_highland() && tr == 2 {
                    has_tier2 = true;
                }
                if t.is_highland() && tr == 3 {
                    has_tier3 = true;
                }
                if t == TerrainType::Ramp {
                    ramp_count += 1;
                }
                if t.is_highland() {
                    for (dx, dy) in [(1i32, 0), (-1, 0), (0, 1), (0, -1)] {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx >= 0 && ny >= 0 && nx < map.width as i32 && ny < map.height as i32 {
                            let nt = map.terrain_at_tile(nx as usize, ny as usize);
                            let ntr = map.tier_at_tile(nx as usize, ny as usize);
                            if !nt.is_cliff() && !nt.is_ramp() {
                                assert!(
                                    ntr >= tr,
                                    "Preset {:?}: tile ({x},{y}) tier {tr} leaks directly to ({nx},{ny}) tier {ntr} without Cliff/Ramp!",
                                    preset
                                );
                            }
                        }
                    }
                }
            }
        }
        // Real BFS connectivity check: EVERY highland plateau tile MUST be reachable via Ramps (ZERO isolated cliff islands!)
        let mut reached = vec![false; map.width * map.height];
        let mut q = std::collections::VecDeque::new();
        for &sp in &map.spawn_points {
            let (sx, sy) = map.world_to_tile(sp);
            let idx = sy * map.width + sx;
            if !reached[idx] {
                reached[idx] = true;
                q.push_back((sx, sy));
            }
        }
        while let Some((x, y)) = q.pop_front() {
            for (dx, dy) in [(1i32, 0), (-1, 0), (0, 1), (0, -1)] {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx < 0 || ny < 0 || nx >= map.width as i32 || ny >= map.height as i32 {
                    continue;
                }
                let ux = nx as usize;
                let uy = ny as usize;
                let nidx = uy * map.width + ux;
                if !reached[nidx] && map.can_step_between(MovementDomain::Amphibious, (x, y), (ux, uy)) {
                    reached[nidx] = true;
                    q.push_back((ux, uy));
                }
            }
        }
        let mut unreachable_highland = 0usize;
        for y in 0..map.height {
            for x in 0..map.width {
                let idx = y * map.width + x;
                if map.terrain_at_tile(x, y).is_highland() && !reached[idx] {
                    unreachable_highland += 1;
                }
            }
        }
        assert_eq!(
            unreachable_highland, 0,
            "Preset {:?}: found {unreachable_highland} unreachable highland tiles (rampless isolated plateau)!",
            preset
        );
        if matches!(
            preset,
            MapPreset::HighlandValleys | MapPreset::FrozenFrontier | MapPreset::UrbanCitadel
        ) {
            assert!(
                has_tier2 && has_tier3 && ramp_count >= 3,
                "3-tier map {:?} must contain Tier-2, Tier-3 peaks, and carved Ramps! (t2={has_tier2}, t3={has_tier3}, ramps={ramp_count})",
                preset
            );
        }
    }

    // 2. Construct a deterministic synthetic test battlefield with a Tier-2 plateau & cliff wall between two valleys
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("load assets");
    let mut world = SimWorld::new(80, 80, 1301);
    world.map.tiles.fill(TerrainType::Grass);
    world.map.tier.fill(1);
    // Stamp a Tier-2 plateau ridge at x in 36..=44, y in 20..=60 (border x=36 & x=44 are Cliff, interior is HighlandGrass)
    for y in 20..=60 {
        for x in 36..=44 {
            let idx = y * world.map.width + x;
            world.map.tier[idx] = 2;
            if x == 36 || x == 44 || y == 20 || y == 60 {
                world.map.tiles[idx] = TerrainType::Cliff;
            } else {
                world.map.tiles[idx] = TerrainType::HighlandGrass;
            }
        }
    }
    // Carve a 3-tile wide ramp on the west edge at x=36, y=39..=41
    for y in 39..=41 {
        let idx = y * world.map.width + 36;
        world.map.tiles[idx] = TerrainType::Ramp;
        world.map.tier[idx] = 2;
    }

    // 3. Tier-safe movement & level building placement checks
    assert!(
        !world.map.can_step_between(MovementDomain::Land, (35, 30), (36, 30)),
        "Land unit must not walk onto Cliff"
    );
    assert!(
        world.map.can_step_between(MovementDomain::Land, (35, 40), (36, 40))
            && world.map.can_step_between(MovementDomain::Land, (36, 40), (37, 40)),
        "Land unit must smoothly climb Tier 1 -> Ramp -> Tier 2!"
    );
    let edge_center = Vec2::new(36.0 * TILE_SIZE, 40.0 * TILE_SIZE);
    assert!(
        !world.map.is_footprint_valid_and_level(edge_center, MovementDomain::Building, [2, 2]),
        "Building footprint straddling Tier 1 / Ramp / Tier 2 must be rejected!"
    );

    // 4. 3D Cliff Line-of-Fire classification (Direct vs Artillery vs Missile vs Air vs Torpedo)
    let west_valley = world.map.tile_to_world_center(32, 30);
    let east_valley = world.map.tile_to_world_center(48, 30);
    let plateau_edge = world.map.tile_to_world_center(37, 30);

    assert!(
        !world.map.has_line_of_fire(west_valley, false, east_valley, false, AmmoCategory::Medium, 0.0),
        "Direct-fire tank shell MUST be blocked by intervening Tier-2 highland ridge!"
    );
    assert!(
        !world.map.has_line_of_fire(west_valley, false, east_valley, false, AmmoCategory::HeavyRailgun, 0.0),
        "Flat-trajectory railgun MUST be blocked by intervening Tier-2 highland ridge!"
    );
    assert!(
        world.map.has_line_of_fire(west_valley, false, east_valley, false, AmmoCategory::Artillery, 38.0),
        "High-arc Artillery MUST lob cleanly over Tier-2 highland ridge!"
    );
    assert!(
        world.map.has_line_of_fire(west_valley, false, east_valley, false, AmmoCategory::Missile, 0.0),
        "Guided Missiles MUST climb cleanly over Tier-2 highland ridge!"
    );
    assert!(
        world.map.has_line_of_fire(west_valley, true, east_valley, false, AmmoCategory::Light, 0.0),
        "Airborne units MUST shoot freely over cliffs!"
    );
    assert!(
        world.map.has_line_of_fire(plateau_edge, false, west_valley, false, AmmoCategory::Medium, 0.0),
        "Highland defender shooting downhill into valley MUST have clear Line of Fire!"
    );
    assert!(
        !world.map.has_line_of_fire(west_valley, false, east_valley, false, AmmoCategory::Torpedo, 0.0),
        "Torpedoes MUST be blocked by dry land!"
    );
    assert!(
        world.map.check_projectile_terrain_hit(
            world.map.tile_to_world_center(35, 30),
            world.map.tile_to_world_center(36, 30),
            10.0,
            AmmoCategory::Medium,
            0.0,
        ).is_some(),
        "Mid-flight direct-fire shell slamming into cliff wall must register terrain hit!"
    );

    // 5. Highland Fog-of-War dominance: Tier-1 unit below cliff cannot see deep into Tier-2 plateau,
    //    while Tier-2 observer sees Tier-1 valley AND airborne jet sees Tier-2 plateau!
    let mbt_id = registry.find_id("main_battle_tank").unwrap();
    let jet_id = registry.find_id("interceptor").unwrap();
    world.set_bot(FactionId::ENEMY, None);
    let low_scout = world.units.spawn(mbt_id, &registry, FactionId::PLAYER, world.map.tile_to_world_center(34, 30), 0.0);
    world.step(&registry, 1.0 / 30.0);
    let deep_highland = world.map.tile_to_world_center(40, 30);
    assert!(
        !world.fog.is_visible(FactionId::PLAYER, deep_highland),
        "Tier-1 ground unit below cliff must NOT have X-ray vision deep into Tier-2 plateau!"
    );
    // Spawn airborne interceptor over the ridge -> reveals Tier-2 plateau on next fog refresh tick!
    let jet = world.units.spawn(jet_id, &registry, FactionId::PLAYER, world.map.tile_to_world_center(35, 30), 0.0);
    world.units.altitude[jet.index as usize] = 45.0;
    let _ = low_scout;
    for _ in 0..3 {
        world.step(&registry, 1.0 / 30.0);
    }
    assert!(
        world.fog.is_visible(FactionId::PLAYER, deep_highland),
        "Airborne scout MUST reveal elevated Tier-2 highland interior!"
    );
}
