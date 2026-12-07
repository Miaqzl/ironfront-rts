pub mod main_menu;
pub mod match_room;
pub mod report;
pub mod saves_replays;
pub mod settings;

pub use main_menu::{draw_main_menu, draw_pause_overlay};
pub use match_room::draw_match_room;
pub use report::draw_match_over_report;
pub use saves_replays::draw_replay_bar;

use std::path::PathBuf;

use egui::{Color32, Stroke};
use ironfront_core::{FactionId, MapGenConfig, StartingForcePreset, MAX_FACTIONS};
use ironfront_sim::{
    discover_external_bots, list_replays, list_saves, BotProfile, DiscoveredBot, SavedEntryMeta,
};

/// Apply Ironfront's cohesive Modern Military Command Console theme
/// (matte olive-gunmetal armor plating, crisp 1px riveted steel borders, sharp 1px corners, military amber/emerald accents).
pub fn apply_military_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let v = &mut style.visuals;
    v.dark_mode = true;
    v.panel_fill = Color32::from_rgba_unmultiplied(20, 24, 20, 242);
    v.window_fill = Color32::from_rgba_unmultiplied(22, 26, 21, 244);
    v.window_stroke = Stroke::new(1.5_f32, Color32::from_rgb(76, 86, 70));
    v.window_rounding = egui::Rounding::same(1.0);
    v.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(2.0, 3.0),
        blur: 6.0,
        spread: 0.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 150),
    };
    v.widgets.noninteractive.bg_fill = Color32::from_rgb(26, 31, 25);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(56, 64, 52));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(214, 220, 206));
    v.widgets.noninteractive.rounding = egui::Rounding::same(1.0);
    v.widgets.inactive.bg_fill = Color32::from_rgb(33, 39, 31);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(28, 33, 27);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(74, 84, 68));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(218, 224, 210));
    v.widgets.inactive.rounding = egui::Rounding::same(1.0);
    v.widgets.hovered.bg_fill = Color32::from_rgb(48, 57, 43);
    v.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, Color32::from_rgb(228, 178, 62));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(245, 248, 238));
    v.widgets.hovered.rounding = egui::Rounding::same(1.0);
    v.widgets.active.bg_fill = Color32::from_rgb(60, 72, 52);
    v.widgets.active.bg_stroke = Stroke::new(1.4_f32, Color32::from_rgb(250, 202, 78));
    v.widgets.active.rounding = egui::Rounding::same(1.0);
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(64, 118, 62, 225);
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(148, 232, 134));
    ctx.set_style(style);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScreen {
    MainMenu,
    MatchRoom,
    InGame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuSubPanel {
    None,
    Saves,
    Replays,
    Multiplayer,
    Mods,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebindTarget {
    PanUp,
    PanDown,
    PanLeft,
    PanRight,
    AttackMove,
    Stop,
}

#[derive(Debug, Clone)]
pub struct FactionSlotConfig {
    pub active: bool,
    pub team: u8,
    pub profile: BotProfile,
    pub script_cmd: String,
    pub script_cwd: Option<std::path::PathBuf>,
}

pub enum MenuAction {
    OpenMatchRoom,
    StartSkirmish {
        map_cfg: MapGenConfig,
        starting_credits: f32,
        economy_multiplier: f32,
        shared_ally_vision: bool,
        shared_ally_control: bool,
        starting_force: StartingForcePreset,
        fog_enabled: bool,
        slots: Vec<(FactionId, u8, BotProfile, String, Option<std::path::PathBuf>)>,
    },
    ContinueSpectating,
    RestartMatch,
    SaveGame(String),
    LoadGame(PathBuf),
    DeleteSave(PathBuf),
    SaveReplay(String),
    WatchReplay(PathBuf),
    DeleteReplay(PathBuf),
    ExitReplay,
    ResumeGame,
    ReturnToMainMenu,
    SaveSettings,
    ReloadData,
    ExitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Graphics,
    Controls,
    Audio,
    Gameplay,
}

pub struct MenuState {
    pub sub_panel: MenuSubPanel,
    pub settings_tab: SettingsTab,
    pub pause_open: bool,
    pub map_cfg: MapGenConfig,
    pub editing_spawn_slot: Option<usize>,
    pub editing_resource_nodes: bool,
    pub preview_resource_nodes: Vec<[f32; 2]>,
    pub discovered_bots: Vec<DiscoveredBot>,
    pub skirmish_credits: f32,
    pub economy_multiplier: f32,
    pub shared_ally_vision: bool,
    pub shared_ally_control: bool,
    pub starting_force: StartingForcePreset,
    pub match_fog_enabled: bool,
    pub match_end_dismissed: bool,
    pub report_open: bool,
    pub slots: [FactionSlotConfig; MAX_FACTIONS],
    pub mp_address: String,
    pub rebinding: Option<RebindTarget>,
    pub room_chat_input: String,
    pub room_chat_log: Vec<String>,
    pub preview_tex: Option<egui::TextureHandle>,
    pub preview_dirty: bool,
    pub save_name_input: String,
    pub saved_games: Vec<SavedEntryMeta>,
    pub saved_replays: Vec<SavedEntryMeta>,
    pub status_toast: Option<String>,
}

impl Default for MenuState {
    fn default() -> Self {
        let discovered_bots = discover_external_bots();
        let default_cmd = discovered_bots
            .first()
            .map(|b| b.command.clone())
            .unwrap_or_else(|| "python bots/example_bot.py".to_string());
        let default_cwd = discovered_bots.first().and_then(|b| b.working_dir.clone());
        let mut s = Self {
            sub_panel: MenuSubPanel::None,
            settings_tab: SettingsTab::Graphics,
            pause_open: false,
            map_cfg: MapGenConfig::default(),
            editing_spawn_slot: None,
            editing_resource_nodes: false,
            preview_resource_nodes: Vec::new(),
            discovered_bots,
            skirmish_credits: 2500.0,
            economy_multiplier: 1.0,
            shared_ally_vision: true,
            shared_ally_control: false,
            starting_force: StartingForcePreset::StandardBase,
            match_fog_enabled: true,
            match_end_dismissed: false,
            report_open: false,
            slots: std::array::from_fn(|i| FactionSlotConfig {
                active: i < 2,
                team: (i % 2) as u8,
                profile: if i == 0 {
                    BotProfile::Human
                } else {
                    BotProfile::BalancedCommander
                },
                script_cmd: default_cmd.clone(),
                script_cwd: default_cwd.clone(),
            }),
            mp_address: "127.0.0.1:7777".to_string(),
            rebinding: None,
            room_chat_input: String::new(),
            room_chat_log: vec![
                "[系统] 欢迎进入自定义对局房间！".to_string(),
                "[系统] 已自动扫描 bots/ 目录外部 AI，可在控制者下拉栏一键选择。".to_string(),
            ],
            preview_tex: None,
            preview_dirty: true,
            save_name_input: String::new(),
            saved_games: list_saves(std::path::Path::new("saves")),
            saved_replays: list_replays(std::path::Path::new("replays")),
            status_toast: None,
        };
        s.apply_team_preset(1, 1, false);
        s
    }
}

impl MenuState {
    pub fn refresh_saves_and_replays(&mut self) {
        self.saved_games = list_saves(std::path::Path::new("saves"));
        self.saved_replays = list_replays(std::path::Path::new("replays"));
    }
    pub fn apply_team_preset(&mut self, team_a: usize, team_b: usize, ffa: bool) {
        let total = if ffa { MAX_FACTIONS } else { (team_a + team_b).min(MAX_FACTIONS) };
        let bots = [
            BotProfile::BalancedCommander,
            BotProfile::AggressiveRush,
            BotProfile::TurtleAegis,
        ];
        for i in 0..MAX_FACTIONS {
            self.slots[i].active = i < total;
            self.slots[i].team = if ffa {
                i as u8
            } else if i < team_a {
                0
            } else {
                1
            };
            if i == 0 {
                // Keep slot 0 as Human if it already was, or allow user to switch to Bot
            } else {
                self.slots[i].profile = bots[i % bots.len()];
            }
        }
    }
}

