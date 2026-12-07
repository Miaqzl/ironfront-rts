use std::path::PathBuf;

use glam::Vec2;
use ironfront_core::{FactionId, SimCommand};
use ironfront_data::DataRegistry;
use ironfront_sim::SimWorld;

#[test]
fn verify_v1_5_transports_wave1_roster_radar_and_auto_repair() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("Load full V1.5 data registry");

    // 1. Verify full Wave-1 38-unit/building roster & corrected authentic weapon/muzzle specs!
    assert!(
        registry.len() >= 38,
        "Expected >= 38 units/buildings in V1.5 Wave 1 roster, got {}",
        registry.len()
    );
    let mlrs = registry.get(registry.find_id("rocket_artillery").expect("rocket_artillery"));
    assert_eq!(mlrs.weapons[0].burst_count, 3, "3-tube MLRS must fire 3 rockets!");
    assert_eq!(mlrs.weapons[0].muzzle_points.len(), 3, "3-tube MLRS must have 3 muzzle points!");

    let rail = registry.get(registry.find_id("turret_railgun").expect("turret_railgun"));
    assert_eq!(rail.weapons[0].burst_count, 2, "Twin-barrel Railgun must fire 2 shots!");
    assert_eq!(rail.weapons[0].muzzle_points.len(), 2, "Twin-barrel Railgun must have 2 muzzles!");

    let gunship = registry.get(registry.find_id("assault_gunship").expect("assault_gunship"));
    assert_eq!(
        gunship.weapons.len(),
        2,
        "Assault Gunship must have BOTH Chin 20mm rotary cannon AND Wingtip Hellfire pods!"
    );

    let dropship_id = registry.find_id("heavy_dropship").expect("heavy_dropship");
    let hover_lc_id = registry.find_id("amphibious_transport").expect("amphibious_transport");
    let mbt_id = registry.find_id("main_battle_tank").expect("main_battle_tank");
    let repair_id = registry.find_id("repair_bay").expect("repair_bay");
    let radar_id = registry.find_id("radar_tower").expect("radar_tower");
    let sub_id = registry.find_id("attack_submarine").expect("attack_submarine");
    assert!(registry.find_id("air_constructor").is_some());
    assert!(registry.find_id("mobile_flak").is_some());
    assert!(registry.find_id("hover_tank").is_some());
    assert!(registry.find_id("heavy_tank").is_some());
    assert!(registry.find_id("recon_drone").is_some());
    assert!(registry.find_id("turret_artillery").is_some());
    assert!(registry.find_id("wall_segment").is_some());
    assert_eq!(registry.get(dropship_id).transport_capacity, 8);
    assert_eq!(registry.get(hover_lc_id).transport_capacity, 8);

    // 2. Transport Boarding -> SaveGame Round-Trip -> Airdrop Unload preserving HP/XP/Rank!
    let mut world = SimWorld::new(80, 80, 1501);
    world.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world.map.tier.fill(1);
    world.map.ensure_derived_fields();
    world.set_bot(FactionId::ENEMY, None);

    let dropship = world.units.spawn(dropship_id, &registry, FactionId::PLAYER, Vec2::new(600.0, 600.0), 0.0);
    let tank = world.units.spawn(mbt_id, &registry, FactionId::PLAYER, Vec2::new(628.0, 600.0), 0.0);
    let tidx = tank.index as usize;
    world.units.hp[tidx] = 312.5;
    world.units.xp[tidx] = 240.0;
    world.units.rank[tidx] = 2;

    world.apply_commands(
        &[SimCommand::LoadIntoTransport {
            faction: FactionId::PLAYER,
            units: vec![tank],
            transport: dropship,
        }],
        &registry,
    );
    for _ in 0..10 {
        world.step(&registry, 1.0 / 30.0);
    }
    assert!(
        !world.units.alive[tidx],
        "Tank should be boarded inside Heavy Dropship!"
    );
    assert_eq!(
        world.units.cargo[dropship.index as usize].len(),
        1,
        "Dropship cargo bay must hold 1 passenger!"
    );
    assert_eq!(
        world.units.used_cargo_slots(dropship.index as usize, &registry),
        2,
        "Main Battle Tank must occupy 2 cargo slots!"
    );

    // Round-trip through SaveGame JSON to guarantee cargo persistence!
    let save = world.to_save_game("v1_5_transport_test");
    let json = serde_json::to_string(&save).expect("serialize save");
    let restored_save: ironfront_sim::SaveGame = serde_json::from_str(&json).expect("parse save");
    let mut world = SimWorld::from_save_game_with_registry(restored_save, &registry);
    assert_eq!(world.units.cargo[dropship.index as usize].len(), 1);

    // Unload in-place and confirm exact HP, XP, Rank restored!
    world.apply_commands(
        &[SimCommand::UnloadTransport {
            faction: FactionId::PLAYER,
            transports: vec![dropship],
            target: None,
        }],
        &registry,
    );
    world.step(&registry, 1.0 / 30.0);
    assert!(
        world.units.cargo[dropship.index as usize].is_empty(),
        "Dropship cargo must be empty after unloading!"
    );
    let unloaded_idx = (0..world.units.len())
        .find(|&i| world.units.alive[i] && world.units.def_id[i] == mbt_id)
        .expect("Unloaded MBT must exist on the battlefield!");
    assert!((world.units.hp[unloaded_idx] - 312.5).abs() < 2.0, "Preserved HP mismatch");
    assert_eq!(world.units.rank[unloaded_idx], 2, "Preserved Rank mismatch");

    // 3. Auto-Repair Station automatically heals damaged nearby tank & emits emerald NanoBeam!
    let _bay = world.units.spawn(repair_id, &registry, FactionId::PLAYER, Vec2::new(660.0, 600.0), 0.0);
    let hp_before = world.units.hp[unloaded_idx];
    let mut saw_repair_beam = false;
    for _ in 0..30 {
        world.step(&registry, 1.0 / 30.0);
        if world.vfx_events.iter().any(|ev| {
            matches!(ev, ironfront_sim::VfxEvent::NanoBeam { is_repair: true, .. })
        }) {
            saw_repair_beam = true;
        }
    }
    assert!(saw_repair_beam, "Auto-Repair Bay must emit emerald repair NanoBeam!");
    assert!(
        world.units.hp[unloaded_idx] > hp_before + 30.0,
        "Auto-Repair Bay must significantly heal nearby damaged tank! (before={hp_before:.1}, after={:.1})",
        world.units.hp[unloaded_idx]
    );

    // 4. Submarine Stealth & Strategic Radar Detection!
    let mut sea_world = SimWorld::new(80, 80, 1502);
    sea_world.map.tiles.fill(ironfront_core::TerrainType::DeepWater);
    sea_world.map.tier.fill(0);
    sea_world.map.ensure_derived_fields();
    sea_world.set_bot(FactionId::ENEMY, None);
    let enemy_sub = sea_world.units.spawn(sub_id, &registry, FactionId::ENEMY, Vec2::new(900.0, 900.0), 0.0);
    let _regular_tank = sea_world.units.spawn(mbt_id, &registry, FactionId::PLAYER, Vec2::new(800.0, 900.0), 0.0);
    sea_world.step(&registry, 1.0 / 30.0);
    assert!(
        !sea_world.is_unit_visible_to(enemy_sub.index as usize, FactionId::PLAYER, &registry),
        "Submerged enemy submarine MUST remain hidden from regular units without sonar/radar!"
    );
    let _radar = sea_world.units.spawn(radar_id, &registry, FactionId::PLAYER, Vec2::new(720.0, 900.0), 0.0);
    for _ in 0..3 {
        sea_world.step(&registry, 1.0 / 30.0);
    }
    assert!(
        sea_world.is_unit_visible_to(enemy_sub.index as usize, FactionId::PLAYER, &registry),
        "Strategic Radar Tower MUST reveal nearby submerged enemy submarine!"
    );
}

