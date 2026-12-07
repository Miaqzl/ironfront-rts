use std::path::{Path, PathBuf};

use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_audio::SfxKind;
use ironfront_core::{FactionId, MapGenConfig, StartingForcePreset, MAX_FACTIONS};
use ironfront_data::DataRegistry;
use ironfront_render::VfxSystem;
use ironfront_sim::{
    export_match_report_pack, save_replay_to_dir, BotController, BotProfile, BuiltinTacticalBot,
    ExternalProcessBot, ReplayInitConfig, SimWorld,
};

use crate::menu::{self, AppScreen, MenuSubPanel};

use super::IronfrontApp;

impl IronfrontApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_new_skirmish(
        &mut self,
        map_cfg: MapGenConfig,
        starting_credits: f32,
        economy_multiplier: f32,
        shared_ally_vision: bool,
        shared_ally_control: bool,
        starting_force: StartingForcePreset,
        fog_enabled: bool,
        slots: &[(FactionId, u8, BotProfile, String, Option<PathBuf>)],
    ) {
        self.world = SimWorld::new_with_config(map_cfg.clone());
        self.world.shared_ally_vision = shared_ally_vision;
        self.world.shared_ally_control = shared_ally_control;
        self.world.economy_multiplier = economy_multiplier;
        self.world.faction_credits = [starting_credits; MAX_FACTIONS];
        for i in 0..MAX_FACTIONS {
            self.world.set_bot(FactionId(i as u8), None);
        }
        let mut active_teams = Vec::new();
        let mut slot_bots = Vec::new();
        let mut human_fac: Option<FactionId> = None;
        for (fac, team, profile, script, cwd) in slots {
            if *profile == BotProfile::Human && human_fac.is_none() {
                human_fac = Some(*fac);
            }
            self.world
                .set_bot(*fac, make_bot(*profile, script, cwd.as_deref()));
            active_teams.push((*fac, *team));
            slot_bots.push((*fac, *profile, script.clone(), cwd.clone()));
        }
        self.world.init_config = ReplayInitConfig {
            map_cfg,
            starting_credits,
            economy_multiplier,
            shared_ally_vision,
            shared_ally_control,
            starting_force,
            human_faction: human_fac,
            active_factions: active_teams.clone(),
            slot_bots,
            active_mods: self.registry.active_mods.iter().map(|m| m.id.clone()).collect(),
        };
        self.world.record_replay = true;
        self.replay_playback = None;
        self.world.setup_match_with_preset(
            &self.registry,
            &active_teams,
            starting_force,
            human_fac,
        );

        self.vfx = VfxSystem::new(24_000, 32_000);
        self.selected.clear();
        self.placing_building = None;
        self.attack_move_armed = false;
        self.patrol_armed = false;
        self.patrol_placed_any = false;
        self.paused = false;
        self.menu_state.pause_open = false;
        self.menu_state.match_end_dismissed = false;
        self.menu_state.report_open = false;
        self.menu_state.last_report_dir = None;
        self.menu_state.last_report_html = None;
        self.menu_state.auto_report_exported = false;
        self.menu_state.sub_panel = MenuSubPanel::None;
        self.screen = AppScreen::InGame;
        self.fog_perspective = if fog_enabled { human_fac } else { None };
        self.camera.pos = if let Some(hf) = human_fac {
            let slot_idx = active_teams
                .iter()
                .position(|(f, _)| *f == hf)
                .unwrap_or(0)
                .min(MAX_FACTIONS - 1);
            self.world.map.spawn_points[slot_idx]
        } else {
            Vec2::new(
                self.world.map.world_width() * 0.50,
                self.world.map.world_height() * 0.50,
            )
        };
        self.camera.zoom = if human_fac.is_some() { 0.92 } else { 0.55 };
        self.rebuild_renderer_if_ready();
        self.audio.play_ui(SfxKind::OrderAck);
    }
    pub(super) fn reload_all_mods_and_assets(&mut self) {
        let mods_dir = PathBuf::from("mods");
        match DataRegistry::load_with_mods(&self.assets_dir, &mods_dir) {
            Ok(reg) => {
                self.registry = reg;
                self.world.init_mod_runtime(&self.registry);
                if let Some(gpu) = &self.gpu {
                    menu::apply_military_theme(&gpu.egui_ctx, &self.registry.ui_theme);
                }
            }
            Err(e) => {
                log::error!("Failed reloading mods/assets: {e}");
                self.menu_state.status_toast = Some(format!("❌ Mod 加载错误: {e}"));
                return;
            }
        }
        if let Ok(atl) =
            SpriteAtlas::build_or_load_with_mods(&self.assets_dir, &self.registry.mod_asset_roots)
        {
            self.atlas = atl;
            self.rebuild_renderer_if_ready();
        }
        self.audio
            .reload_from_dirs(&self.assets_dir, &self.registry.mod_asset_roots);
        self.menu_state.refresh_mods();
        self.menu_state.status_toast = Some(format!(
            "✅ 已重载 {} 单位 | {} 资源 | {} 自定义面板 | {} 脚本",
            self.registry.len(),
            self.registry.resources.len(),
            self.registry.ui_panels.len(),
            self.registry.scripts.len()
        ));
        self.audio.play_ui(SfxKind::OrderAck);
    }

    pub(super) fn export_current_match_report_pack(&mut self, auto_triggered: bool) {
        let map_tag = format!("{:?}", self.world.init_config.map_cfg.preset);
        let match_name = if auto_triggered {
            format!("match_{map_tag}")
        } else {
            format!("snapshot_{map_tag}")
        };
        match export_match_report_pack(
            Path::new("match_reports"),
            &self.world,
            &self.registry,
            &match_name,
        ) {
            Ok(pack) => {
                // Also mirror the replay into `replays/` on match completion so Replay Theater sees it immediately!
                if auto_triggered {
                    let rep = self.world.to_replay_file(&match_name);
                    let _ = save_replay_to_dir(Path::new("replays"), &rep);
                    self.menu_state.refresh_saves_and_replays();
                }
                log::info!("Exported Match Report Pack to {}", pack.dir.display());
                self.menu_state.status_toast = Some(format!(
                    "✅ 对局战报包已导出: {}",
                    pack.dir.display()
                ));
                self.menu_state.last_report_dir = Some(pack.dir);
                self.menu_state.last_report_html = Some(pack.html_report_path);
            }
            Err(e) => {
                log::error!("Failed exporting Match Report Pack: {e}");
                self.menu_state.status_toast = Some(format!("❌ 战报包导出失败: {e}"));
            }
        }
    }

}

