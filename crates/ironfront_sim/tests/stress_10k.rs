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

#[test]
fn verify_v1_full_mod_sandbox_and_rhai_scripting() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let demo_mod_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../mods/tactical_command_demo");
    let raw_manifest = std::fs::read_to_string(demo_mod_dir.join("mod.toml")).expect("read demo mod.toml");
    let manifest: ironfront_data::ModManifest = toml::from_str(&raw_manifest).expect("parse mod.toml");

    // 1. Layered overlay load: base assets + partial Mod patches!
    let registry = DataRegistry::load_with_mod_roots(&assets_dir, &[(manifest, demo_mod_dir)])
        .expect("load layered mod registry");

    // Verify partial rules.toml merge preserved untouched fields while overriding patched fields
    assert!((registry.rules.economy.sell_refund_ratio - 0.80).abs() < 0.001);
    assert!((registry.rules.veterancy.xp_per_kill_cost_ratio - 0.35).abs() < 0.001);
    assert!((registry.rules.combat.armor_mitigation_factor - 8.0).abs() < 0.001);

    // Verify custom resources (`credits`, `power`, `command_pts`), declarative UI panel & Rhai script loaded
    assert!(registry.resource_index("credits").is_some());
    assert!(registry.resource_index("power").is_some());
    let cp_slot = registry.resource_index("command_pts").expect("command_pts resource");
    assert!(registry.ui_panels.iter().any(|p| p.id == "tactical_support"));
    assert!(!registry.scripts.is_empty());

    // Verify partial unit patch preserved MBT stats while appending `tank_overdrive` ability
    let mbt_id = registry.find_id("main_battle_tank").expect("main_battle_tank");
    let mbt_def = registry.get(mbt_id);
    assert!(mbt_def.max_hp >= 500.0 && !mbt_def.weapons.is_empty());
    assert!(mbt_def.abilities.iter().any(|a| a.id == "tank_overdrive"));

    // 2. Boot SimWorld with Mod runtime & run tick 1 -> `on_match_start` Rhai hook must execute!
    let mut world = SimWorld::new(100, 100, 123);
    world.setup_default_skirmish(&registry);
    assert!((world.resource_amount(FactionId::PLAYER, cp_slot) - 2.0).abs() < 0.01);
    world.step(&registry, 1.0 / 30.0);
    assert!(
        world
            .mod_ui
            .get_text("tactical_support", "supply_status", "")
            .contains("卫星在线"),
        "Expected Rhai on_match_start() to update declarative Mod UI text"
    );

    // 3. Test Active Ability (`tank_overdrive` buff + $60 spend + cooldown!)
    let tank = world.units.spawn(
        mbt_id,
        &registry,
        FactionId::PLAYER,
        world.map.spawn_points[0] + Vec2::new(64.0, 0.0),
        0.0,
    );
    let credits_pre_ab = world.credits(FactionId::PLAYER);
    world.apply_commands(
        &[SimCommand::CastAbility {
            faction: FactionId::PLAYER,
            units: vec![tank],
            ability_id: "tank_overdrive".to_string(),
            target_pos: None,
        }],
        &registry,
    );
    let tidx = tank.index as usize;
    assert!((world.credits(FactionId::PLAYER) - (credits_pre_ab - 60.0)).abs() < 0.05);
    assert!((world.units.buff_speed_mult[tidx] - 1.45).abs() < 0.01);
    assert!(world.units.ability_cd[tidx] > 10.0);

    // 4. Test Mod Custom UI Button (`call_tank_drop` -> spawns 2 tanks & spends $650 + 1 CP!)
    let mbts_before = (0..world.units.len())
        .filter(|&i| world.units.alive[i] && world.units.def_id[i] == mbt_id && world.units.faction[i] == FactionId::PLAYER)
        .count();
    world.apply_commands(
        &[SimCommand::ModUiAction {
            faction: FactionId::PLAYER,
            panel_id: "tactical_support".to_string(),
            action_id: "call_tank_drop".to_string(),
            target_pos: None,
        }],
        &registry,
    );
    let mbts_after = (0..world.units.len())
        .filter(|&i| world.units.alive[i] && world.units.def_id[i] == mbt_id && world.units.faction[i] == FactionId::PLAYER)
        .count();
    assert_eq!(mbts_after, mbts_before + 2, "Rhai on_ui_action(call_tank_drop) must drop 2 MBTs");
    assert!((world.resource_amount(FactionId::PLAYER, cp_slot) - 1.0).abs() < 0.05);

    // 5. Test Point-Targeted Mod UI Airstrike (`call_airstrike` -> damages enemy + spawns explosions!)
    let enemy_pos = world.map.spawn_points[1];
    let enemy_tank = world.units.spawn(mbt_id, &registry, FactionId::ENEMY, enemy_pos, 0.0);
    let hp_before = world.units.hp[enemy_tank.index as usize];
    world.vfx_events.clear();
    world.apply_commands(
        &[SimCommand::ModUiAction {
            faction: FactionId::PLAYER,
            panel_id: "tactical_support".to_string(),
            action_id: "call_airstrike".to_string(),
            target_pos: Some(enemy_pos),
        }],
        &registry,
    );
    let exp_cnt = world
        .vfx_events
        .iter()
        .filter(|e| matches!(e, ironfront_sim::VfxEvent::Explosion { .. }))
        .count();
    assert!(
        exp_cnt >= 5,
        "Airstrike script should emit at least 5 pixel-art explosions (got {exp_cnt})"
    );
    assert!(
        !world.units.alive[enemy_tank.index as usize]
            || world.units.hp[enemy_tank.index as usize] < hp_before,
        "Airstrike script must damage or destroy enemy units in blast zone"
    );
}