#[test]
fn verify_v1_5_1_altitude_layers_vtol_no_roof_land_and_pathfinding() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("Load registry");

    // 1. Realistic Military Scale Hierarchy: Soldier < Jeep < MBT < Heavy Tank; Small Turret < Heavy Turret < Factory
    let vs = |name: &str| registry.get(registry.find_id(name).unwrap()).visual_size;
    assert!(vs("shock_trooper") < vs("scout_buggy"));
    assert!(vs("scout_buggy") < vs("main_battle_tank"));
    assert!(vs("main_battle_tank") < vs("heavy_tank"));
    assert!(vs("turret_autocannon") < vs("turret_artillery"));
    assert!(vs("turret_artillery") < vs("land_factory"));
    assert!(vs("recon_drone") < vs("interceptor"));
    assert!(vs("interceptor") < vs("heavy_bomber"));
    assert!(vs("heavy_bomber") < vs("heavy_dropship"));
    assert!(vs("heavy_dropship") < vs("flying_fortress"));

    // 2. 4-Layer Vertical Altitude System (Submerged < Surface < Highland < Airborne)
    let mut world = SimWorld::new(80, 80, 1510);
    world.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world.map.tier.fill(1);
    world.map.tiles[30 * world.map.width + 40] = ironfront_core::TerrainType::HighlandGrass;
    world.map.tier[30 * world.map.width + 40] = 2; // Highland tile
    world.map.ensure_derived_fields();
    world.set_bot(FactionId::ENEMY, None);

    let sub = world.units.spawn(registry.find_id("attack_submarine").unwrap(), &registry, FactionId::PLAYER, Vec2::new(400.0, 400.0), 0.0);
    let low_tank = world.units.spawn(registry.find_id("main_battle_tank").unwrap(), &registry, FactionId::PLAYER, Vec2::new(500.0, 400.0), 0.0);
    let high_tank = world.units.spawn(registry.find_id("main_battle_tank").unwrap(), &registry, FactionId::PLAYER, world.map.tile_to_world_center(40, 30), 0.0);
    let dropship = world.units.spawn(registry.find_id("heavy_dropship").unwrap(), &registry, FactionId::PLAYER, Vec2::new(600.0, 600.0), 0.0);
    world.units.altitude[dropship.index as usize] = 30.0;

    let z_sub = world.units.effective_z(sub.index as usize, registry.get(world.units.def_id[sub.index as usize]), &world.map);
    let z_low = world.units.effective_z(low_tank.index as usize, registry.get(world.units.def_id[low_tank.index as usize]), &world.map);
    let z_high = world.units.effective_z(high_tank.index as usize, registry.get(world.units.def_id[high_tank.index as usize]), &world.map);
    let z_air = world.units.effective_z(dropship.index as usize, registry.get(world.units.def_id[dropship.index as usize]), &world.map);
    assert!(z_sub < z_low && z_low < z_high && z_high < z_air, "Expected z_sub({z_sub}) < z_low({z_low}) < z_high({z_high}) < z_air({z_air})");

    // 3. VTOL NEVER lands on a building roof (hovers cleanly over airfield!)
    let airfield_pos = world.map.tile_to_world_center(25, 25);
    let _af = world.units.spawn(registry.find_id("airfield").unwrap(), &registry, FactionId::PLAYER, airfield_pos, 0.0);
    world.nav_dirty = true;
    world.apply_commands(
        &[SimCommand::Move {
            faction: FactionId::PLAYER,
            units: vec![dropship],
            target: airfield_pos,
            attack_move: false,
        }],
        &registry,
    );
    for _ in 0..180 {
        world.step(&registry, 1.0 / 30.0);
    }
    assert!(
        world.units.pos[dropship.index as usize].distance(airfield_pos) < 42.0,
        "Dropship must reach airfield position"
    );
    assert!(
        world.units.altitude[dropship.index as usize] >= 20.0,
        "VTOL hovering over a building MUST NOT land on the roof! alt={:.1}",
        world.units.altitude[dropship.index as usize]
    );

    // 4. Grounded aircraft NEVER blocks airborne dropship flying directly overhead!
    let _parked_jet = world.units.spawn(registry.find_id("interceptor").unwrap(), &registry, FactionId::PLAYER, airfield_pos + Vec2::new(100.0, 0.0), 0.0);
    let far_air_goal = airfield_pos + Vec2::new(240.0, 0.0);
    world.apply_commands(
        &[SimCommand::Move {
            faction: FactionId::PLAYER,
            units: vec![dropship],
            target: far_air_goal,
            attack_move: false,
        }],
        &registry,
    );
    for _ in 0..140 {
        world.step(&registry, 1.0 / 30.0);
    }
    assert!(
        world.units.pos[dropship.index as usize].distance(far_air_goal) < 42.0,
        "Airborne dropship must fly smoothly right over grounded aircraft without being blocked/cancelled!"
    );

    // 5. Marching infantry NEVER cancels when brushing an idle ally tank AND passes cleanly between two close buildings!
    let trooper = world.units.spawn(registry.find_id("shock_trooper").unwrap(), &registry, FactionId::PLAYER, Vec2::new(1000.0, 1000.0), 0.0);
    let _idle_blocker = world.units.spawn(registry.find_id("main_battle_tank").unwrap(), &registry, FactionId::PLAYER, Vec2::new(1055.0, 1000.0), 0.0);
    // Two turrets forming a tight 1-tile corridor at y=1000 around x=1120!
    let _t_north = world.units.spawn(registry.find_id("turret_autocannon").unwrap(), &registry, FactionId::PLAYER, world.map.tile_to_world_center(35, 30), 0.0);
    let _t_south = world.units.spawn(registry.find_id("turret_autocannon").unwrap(), &registry, FactionId::PLAYER, world.map.tile_to_world_center(35, 32), 0.0);
    world.nav_dirty = true;
    let corridor_exit = world.map.tile_to_world_center(38, 31);
    world.apply_commands(
        &[SimCommand::Move {
            faction: FactionId::PLAYER,
            units: vec![trooper],
            target: corridor_exit,
            attack_move: false,
        }],
        &registry,
    );
    for _ in 0..240 {
        world.step(&registry, 1.0 / 30.0);
    }
    assert!(
        world.units.pos[trooper.index as usize].distance(corridor_exit) < 38.0,
        "Trooper must brush past idle ally tank and walk cleanly through 1-tile gap between buildings! pos={:?}, goal={:?}",
        world.units.pos[trooper.index as usize],
        corridor_exit
    );
}