pub(super) fn open_path_in_os(path: &Path) {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(target_os = "windows")]
    {
        // Strip Windows verbatim `\\?\` prefix so Explorer & browsers accept the path cleanly.
        let s = abs.to_string_lossy();
        let clean = s.strip_prefix(r"\\?\").unwrap_or(&s);
        if abs.is_dir() {
            let _ = std::process::Command::new("explorer").arg(clean).spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", clean])
                .spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&abs).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&abs).spawn();
    }
}

pub(super) fn make_bot(
    profile: BotProfile,
    script_cmd: &str,
    cwd: Option<&std::path::Path>,
) -> Option<Box<dyn BotController>> {
    match profile {
        BotProfile::Human => None,
        BotProfile::BalancedCommander
        | BotProfile::AggressiveRush
        | BotProfile::TurtleAegis => Some(Box::new(BuiltinTacticalBot::new(profile))),
        BotProfile::ExternalScript => match ExternalProcessBot::spawn_in_dir(script_cmd, cwd) {
            Ok(b) => Some(Box::new(b)),
            Err(e) => {
                log::error!("{e}; falling back to BalancedCommanderBot.");
                Some(Box::new(BuiltinTacticalBot::new(
                    BotProfile::BalancedCommander,
                )))
            }
        },
    }
}