#[test]
fn verify_match_report_pack_export_and_telemetry() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let registry = DataRegistry::load_from_dir(&assets_dir).expect("Load data registry");

    let mut world = SimWorld::new(100, 100, 777);
    world.setup_match_with_preset(
        &registry,
        &[(FactionId::PLAYER, 0), (FactionId::ENEMY, 1)],
        ironfront_core::StartingForcePreset::SkirmishForce,
        None,
    );
    world.set_bot(
        FactionId::PLAYER,
        Some(Box::new(ironfront_sim::BuiltinTacticalBot::new(
            ironfront_sim::BotProfile::AggressiveRush,
        ))),
    );
    world.set_bot(
        FactionId::ENEMY,
        Some(Box::new(ironfront_sim::BuiltinTacticalBot::new(
            ironfront_sim::BotProfile::BalancedCommander,
        ))),
    );

    for _ in 0..650 {
        world.step(&registry, 1.0 / 30.0);
    }

    let tmp_dir = std::env::temp_dir().join("ironfront_test_report_pack");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let pack = ironfront_sim::export_match_report_pack(
        &tmp_dir,
        &world,
        &registry,
        "bot_vs_bot_telemetry_test",
    )
    .expect("export_match_report_pack should succeed");

    // 1. Verify all expected files exist
    assert!(pack.replay_path.is_file(), "replay.ifrep.json missing");
    assert!(pack.summary_json_path.is_file(), "summary.json missing");
    assert!(pack.summary_md_path.is_file(), "summary.md missing");
    assert!(pack.html_report_path.is_file(), "report.html missing");
    assert_eq!(
        pack.bot_diag_paths.len(),
        2,
        "Expected private bot_diag_pN.json for both active bots"
    );

    // 2. Verify summary.json parses back cleanly with timeline + bot diagnostics + unit stats
    let raw_json = std::fs::read_to_string(&pack.summary_json_path).expect("read summary.json");
    let parsed: ironfront_sim::MatchReport =
        serde_json::from_str(&raw_json).expect("parse summary.json");
    assert_eq!(parsed.factions.len(), 2);
    assert!(
        parsed.timeline.len() >= 3,
        "Expected >=3 timeline snapshots over 650 ticks, got {}",
        parsed.timeline.len()
    );
    assert!(
        parsed.factions[0].bot_diagnostics.is_some()
            && parsed.factions[1].bot_diagnostics.is_some(),
        "Expected bot_diagnostics for both bots"
    );

    // 3. Verify Markdown & HTML visual report content
    let md = std::fs::read_to_string(&pack.summary_md_path).expect("read summary.md");
    assert!(md.contains("宏观战绩总览") && md.contains("Bot 运行诊断"));
    let html = std::fs::read_to_string(&pack.html_report_path).expect("read report.html");
    assert!(html.contains("<svg") && html.contains("存活兵力总价值"));

    // 4. Verify replay.ifrep.json loads back via Replay loader
    let rep = ironfront_sim::load_replay_file(&pack.replay_path).expect("load exported replay");
    assert_eq!(rep.total_ticks, 650);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn verify_mod_save_load_preserves_resources_ui_and_script_state() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let assets_dir = root.join("assets");
    let demo_mod = ironfront_data::discover_mods(&root.join("mods"))
        .into_iter()
        .find(|m| m.manifest.id == "tactical_command_demo")
        .expect("tactical_command_demo mod must exist");
    let registry = DataRegistry::load_with_mod_roots(
        &assets_dir,
        &[(demo_mod.manifest, demo_mod.root_dir)],
    )
    .expect("Load tactical_command_demo mod");
    let cp_slot = registry.resource_index("command_pts").expect("command_pts");

    let mut world = SimWorld::new(100, 100, 999);
    world.setup_default_skirmish(&registry);
    assert_eq!(world.init_config.active_mods, vec!["tactical_command_demo".to_string()]);

    // Run 35 ticks (>1.0s) so `on_match_start` + first `supply_tick` timer fire!
    for _ in 0..35 {
        world.step(&registry, 1.0 / 30.0);
    }
    let prog_before = world.mod_ui.get_progress("tactical_support", "charge_bar", 0.0);
    assert!(prog_before > 0.04, "Expected supply_tick timer to advance charge_bar");
    world.add_resource(FactionId::PLAYER, cp_slot, 3.0);
    let cp_before = world.resource_amount(FactionId::PLAYER, cp_slot);

    // Serialize -> Deserialize SaveGame JSON -> Restore with registry
    let save = world.to_save_game("mod_roundtrip");
    let json = serde_json::to_string(&save).expect("serialize mod SaveGame");
    let parsed: ironfront_sim::SaveGame = serde_json::from_str(&json).expect("deserialize mod SaveGame");
    let mut restored = SimWorld::from_save_game_with_registry(parsed, &registry);

    // Multi-resources, Mod UI, Rhai vars/timers & started flag MUST all survive intact!
    assert!((restored.resource_amount(FactionId::PLAYER, cp_slot) - cp_before).abs() < 0.01);
    assert!(
        restored
            .mod_ui
            .get_text("tactical_support", "supply_status", "")
            .contains("卫星在线"),
        "Mod UI label text must persist across Save/Load"
    );
    assert!(restored.script_engine.started, "Script `started` flag must persist");
    assert!(!restored.script_engine.timers.is_empty(), "Script timers must persist");

    // Step another 35 ticks: timer should CONTINUE advancing from saved progress (NOT reset via on_match_start!)
    for _ in 0..35 {
        restored.step(&registry, 1.0 / 30.0);
    }
    let prog_after = restored.mod_ui.get_progress("tactical_support", "charge_bar", 0.0);
    assert!(
        prog_after > prog_before + 0.03,
        "Restored Rhai timer must continue advancing from {prog_before} -> got {prog_after}"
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
