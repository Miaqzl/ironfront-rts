use std::path::Path;

use glam::Vec2;
use ironfront_audio::SfxKind;
use ironfront_core::{FactionId, SimCommand, UnitId, MAX_FACTIONS};
use ironfront_data::FrameRateMode;
use ironfront_render::VfxSystem;
use ironfront_sim::{
    load_replay_file, load_save_file, save_game_to_dir, save_replay_to_dir, MatchOutcome,
    ReplayPlayback, SimWorld,
};

use crate::hud::HudAction;
use crate::menu::{AppScreen, MenuAction, MenuSubPanel};

use super::session::{make_bot, open_path_in_os};
use super::IronfrontApp;

impl IronfrontApp {
    pub(super) fn handle_menu_actions(&mut self, menu_actions: Vec<MenuAction>) {
        for action in menu_actions {
            match action {
                MenuAction::OpenMatchRoom => {
                    self.screen = AppScreen::MatchRoom;
                    self.menu_state.preview_dirty = true;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::StartSkirmish {
                    map_cfg,
                    starting_credits,
                    economy_multiplier,
                    shared_ally_vision,
                    shared_ally_control,
                    starting_force,
                    fog_enabled,
                    slots,
                } => self.start_new_skirmish(
                    map_cfg,
                    starting_credits,
                    economy_multiplier,
                    shared_ally_vision,
                    shared_ally_control,
                    starting_force,
                    fog_enabled,
                    &slots,
                ),
                MenuAction::ContinueSpectating => {
                    // Security guard: ONLY unlock God View if player is actually defeated or match ended!
                    if self.world.match_outcome != MatchOutcome::Ongoing {
                        self.fog_perspective = None;
                    }
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::RestartMatch => {
                    let mut active_slots = Vec::new();
                    for i in 0..MAX_FACTIONS {
                        if self.menu_state.slots[i].active {
                            active_slots.push((
                                FactionId(i as u8),
                                self.menu_state.slots[i].team,
                                self.menu_state.slots[i].profile,
                                self.menu_state.slots[i].script_cmd.clone(),
                                self.menu_state.slots[i].script_cwd.clone(),
                            ));
                        }
                    }
                    if active_slots.len() >= 2 {
                        let map_cfg = self.menu_state.map_cfg.clone();
                        let credits = self.menu_state.skirmish_credits;
                        let econ = self.menu_state.economy_multiplier;
                        let sav = self.menu_state.shared_ally_vision;
                        let sac = self.menu_state.shared_ally_control;
                        let sf = self.menu_state.starting_force;
                        let fog = self.menu_state.match_fog_enabled;
                        self.start_new_skirmish(map_cfg, credits, econ, sav, sac, sf, fog, &active_slots);
                    }
                }
                MenuAction::SaveGame(name) => {
                    let sg = self.world.to_save_game(name);
                    match save_game_to_dir(Path::new("saves"), &sg) {
                        Ok(p) => {
                            self.menu_state.status_toast =
                                Some(format!("✅ 存档成功: {}", p.display()));
                            self.menu_state.refresh_saves_and_replays();
                        }
                        Err(e) => {
                            self.menu_state.status_toast = Some(format!("❌ 存档失败: {e}"));
                        }
                    }
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::LoadGame(path) => match load_save_file(&path) {
                    Ok(save) => {
                        let slot_bots = save.init.slot_bots.clone();
                        let human_fac = save.human_faction;
                        let saved_mods = save.init.active_mods.clone();
                        let active_factions = save.init.active_factions.clone();
                        self.world = SimWorld::from_save_game_with_registry(save, &self.registry);
                        for (fac, prof, cmd, cwd) in &slot_bots {
                            self.world
                                .set_bot(*fac, make_bot(*prof, cmd, cwd.as_deref()));
                        }
                        let cur_mods: Vec<String> =
                            self.registry.active_mods.iter().map(|m| m.id.clone()).collect();
                        if saved_mods != cur_mods {
                            self.menu_state.status_toast = Some(format!(
                                "⚠ 存档 Mod 不一致: 存档={:?}, 当前={:?}",
                                saved_mods, cur_mods
                            ));
                        }
                        self.replay_playback = None;
                        self.vfx = VfxSystem::new(24_000, 32_000);
                        self.selected.clear();
                        self.placing_building = None;
                        self.paused = false;
                        self.sim_speed = 1.0;
                        self.menu_state.pause_open = false;
                        self.menu_state.sub_panel = MenuSubPanel::None;
                        self.menu_state.match_end_dismissed = false;
                        self.menu_state.report_open = false;
                        self.menu_state.last_report_dir = None;
                        self.menu_state.last_report_html = None;
                        self.menu_state.auto_report_exported = false;
                        self.screen = AppScreen::InGame;
                        self.fog_perspective = human_fac;
                        self.camera.pos = if let Some(hf) = human_fac {
                            let sidx = active_factions
                                .iter()
                                .position(|(f, _)| *f == hf)
                                .unwrap_or(0)
                                .min(MAX_FACTIONS - 1);
                            self.world.map.spawn_points[sidx]
                        } else {
                            Vec2::new(
                                self.world.map.world_width() * 0.5,
                                self.world.map.world_height() * 0.5,
                            )
                        };
                        self.rebuild_renderer_if_ready();
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                    Err(e) => {
                        self.menu_state.status_toast = Some(format!("❌ 读档失败: {e}"));
                    }
                },
                MenuAction::DeleteSave(path) => {
                    let _ = std::fs::remove_file(&path);
                    self.menu_state.refresh_saves_and_replays();
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::SaveReplay(name) => {
                    let rep = self.world.to_replay_file(name);
                    match save_replay_to_dir(Path::new("replays"), &rep) {
                        Ok(p) => {
                            self.menu_state.status_toast =
                                Some(format!("✅ 录像已保存: {}", p.display()));
                            self.menu_state.refresh_saves_and_replays();
                        }
                        Err(e) => {
                            self.menu_state.status_toast = Some(format!("❌ 保存录像失败: {e}"));
                        }
                    }
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::ExportReportPack => {
                    self.export_current_match_report_pack(false);
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::OpenPath(path) => {
                    open_path_in_os(&path);
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::WatchReplay(path) => match load_replay_file(&path) {
                    Ok(rep) => {
                        let (pb, world) = ReplayPlayback::start(rep, &self.registry);
                        self.world = world;
                        self.replay_playback = Some(pb);
                        self.vfx = VfxSystem::new(24_000, 32_000);
                        self.selected.clear();
                        self.placing_building = None;
                        self.paused = false;
                        self.sim_speed = 2.0;
                        self.menu_state.pause_open = false;
                        self.menu_state.sub_panel = MenuSubPanel::None;
                        self.menu_state.report_open = false;
                        self.screen = AppScreen::InGame;
                        self.fog_perspective = None; // God view by default in Replay Theater!
                        self.camera.pos = Vec2::new(
                            self.world.map.world_width() * 0.5,
                            self.world.map.world_height() * 0.5,
                        );
                        self.camera.zoom = 0.58;
                        self.rebuild_renderer_if_ready();
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                    Err(e) => {
                        self.menu_state.status_toast = Some(format!("❌ 加载录像失败: {e}"));
                    }
                },
                MenuAction::DeleteReplay(path) => {
                    let _ = std::fs::remove_file(&path);
                    self.menu_state.refresh_saves_and_replays();
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::ExitReplay => {
                    self.replay_playback = None;
                    self.sim_speed = 1.0;
                    self.paused = false;
                    self.screen = AppScreen::MainMenu;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::ResumeGame => {
                    self.menu_state.pause_open = false;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::ReturnToMainMenu => {
                    self.screen = AppScreen::MainMenu;
                    self.menu_state.pause_open = false;
                    self.selected.clear();
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::SaveSettings => {
                    self.audio.master_volume = self.settings.master_volume;
                    self.audio.sfx_volume = self.settings.sfx_volume;
                    if let Some(gpu) = &mut self.gpu {
                        gpu.config.present_mode = match self.settings.frame_rate_mode {
                            FrameRateMode::Vsync => wgpu::PresentMode::AutoVsync,
                            _ => wgpu::PresentMode::AutoNoVsync,
                        };
                        gpu.surface.configure(&gpu.device, &gpu.config);
                    }
                    let _ = self.settings.save(&self.settings_path);
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::ReloadData => {
                    self.reload_all_mods_and_assets();
                }
                MenuAction::ExitApp => self.should_exit = true,
            }
        }

    }

    pub(super) fn handle_hud_actions(&mut self, hud_actions: Vec<HudAction>) {
        for action in hud_actions {
            match action {
                HudAction::TogglePause => self.paused = !self.paused,
                HudAction::OpenMenu => {
                    self.menu_state.pause_open = !self.menu_state.pause_open;
                    self.menu_state.sub_panel = MenuSubPanel::None;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::OpenBattleReport => {
                    self.menu_state.report_open = !self.menu_state.report_open;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::ToggleMountGizmos => {
                    self.hud_state.show_mount_gizmos = !self.hud_state.show_mount_gizmos;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::HotReloadAssets => {
                    self.reload_all_mods_and_assets();
                }
                HudAction::SetSpeed(s) => self.sim_speed = s,
                HudAction::CycleFogPerspective => {
                    self.fog_perspective = match self.fog_perspective {
                        Some(f) if f == self.local_faction() => None,
                        None => Some(FactionId::ENEMY),
                        Some(_) => Some(self.local_faction()),
                    };
                }
                HudAction::ArmPatrol => {
                    if !self.selected.is_empty() {
                        self.patrol_armed = true;
                        self.patrol_placed_any = false;
                        self.attack_move_armed = false;
                    }
                }
                HudAction::HoldPosition => {
                    if !self.selected.is_empty() {
                        self.pending_cmds.push(SimCommand::HoldPosition {
                            faction: self.local_faction(),
                            units: self.selected.clone(),
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::ArmAttackMove => {
                    if !self.selected.is_empty() {
                        self.attack_move_armed = true;
                        self.patrol_armed = false;
                        self.patrol_placed_any = false;
                    }
                }
                HudAction::StopUnits => {
                    if !self.selected.is_empty() {
                        self.pending_cmds.push(SimCommand::Stop {
                            faction: self.local_faction(),
                            units: self.selected.clone(),
                        });
                        self.audio.play_ui(SfxKind::UiClick);
                    }
                }
                HudAction::UnloadTransportHere => {
                    if !self.selected.is_empty() {
                        self.pending_cmds.push(SimCommand::UnloadTransport {
                            faction: self.local_faction(),
                            transports: self.selected.clone(),
                            target: None,
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::ArmUnloadTarget => {
                    if !self.selected.is_empty() {
                        self.unload_armed = true;
                        self.attack_move_armed = false;
                        self.patrol_armed = false;
                        self.patrol_placed_any = false;
                        self.placing_building = None;
                        self.audio.play_ui(SfxKind::UiClick);
                    }
                }
                HudAction::QueueUnitMulti { def_id, count } => {
                    // Broadcast production to ALL selected capable factories simultaneously!
                    // Selecting 5 factories & clicking once queues `count` units on EVERY factory!
                    let factories: Vec<UnitId> = self
                        .selected
                        .iter()
                        .copied()
                        .filter(|&uid| {
                            let Some(idx) = self.world.units.resolve(uid) else {
                                return false;
                            };
                            if !self
                                .world
                                .can_control(self.local_faction(), self.world.units.faction[idx])
                                || self.world.units.build_completion[idx] < 0.99
                            {
                                return false;
                            }
                            let fdef_id = self.world.units.def_id[idx];
                            self.registry.producible_ids(fdef_id).contains(&def_id)
                        })
                        .collect();
                    if !factories.is_empty() {
                        for factory in factories {
                            self.pending_cmds.push(SimCommand::QueueProduction {
                                faction: self.local_faction(),
                                factory,
                                def_id,
                                count,
                            });
                        }
                        self.audio.play_ui(SfxKind::UiClick);
                    }
                }
                HudAction::CancelUnitMulti { def_id } => {
                    // Symmetrically cancel 1 queued instance of `def_id` on EVERY selected factory that has it queued!
                    let mut cancelled_any = false;
                    for &uid in &self.selected {
                        if let Some(idx) = self.world.units.resolve(uid) {
                            if self
                                .world
                                .can_control(self.local_faction(), self.world.units.faction[idx])
                                && self.world.units.build_queue[idx].contains(&def_id)
                            {
                                self.pending_cmds.push(SimCommand::CancelProduction {
                                    faction: self.local_faction(),
                                    factory: uid,
                                    def_id,
                                });
                                cancelled_any = true;
                            }
                        }
                    }
                    if cancelled_any {
                        self.audio.play_ui(SfxKind::UiClick);
                    }
                }
                HudAction::SellSelectedBuildings => {
                    let blds: Vec<UnitId> = self
                        .selected
                        .iter()
                        .copied()
                        .filter(|&uid| {
                            self.world.units.resolve(uid).is_some_and(|idx| {
                                self.world
                                    .can_control(self.local_faction(), self.world.units.faction[idx])
                                    && self.registry.get(self.world.units.def_id[idx]).is_building
                            })
                        })
                        .collect();
                    if !blds.is_empty() {
                        self.pending_cmds.push(SimCommand::SellBuilding {
                            faction: self.local_faction(),
                            buildings: blds,
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::JumpCameraTo(target_pos) => {
                    self.camera.pos = target_pos;
                    self.camera
                        .clamp_to_world(self.world.map.world_width(), self.world.map.world_height());
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::CastAbility {
                    ability_id,
                    point_target,
                } => {
                    if point_target {
                        self.armed_ability = Some(ability_id);
                        self.armed_mod_ui_action = None;
                        self.placing_building = None;
                        self.audio.play_ui(SfxKind::UiClick);
                    } else if !self.selected.is_empty() {
                        self.pending_cmds.push(SimCommand::CastAbility {
                            faction: self.local_faction(),
                            units: self.selected.clone(),
                            ability_id,
                            target_pos: None,
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::ModUiAction {
                    panel_id,
                    action_id,
                    point_target,
                } => {
                    if point_target {
                        self.armed_mod_ui_action = Some((panel_id, action_id));
                        self.armed_ability = None;
                        self.placing_building = None;
                        self.audio.play_ui(SfxKind::UiClick);
                    } else {
                        self.pending_cmds.push(SimCommand::ModUiAction {
                            faction: self.local_faction(),
                            panel_id,
                            action_id,
                            target_pos: None,
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::StartPlaceBuilding(def_id) => {
                    self.placing_building = Some(def_id);
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::SpawnStressWave(per_side) => {
                    let ww = self.world.map.world_width();
                    let wh = self.world.map.world_height();
                    self.pending_cmds.push(SimCommand::SpawnStressArmy {
                        faction: self.local_faction(),
                        center: Vec2::new(ww * 0.30, wh * 0.30),
                        count: per_side,
                        spread: 950.0,
                    });
                    self.pending_cmds.push(SimCommand::SpawnStressArmy {
                        faction: FactionId::ENEMY,
                        center: Vec2::new(ww * 0.70, wh * 0.70),
                        count: per_side,
                        spread: 950.0,
                    });
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                HudAction::ResetBattle => {
                    let map_cfg = self.menu_state.map_cfg.clone();
                    let cred = self.menu_state.skirmish_credits;
                    let econ = self.menu_state.economy_multiplier;
                    let shared = self.menu_state.shared_ally_vision;
                    let shared_ctrl = self.menu_state.shared_ally_control;
                    let sf = self.menu_state.starting_force;
                    let fog_on = self.menu_state.match_fog_enabled;
                    let mut slots = Vec::new();
                    for i in 0..MAX_FACTIONS {
                        if self.menu_state.slots[i].active {
                            slots.push((
                                FactionId(i as u8),
                                self.menu_state.slots[i].team,
                                self.menu_state.slots[i].profile,
                                self.menu_state.slots[i].script_cmd.clone(),
                                self.menu_state.slots[i].script_cwd.clone(),
                            ));
                        }
                    }
                    self.start_new_skirmish(map_cfg, cred, econ, shared, shared_ctrl, sf, fog_on, &slots);
                }
            }
        }
    }
}