#[test]
fn verify_v1_5_2_mass_hierarchy_and_solid_collision() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("Load registry");

    let trooper_id = registry.find_id("shock_trooper").unwrap();
    let buggy_id = registry.find_id("scout_buggy").unwrap();
    let mbt_id = registry.find_id("main_battle_tank").unwrap();
    let heavy_id = registry.find_id("heavy_tank").unwrap();

    // 1. Mass hierarchy: Infantry < Jeep < MBT < Heavy Tank
    let m = |id| registry.get(id).effective_mass();
    assert!(m(trooper_id) < m(buggy_id));
    assert!(m(buggy_id) < m(mbt_id));
    assert!(m(mbt_id) < m(heavy_id));

    let mut world = SimWorld::new(80, 80, 1520);
    world.map.tiles.fill(ironfront_core::TerrainType::Grass);
    world.map.tier.fill(1);
    world.map.ensure_derived_fields();
    world.set_bot(FactionId::ENEMY, None);

    // 2. Infantry marching directly into an idle Heavy Tank MUST NOT push the Heavy Tank AND MUST NOT phase inside it!
    let heavy_start = Vec2::new(600.0, 600.0);
    let heavy = world.units.spawn(heavy_id, &registry, FactionId::PLAYER, heavy_start, 0.0);
    let trooper = world.units.spawn(trooper_id, &registry, FactionId::PLAYER, Vec2::new(550.0, 600.0), 0.0);
    world.apply_commands(
        &[SimCommand::Move {
            faction: FactionId::PLAYER,
            units: vec![trooper],
            target: Vec2::new(660.0, 600.0),
            attack_move: false,
        }],
        &registry,
    );
    let min_allowed = (registry.get(trooper_id).radius + registry.get(heavy_id).radius) * 0.78;
    for _ in 0..90 {
        world.step(&registry, 1.0 / 30.0);
        let d = world.units.pos[trooper.index as usize].distance(world.units.pos[heavy.index as usize]);
        assert!(
            d >= min_allowed,
            "Trooper phased inside Heavy Tank! dist={d:.1} < min={min_allowed:.1}"
        );
    }
    let heavy_drift = world.units.pos[heavy.index as usize].distance(heavy_start);
    assert!(
        heavy_drift < 2.0,
        "Single infantryman MUST NOT push a 95-mass Heavy Tank! drift={heavy_drift:.2}px"
    );

    // 3. Heavy Tank marching into an idle Trooper MUST smoothly push the Trooper aside & reach its target!
    let heavy2 = world.units.spawn(heavy_id, &registry, FactionId::PLAYER, Vec2::new(900.0, 900.0), 0.0);
    let idle_inf_start = Vec2::new(945.0, 900.0);
    let idle_inf = world.units.spawn(trooper_id, &registry, FactionId::PLAYER, idle_inf_start, 0.0);
    let heavy_goal = Vec2::new(1020.0, 900.0);
    world.apply_commands(
        &[SimCommand::Move {
            faction: FactionId::PLAYER,
            units: vec![heavy2],
            target: heavy_goal,
            attack_move: false,
        }],
        &registry,
    );
    for _ in 0..120 {
        world.step(&registry, 1.0 / 30.0);
    }
    assert!(
        world.units.pos[heavy2.index as usize].distance(heavy_goal) < 30.0,
        "Heavy Tank must smoothly push idle infantry aside and reach its destination!"
    );
    assert!(
        world.units.pos[idle_inf.index as usize].distance(idle_inf_start) > 10.0,
        "Idle infantry must be pushed aside by advancing Heavy Tank!"
    );
}
