use egui::{Align2, Color32, Pos2, Rect, RichText, Stroke, Vec2 as EguiVec2};
use ironfront_core::{
    CustomMapArchetype, FactionId, MapGenConfig, MapPreset, StartingForcePreset, TerrainType,
    MAX_FACTIONS,
};
use ironfront_data::{
    AttackRangeMode, DataRegistry, FrameRateMode, HudAnchor, MousePanMode, UserSettings,
};
use ironfront_sim::{BotProfile, GameMap, MatchOutcome, SimWorld};

/// Apply Ironfront's bespoke dark-gunmetal military tactical HUD theme.
pub fn apply_military_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let v = &mut style.visuals;
    v.dark_mode = true;
    v.panel_fill = Color32::from_rgba_unmultiplied(14, 19, 26, 238);
    v.window_fill = Color32::from_rgba_unmultiplied(15, 21, 29, 238);
    v.window_stroke = Stroke::new(1.2_f32, Color32::from_rgb(62, 92, 120));
    v.window_rounding = egui::Rounding::same(3.0);
    v.widgets.noninteractive.bg_fill = Color32::from_rgb(20, 28, 38);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(212, 224, 236));
    v.widgets.inactive.bg_fill = Color32::from_rgb(26, 37, 50);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(24, 34, 46);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(56, 82, 108));
    v.widgets.inactive.rounding = egui::Rounding::same(2.0);
    v.widgets.hovered.bg_fill = Color32::from_rgb(38, 58, 78);
    v.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, Color32::from_rgb(240, 184, 60));
    v.widgets.active.bg_fill = Color32::from_rgb(52, 82, 110);
    v.widgets.active.bg_stroke = Stroke::new(1.4_f32, Color32::from_rgb(255, 206, 84));
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(46, 108, 162, 220);
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(130, 210, 255));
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
        slots: Vec<(FactionId, u8, BotProfile, String)>,
    },
    ContinueSpectating,
    RestartMatch,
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

#[derive(Debug, Clone)]
pub struct DiscoveredBot {
    pub name: String,
    pub command: String,
}

/// Automatically discovers external Bot scripts/executables in `bots/` so players never have to type paths manually!
pub fn scan_external_bots() -> Vec<DiscoveredBot> {
    let mut out = Vec::new();
    let candidates = [
        std::path::PathBuf::from("bots"),
        std::path::PathBuf::from("../bots"),
        std::path::PathBuf::from("../../bots"),
    ];
    let Some(dir) = candidates.into_iter().find(|p| p.is_dir()) else {
        return out;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let path_str = path.to_string_lossy().replace('\\', "/");
        let cmd = match ext.as_str() {
            "py" => format!("python {path_str}"),
            "js" => format!("node {path_str}"),
            "exe" | "bat" | "cmd" => path_str.clone(),
            "ps1" => format!("powershell -ExecutionPolicy Bypass -File {path_str}"),
            _ => continue,
        };
        out.push(DiscoveredBot {
            name: fname.to_string(),
            command: cmd,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub struct MenuState {
    pub sub_panel: MenuSubPanel,
    pub settings_tab: SettingsTab,
    pub pause_open: bool,
    pub map_cfg: MapGenConfig,
    pub editing_spawn_slot: Option<usize>,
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
}

impl Default for MenuState {
    fn default() -> Self {
        let discovered_bots = scan_external_bots();
        let default_cmd = discovered_bots
            .first()
            .map(|b| b.command.clone())
            .unwrap_or_else(|| "python bots/example_bot.py".to_string());
        let mut s = Self {
            sub_panel: MenuSubPanel::None,
            settings_tab: SettingsTab::Graphics,
            pause_open: false,
            map_cfg: MapGenConfig::default(),
            editing_spawn_slot: None,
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
        };
        s.apply_team_preset(1, 1, false);
        s
    }
}

impl MenuState {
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

pub fn draw_main_menu(
    ctx: &egui::Context,
    menu: &mut MenuState,
    settings: &mut UserSettings,
    registry: &DataRegistry,
    actions: &mut Vec<MenuAction>,
) {
    // Atmospheric dark tactical side-panel menu over live background battlefield
    egui::Window::new("main_menu_root")
        .anchor(Align2::LEFT_CENTER, [48.0, 0.0])
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .fixed_size(EguiVec2::new(320.0, 440.0))
        .show(ctx, |ui| {
            ui.add_space(10.0);
            ui.label(
                RichText::new("IRONFRONT RTS")
                    .size(30.0)
                    .strong()
                    .color(Color32::from_rgb(230, 238, 248)),
            );
            ui.label(
                RichText::new("现代像素即时战略引擎 v0.2")
                    .size(13.0)
                    .color(Color32::from_rgb(138, 168, 198)),
            );
            ui.add_space(18.0);
            ui.separator();
            ui.add_space(14.0);

            let btn_sz = EguiVec2::new(288.0, 42.0);

            if ui
                .add_sized(btn_sz, egui::Button::new(RichText::new("▶  创建自定义对局房间").size(16.0)))
                .clicked()
            {
                menu.sub_panel = MenuSubPanel::None;
                menu.preview_dirty = true;
                actions.push(MenuAction::OpenMatchRoom);
            }
            ui.add_space(8.0);
            if ui
                .add_sized(btn_sz, egui::Button::new(RichText::new("🌐  多人联机 (大厅)").size(16.0)))
                .clicked()
            {
                menu.sub_panel = MenuSubPanel::Multiplayer;
            }
            ui.add_space(8.0);
            if ui
                .add_sized(btn_sz, egui::Button::new(RichText::new("🧩  模组与资产管理").size(16.0)))
                .clicked()
            {
                menu.sub_panel = MenuSubPanel::Mods;
            }
            ui.add_space(8.0);
            if ui
                .add_sized(btn_sz, egui::Button::new(RichText::new("⚙  系统与键位设置").size(16.0)))
                .clicked()
            {
                menu.sub_panel = MenuSubPanel::Settings;
            }
            ui.add_space(20.0);
            if ui
                .add_sized(
                    btn_sz,
                    egui::Button::new(
                        RichText::new("✖  退出游戏")
                            .size(15.0)
                            .color(Color32::from_rgb(245, 130, 120)),
                    ),
                )
                .clicked()
            {
                actions.push(MenuAction::ExitApp);
            }

            ui.add_space(14.0);
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "已加载 {} 个兵种/建筑配置 | 默认右键拖拽移动视角",
                    registry.len()
                ))
                .size(11.5)
                .color(Color32::GRAY),
            );
        });

    draw_sub_panel(ctx, menu, settings, registry, actions);
}

pub fn draw_pause_overlay(
    ctx: &egui::Context,
    menu: &mut MenuState,
    settings: &mut UserSettings,
    registry: &DataRegistry,
    actions: &mut Vec<MenuAction>,
) {
    if menu.sub_panel != MenuSubPanel::None {
        draw_sub_panel(ctx, menu, settings, registry, actions);
        return;
    }

    egui::Window::new("游戏已暂停")
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .resizable(false)
        .collapsible(false)
        .fixed_size(EguiVec2::new(280.0, 260.0))
        .show(ctx, |ui| {
            let sz = EguiVec2::new(250.0, 38.0);
            ui.add_space(8.0);
            if ui.add_sized(sz, egui::Button::new("▶ 继续战斗")).clicked() {
                menu.pause_open = false;
                actions.push(MenuAction::ResumeGame);
            }
            ui.add_space(8.0);
            if ui.add_sized(sz, egui::Button::new("⚙ 系统与键位设置")).clicked() {
                menu.sub_panel = MenuSubPanel::Settings;
            }
            ui.add_space(8.0);
            if ui.add_sized(sz, egui::Button::new("🏠 返回主界面")).clicked() {
                menu.pause_open = false;
                menu.sub_panel = MenuSubPanel::None;
                actions.push(MenuAction::ReturnToMainMenu);
            }
            ui.add_space(8.0);
            if ui.add_sized(sz, egui::Button::new("✖ 退出游戏")).clicked() {
                actions.push(MenuAction::ExitApp);
            }
        });
}

fn draw_sub_panel(
    ctx: &egui::Context,
    menu: &mut MenuState,
    settings: &mut UserSettings,
    registry: &DataRegistry,
    actions: &mut Vec<MenuAction>,
) {
    match menu.sub_panel {
        MenuSubPanel::None => {}
        MenuSubPanel::Multiplayer => {
            egui::Window::new("多人联机大厅 (帧同步架构预留)")
                .anchor(Align2::CENTER_CENTER, [80.0, 0.0])
                .resizable(false)
                .collapsible(false)
                .default_width(380.0)
                .show(ctx, |ui| {
                    ui.label("底层已采用纯无头确定性指令集 (SimCommand)，后续可直接接入帧同步联机。");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("服务器地址:");
                        ui.text_edit_singleline(&mut menu.mp_address);
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let _ = ui.add_enabled(false, egui::Button::new("创建房间 (开发中)"));
                        let _ = ui.add_enabled(false, egui::Button::new("加入房间 (开发中)"));
                        if ui.button("关闭").clicked() {
                            menu.sub_panel = MenuSubPanel::None;
                        }
                    });
                });
        }
        MenuSubPanel::Mods => {
            egui::Window::new("模组与自定义贴图管理")
                .anchor(Align2::CENTER_CENTER, [80.0, 0.0])
                .resizable(false)
                .collapsible(false)
                .default_width(440.0)
                .show(ctx, |ui| {
                    ui.label(format!("当前已加载数据配置: {} 个单位与建筑", registry.len()));
                    ui.separator();
                    ui.label("• 新增/魔改兵种: 直接编辑或放入 assets/units/**/*.toml");
                    ui.label("• 任意分辨率高清贴图: 将 <sprite_key>.png 放入 assets/sprites/custom/");
                    ui.label("• 游戏内自动按 TOML 的 visual_size 无损缩放，不限制 PNG 像素尺寸！");
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("🔄 重新加载配置与贴图").clicked() {
                            actions.push(MenuAction::ReloadData);
                        }
                        if ui.button("关闭").clicked() {
                            menu.sub_panel = MenuSubPanel::None;
                        }
                    });
                });
        }
        MenuSubPanel::Settings => {
            egui::Window::new("系统与键位设置")
                .anchor(Align2::CENTER_CENTER, [60.0, 0.0])
                .resizable(false)
                .collapsible(false)
                .default_width(480.0)
                .show(ctx, |ui| {
                    // Categorized Tab Bar!
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut menu.settings_tab, SettingsTab::Graphics, "🖥 画面与界面");
                        ui.selectable_value(&mut menu.settings_tab, SettingsTab::Controls, "🎮 操控与键位");
                        ui.selectable_value(&mut menu.settings_tab, SettingsTab::Gameplay, "🏗 建造与玩法");
                        ui.selectable_value(&mut menu.settings_tab, SettingsTab::Audio, "🔊 音频设置");
                    });
                    ui.separator();
                    ui.add_space(6.0);

                    match menu.settings_tab {
                        SettingsTab::Graphics => {
                            ui.strong("性能与低功耗 (防 GPU 满载 / 防后台频闪)");
                            ui.horizontal(|ui| {
                                ui.label("帧率限制:");
                                ui.radio_value(&mut settings.frame_rate_mode, FrameRateMode::Vsync, "VSync(推荐)");
                                ui.radio_value(&mut settings.frame_rate_mode, FrameRateMode::Cap60, "60 FPS");
                                ui.radio_value(&mut settings.frame_rate_mode, FrameRateMode::Cap120, "120 FPS");
                                ui.radio_value(&mut settings.frame_rate_mode, FrameRateMode::Unlimited, "不限");
                            });
                            ui.checkbox(&mut settings.background_throttle, "切后台自动降帧省电 (彻底防频闪)");
                            ui.add(egui::Slider::new(&mut settings.ui_scale, 0.85..=1.35).text("UI 缩放"));

                            ui.add_space(6.0);
                            ui.separator();
                            ui.strong("HUD 界面自定义布局");
                            ui.horizontal(|ui| {
                                ui.label("小地图位置:");
                                egui::ComboBox::from_id_salt("mm_anchor_cb")
                                    .selected_text(anchor_label(settings.minimap_anchor))
                                    .show_ui(ui, |ui| {
                                        for a in [
                                            HudAnchor::TopRight,
                                            HudAnchor::TopLeft,
                                            HudAnchor::BottomLeft,
                                            HudAnchor::BottomRight,
                                            HudAnchor::FreeDrag,
                                        ] {
                                            ui.selectable_value(&mut settings.minimap_anchor, a, anchor_label(a));
                                        }
                                    });
                            });
                            ui.add(
                                egui::Slider::new(&mut settings.minimap_size, 140.0..=280.0)
                                    .step_by(10.0)
                                    .text("小地图大小"),
                            );
                            ui.horizontal(|ui| {
                                ui.label("指挥面板位置:");
                                egui::ComboBox::from_id_salt("cmd_anchor_cb")
                                    .selected_text(anchor_label(settings.command_panel_anchor))
                                    .show_ui(ui, |ui| {
                                        for a in [
                                            HudAnchor::TopRight,
                                            HudAnchor::TopLeft,
                                            HudAnchor::BottomRight,
                                            HudAnchor::BottomLeft,
                                            HudAnchor::FreeDrag,
                                        ] {
                                            ui.selectable_value(
                                                &mut settings.command_panel_anchor,
                                                a,
                                                anchor_label(a),
                                            );
                                        }
                                    });
                            });

                            ui.add_space(6.0);
                            ui.separator();
                            ui.strong("战场显示选项");
                            ui.checkbox(&mut settings.show_health_bars, "显示单位血条 / 护盾条");
                            ui.checkbox(&mut settings.show_shield_rings, "显示能量护盾边缘");
                            ui.horizontal(|ui| {
                                ui.label("攻击范围显示:");
                                ui.radio_value(&mut settings.attack_range_mode, AttackRangeMode::SingleSelected, "仅单选(推荐)");
                                ui.radio_value(&mut settings.attack_range_mode, AttackRangeMode::AllSelected, "全部显示");
                                ui.radio_value(&mut settings.attack_range_mode, AttackRangeMode::Never, "关闭");
                            });
                        }
                        SettingsTab::Controls => {
                            ui.strong("鼠标操控方案");
                            ui.radio_value(
                                &mut settings.mouse_pan_mode,
                                MousePanMode::RightDragPan,
                                "右键拖拽平移 + 右键短按移动 / 右键双击进军 (推荐)",
                            );
                            ui.radio_value(
                                &mut settings.mouse_pan_mode,
                                MousePanMode::MiddleDragPan,
                                "中键拖拽平移 + 右键指挥",
                            );
                            ui.radio_value(
                                &mut settings.mouse_pan_mode,
                                MousePanMode::BothDragPan,
                                "右键与中键均可拖拽平移",
                            );
                            ui.add(
                                egui::Slider::new(&mut settings.camera_pan_speed, 300.0..=1600.0)
                                    .text("键盘平移速度"),
                            );

                            ui.add_space(6.0);
                            ui.separator();
                            ui.strong("快捷键绑定 (点击后按任意键修改)");
                            if menu.rebinding.is_some() {
                                ui.colored_label(Color32::YELLOW, "请按下要绑定的新按键 (ESC 取消)...");
                            }
                            egui::Grid::new("keybind_grid").num_columns(2).show(ui, |ui| {
                                let rows = [
                                    ("视角上移", RebindTarget::PanUp, settings.key_pan_up.as_str()),
                                    ("视角下移", RebindTarget::PanDown, settings.key_pan_down.as_str()),
                                    ("视角左移", RebindTarget::PanLeft, settings.key_pan_left.as_str()),
                                    ("视角右移", RebindTarget::PanRight, settings.key_pan_right.as_str()),
                                    ("攻击移动", RebindTarget::AttackMove, settings.key_attack_move.as_str()),
                                    ("停止指令", RebindTarget::Stop, settings.key_stop.as_str()),
                                ];
                                for (label, target, current) in rows {
                                    ui.label(label);
                                    let btn_text = if menu.rebinding == Some(target) {
                                        "[等待按键...]".to_string()
                                    } else {
                                        current.to_string()
                                    };
                                    if ui.button(btn_text).clicked() {
                                        menu.rebinding = Some(target);
                                    }
                                    ui.end_row();
                                }
                            });
                        }
                        SettingsTab::Gameplay => {
                            ui.strong("强制网格建造系统");
                            ui.label("所有建筑均强制吸附至战术网格，支持左键拖拽一字连建，按住 Shift 保持连续放置。");
                            ui.horizontal(|ui| {
                                ui.label("建筑网格粒度:");
                                for (g, lbl) in [(16.0, "16px (精细)"), (32.0, "32px (标准推荐)"), (64.0, "64px (大格)")] {
                                    ui.selectable_value(&mut settings.build_grid_size, g, lbl);
                                }
                            });
                            ui.add_space(6.0);
                            ui.checkbox(&mut settings.fog_of_war_enabled, "新建房间默认开启战争迷雾");
                        }
                        SettingsTab::Audio => {
                            ui.strong("音量控制 (纯外部音频加载)");
                            ui.add(egui::Slider::new(&mut settings.master_volume, 0.0..=1.0).text("主音量"));
                            ui.add(egui::Slider::new(&mut settings.sfx_volume, 0.0..=1.0).text("战斗音效音量"));
                            ui.label(
                                RichText::new("提示: 将自定义 WAV/OGG/MP3 音效放入 assets/audio/ 即可自动加载。")
                                    .size(11.5)
                                    .color(Color32::GRAY),
                            );
                        }
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("💾 保存并应用").clicked() {
                            menu.rebinding = None;
                            actions.push(MenuAction::SaveSettings);
                            menu.sub_panel = MenuSubPanel::None;
                        }
                        if ui.button("恢复默认").clicked() {
                            *settings = UserSettings::default();
                            menu.rebinding = None;
                        }
                        if ui.button("关闭").clicked() {
                            menu.rebinding = None;
                            menu.sub_panel = MenuSubPanel::None;
                        }
                    });
                });
        }
    }
}

fn anchor_label(a: HudAnchor) -> &'static str {
    match a {
        HudAnchor::BottomLeft => "左下角",
        HudAnchor::BottomRight => "右下角",
        HudAnchor::TopLeft => "左上角",
        HudAnchor::TopRight => "右上角",
        HudAnchor::FreeDrag => "自由拖拽模式",
    }
}

/// Full-screen Rusted-Warfare-style Custom Match Room with live map preview + numbered spawn pins,
/// match rules (Shared Ally Vision, Fog, Official vs Custom Seed), 10-faction table, and Room Chat!
pub fn draw_match_room(
    ctx: &egui::Context,
    menu: &mut MenuState,
    actions: &mut Vec<MenuAction>,
) {
    // Regenerate live map preview thumbnail when map preset or custom seed params change
    if menu.preview_dirty || menu.preview_tex.is_none() {
        menu.preview_dirty = false;
        let preview_map = GameMap::generate_with_config(MapGenConfig {
            width: 80,
            height: 80,
            ..menu.map_cfg
        });
        let mut pixels = Vec::with_capacity(preview_map.width * preview_map.height);
        for &t in &preview_map.tiles {
            let c = match t {
                TerrainType::Grass => Color32::from_rgb(56, 108, 50),
                TerrainType::Dirt => Color32::from_rgb(98, 78, 56),
                TerrainType::Sand => Color32::from_rgb(184, 162, 108),
                TerrainType::Snow => Color32::from_rgb(206, 220, 234),
                TerrainType::ShallowWater => Color32::from_rgb(36, 108, 148),
                TerrainType::DeepWater => Color32::from_rgb(16, 52, 96),
                TerrainType::Cliff => Color32::from_rgb(76, 60, 48),
                TerrainType::HighlandGrass => Color32::from_rgb(86, 134, 70),
                TerrainType::HighlandSnow => Color32::from_rgb(226, 238, 250),
                TerrainType::Ramp => Color32::from_rgb(126, 110, 86),
            };
            pixels.push(c);
        }
        let img = egui::ColorImage {
            size: [preview_map.width, preview_map.height],
            pixels,
        };
        menu.preview_tex = Some(ctx.load_texture("room_map_preview", img, egui::TextureOptions::NEAREST));
    }

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(Color32::from_rgba_unmultiplied(12, 16, 22, 244)))
        .show(ctx, |ui| {
            ui.add_space(10.0);
            // TOP SECTION: Left title/controls | Center Live Map Preview | Right Match Rules
            ui.columns(3, |cols| {
                // Left Column: Room Title & Quick Presets
                cols[0].vertical(|ui| {
                    ui.heading(RichText::new("自定义对局房间").size(22.0).strong());
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("⬅ 返回主菜单").clicked() {
                            actions.push(MenuAction::ReturnToMainMenu);
                        }
                        if ui.button("+ 添加 AI").clicked() {
                            if let Some((idx, slot)) =
                                menu.slots.iter_mut().enumerate().find(|(_, s)| !s.active)
                            {
                                slot.active = true;
                                slot.profile = BotProfile::BalancedCommander;
                                slot.team = (idx % 2) as u8;
                                menu.room_chat_log
                                    .push(format!("[房间] 已添加 AI 玩家 P{}。", idx + 1));
                            }
                        }
                        if ui.button("+ 添加外部 Bot").clicked() {
                            if let Some((idx, slot)) =
                                menu.slots.iter_mut().enumerate().find(|(_, s)| !s.active)
                            {
                                slot.active = true;
                                slot.profile = BotProfile::ExternalScript;
                                slot.team = (idx % 2) as u8;
                                menu.room_chat_log
                                    .push(format!("[房间] 已添加外部脚本 Bot P{}。", idx + 1));
                            }
                        }
                        if ui.button("🔄 扫描外部 Bot").clicked() {
                            menu.discovered_bots = scan_external_bots();
                            menu.room_chat_log.push(format!(
                                "[房间] 自动发现 {} 个外部 Bot。",
                                menu.discovered_bots.len()
                            ));
                        }
                    });
                    ui.add_space(8.0);
                    ui.label("一键阵营模式:");
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("1v1").clicked() { menu.apply_team_preset(1, 1, false); }
                        if ui.button("2v2").clicked() { menu.apply_team_preset(2, 2, false); }
                        if ui.button("3v3").clicked() { menu.apply_team_preset(3, 3, false); }
                        if ui.button("4v4").clicked() { menu.apply_team_preset(4, 4, false); }
                        if ui.button("5v5").clicked() { menu.apply_team_preset(5, 5, false); }
                        if ui.button("10人混战").clicked() { menu.apply_team_preset(10, 0, true); }
                    });
                });

                // Center Column: Live Map Preview with Exact Official/Custom Spawn Pins + Click-to-Place Custom Spawns!
                cols[1].vertical_centered(|ui| {
                    if let Some(tex) = &menu.preview_tex {
                        let sz = EguiVec2::splat(192.0);
                        let (rect, resp) = ui.allocate_exact_size(sz, egui::Sense::click());
                        ui.painter().image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.5_f32, Color32::from_rgb(76, 110, 140)));

                        // If editing a custom spawn point, clicking the map places that faction's spawn!
                        if let Some(edit_slot) = menu.editing_spawn_slot {
                            if resp.clicked() {
                                if let Some(p) = resp.interact_pointer_pos() {
                                    let u = ((p.x - rect.left()) / rect.width()).clamp(0.08, 0.92);
                                    let v = ((p.y - rect.top()) / rect.height()).clamp(0.08, 0.92);
                                    if !menu.map_cfg.use_custom_spawns {
                                        menu.map_cfg.custom_spawns = menu.map_cfg.preset.official_spawns();
                                        menu.map_cfg.use_custom_spawns = true;
                                    }
                                    menu.map_cfg.custom_spawns[edit_slot] = [u, v];
                                    menu.preview_dirty = true;
                                    menu.room_chat_log.push(format!(
                                        "[地图] 已设置 P{} 出生点至 ({:.0}%, {:.0}%)。",
                                        edit_slot + 1,
                                        u * 100.0,
                                        v * 100.0
                                    ));
                                }
                            }
                        }

                        // Draw active spawn pins (1..10) at exact official or custom spawn coordinates!
                        let spawns = if menu.map_cfg.use_custom_spawns {
                            menu.map_cfg.custom_spawns
                        } else {
                            menu.map_cfg.preset.official_spawns()
                        };
                        let active_indices: Vec<usize> = (0..MAX_FACTIONS)
                            .filter(|&i| menu.slots[i].active)
                            .collect();
                        for (slot_ord, &fi) in active_indices.iter().enumerate() {
                            let [u, v] = spawns[slot_ord.min(MAX_FACTIONS - 1)];
                            let px = Pos2::new(rect.left() + u * rect.width(), rect.top() + v * rect.height());
                            let c4 = FactionId(fi as u8).primary_color();
                            let col = Color32::from_rgb((c4[0] * 255.0) as u8, (c4[1] * 255.0) as u8, (c4[2] * 255.0) as u8);
                            let is_editing = menu.editing_spawn_slot == Some(slot_ord);
                            ui.painter().circle_filled(px, if is_editing { 10.5 } else { 8.5 }, col);
                            ui.painter().circle_stroke(
                                px,
                                if is_editing { 10.5 } else { 8.5 },
                                Stroke::new(if is_editing { 2.0_f32 } else { 1.2_f32 }, if is_editing { Color32::YELLOW } else { Color32::BLACK }),
                            );
                            ui.painter().text(
                                px,
                                Align2::CENTER_CENTER,
                                format!("{}", fi + 1),
                                egui::FontId::proportional(11.0),
                                Color32::WHITE,
                            );
                        }
                    }

                    ui.horizontal(|ui| {
                        let edit_lbl = match menu.editing_spawn_slot {
                            Some(s) => format!("📍 点击地图放置 P{} (完成)", s + 1),
                            None => "📍 自定义出生点".to_string(),
                        };
                        if ui.small_button(edit_lbl).clicked() {
                            menu.editing_spawn_slot = if menu.editing_spawn_slot.is_some() {
                                None
                            } else {
                                Some(0)
                            };
                        }
                        if let Some(s) = menu.editing_spawn_slot {
                            if ui.small_button("下一个点").clicked() {
                                let cnt = menu.slots.iter().filter(|x| x.active).count().max(2);
                                menu.editing_spawn_slot = Some((s + 1) % cnt);
                            }
                        }
                        if menu.map_cfg.use_custom_spawns && ui.small_button("↺ 重置").clicked() {
                            menu.map_cfg.use_custom_spawns = false;
                            menu.editing_spawn_slot = None;
                            menu.preview_dirty = true;
                        }
                    });

                    ui.add_space(6.0);
                    if ui
                        .add_sized(
                            EguiVec2::new(186.0, 36.0),
                            egui::Button::new(
                                RichText::new("⚔ 开始对局")
                                    .size(16.0)
                                    .strong()
                                    .color(Color32::from_rgb(100, 245, 120)),
                            ),
                        )
                        .clicked()
                    {
                        let mut active_slots = Vec::new();
                        for i in 0..MAX_FACTIONS {
                            if menu.slots[i].active {
                                active_slots.push((
                                    FactionId(i as u8),
                                    menu.slots[i].team,
                                    menu.slots[i].profile,
                                    menu.slots[i].script_cmd.clone(),
                                ));
                            }
                        }
                        if active_slots.len() >= 2 {
                            actions.push(MenuAction::StartSkirmish {
                                map_cfg: menu.map_cfg,
                                starting_credits: menu.skirmish_credits,
                                economy_multiplier: menu.economy_multiplier,
                                shared_ally_vision: menu.shared_ally_vision,
                                shared_ally_control: menu.shared_ally_control,
                                starting_force: menu.starting_force,
                                fog_enabled: menu.match_fog_enabled,
                                slots: active_slots,
                            });
                        }
                    }
                });

                // Right Column: Match Rules (Official Maps hide Seed; CustomSeed shows full controls!)
                cols[2].vertical(|ui| {
                    ui.strong("对局规则设置");
                    let prev_preset = menu.map_cfg.preset;
                    egui::ComboBox::from_id_salt("room_map_cb")
                        .width(240.0)
                        .selected_text(menu.map_cfg.preset.display_name())
                        .show_ui(ui, |ui| {
                            for p in MapPreset::ALL {
                                ui.selectable_value(&mut menu.map_cfg.preset, p, p.display_name());
                            }
                        });
                    if menu.map_cfg.preset != prev_preset {
                        menu.preview_dirty = true;
                    }

                    // ONLY CustomSeed map exposes Archetype / Seed / Size / Water / Highland controls!
                    if menu.map_cfg.preset.is_custom_seed() {
                        let prev_arch = menu.map_cfg.custom_archetype;
                        egui::ComboBox::from_id_salt("room_arch_cb")
                            .width(240.0)
                            .selected_text(menu.map_cfg.custom_archetype.display_name())
                            .show_ui(ui, |ui| {
                                for a in CustomMapArchetype::ALL {
                                    ui.selectable_value(
                                        &mut menu.map_cfg.custom_archetype,
                                        a,
                                        a.display_name(),
                                    );
                                }
                            });
                        if menu.map_cfg.custom_archetype != prev_arch {
                            menu.preview_dirty = true;
                        }
                        ui.horizontal(|ui| {
                            ui.label("种子:");
                            if ui.add(egui::DragValue::new(&mut menu.map_cfg.seed)).changed() {
                                menu.preview_dirty = true;
                            }
                            if ui.button("🎲").clicked() {
                                menu.map_cfg.seed = menu
                                    .map_cfg
                                    .seed
                                    .wrapping_mul(6364136223846793005)
                                    .wrapping_add(1442695040888963407)
                                    % 99_999_999;
                                menu.preview_dirty = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("尺寸:");
                            for (sz, lbl) in [(120, "小"), (160, "标准"), (220, "大")] {
                                if ui.selectable_label(menu.map_cfg.width == sz, lbl).clicked() {
                                    menu.map_cfg.width = sz;
                                    menu.map_cfg.height = sz;
                                    menu.preview_dirty = true;
                                }
                            }
                        });
                        if ui
                            .add(egui::Slider::new(&mut menu.map_cfg.water_bias, -0.15..=0.15).text("海平面"))
                            .changed()
                        {
                            menu.preview_dirty = true;
                        }
                        if ui
                            .add(egui::Slider::new(&mut menu.map_cfg.highland_scale, 0.0..=1.6).text("高地"))
                            .changed()
                        {
                            menu.preview_dirty = true;
                        }
                    }

                    egui::ComboBox::from_id_salt("room_start_force_cb")
                        .width(240.0)
                        .selected_text(menu.starting_force.display_name())
                        .show_ui(ui, |ui| {
                            for sf in StartingForcePreset::ALL {
                                ui.selectable_value(&mut menu.starting_force, sf, sf.display_name());
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.label("经济倍率:");
                        for (mult, lbl) in [
                            (0.5_f32, "0.5x"),
                            (1.0, "1x"),
                            (1.5, "1.5x"),
                            (2.0, "2x"),
                            (3.0, "3x"),
                            (5.0, "5x"),
                        ] {
                            if ui
                                .selectable_label((menu.economy_multiplier - mult).abs() < 0.05, lbl)
                                .clicked()
                            {
                                menu.economy_multiplier = mult;
                            }
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut menu.skirmish_credits, 1000.0..=20000.0)
                            .step_by(500.0)
                            .text("初始资金"),
                    );
                    ui.checkbox(&mut menu.match_fog_enabled, "开启战争迷雾 (Line of Sight)");
                    ui.checkbox(&mut menu.shared_ally_vision, "开启友军视野共享 (Shared Vision)");
                    ui.checkbox(&mut menu.shared_ally_control, "开放友军单位控制权 (Shared Control)");
                });
            });

            ui.add_space(10.0);
            ui.separator();

            // BOTTOM SECTION: Left 10-Faction Roster Table | Right Room Chat / Log
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    let active_count = menu.slots.iter().filter(|s| s.active).count();
                    ui.strong(format!("参战阵营列表 ({active_count}/{MAX_FACTIONS})"));
                    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                        egui::Grid::new("room_slots_grid").striped(true).show(ui, |ui| {
                            ui.strong("位置");
                            ui.strong("队伍");
                            ui.strong("控制者");
                            ui.strong("外部脚本命令");
                            ui.strong("操作");
                            ui.end_row();

                            let mut remove_idx: Option<usize> = None;
                            for i in 0..MAX_FACTIONS {
                                if !menu.slots[i].active {
                                    continue;
                                }
                                let c4 = FactionId(i as u8).primary_color();
                                let col = Color32::from_rgb(
                                    (c4[0] * 255.0) as u8,
                                    (c4[1] * 255.0) as u8,
                                    (c4[2] * 255.0) as u8,
                                );
                                ui.colored_label(col, format!("■ P{}", i + 1));
                                let team_letter = (b'A' + (menu.slots[i].team % 10)) as char;
                                egui::ComboBox::from_id_salt(format!("rm_team_{i}"))
                                    .width(56.0)
                                    .selected_text(format!("队 {team_letter}"))
                                    .show_ui(ui, |ui| {
                                        for t in 0..10u8 {
                                            let ch = (b'A' + t) as char;
                                            ui.selectable_value(&mut menu.slots[i].team, t, format!("队 {ch}"));
                                        }
                                    });
                                let selected_bot_label = if menu.slots[i].profile == BotProfile::ExternalScript {
                                    menu.discovered_bots
                                        .iter()
                                        .find(|b| b.command == menu.slots[i].script_cmd)
                                        .map(|b| format!("🤖 外部: {}", b.name))
                                        .unwrap_or_else(|| "外部脚本 Bot (自定义)".to_string())
                                } else {
                                    menu.slots[i].profile.display_name().to_string()
                                };
                                egui::ComboBox::from_id_salt(format!("rm_bot_{i}"))
                                    .width(188.0)
                                    .selected_text(selected_bot_label)
                                    .show_ui(ui, |ui| {
                                        for b in BotProfile::ALL {
                                            if b == BotProfile::Human && i != 0 {
                                                continue;
                                            }
                                            ui.selectable_value(&mut menu.slots[i].profile, b, b.display_name());
                                        }
                                        if !menu.discovered_bots.is_empty() {
                                            ui.separator();
                                            for db in &menu.discovered_bots {
                                                let is_sel = menu.slots[i].profile
                                                    == BotProfile::ExternalScript
                                                    && menu.slots[i].script_cmd == db.command;
                                                if ui
                                                    .selectable_label(is_sel, format!("🤖 外部: {}", db.name))
                                                    .clicked()
                                                {
                                                    menu.slots[i].profile = BotProfile::ExternalScript;
                                                    menu.slots[i].script_cmd = db.command.clone();
                                                }
                                            }
                                        }
                                    });
                                if menu.slots[i].profile == BotProfile::ExternalScript {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut menu.slots[i].script_cmd)
                                            .desired_width(136.0),
                                    );
                                } else {
                                    ui.label("—");
                                }
                                if i == 0 {
                                    ui.label(RichText::new("房主").color(Color32::from_rgb(120, 210, 255)));
                                } else if active_count > 2 {
                                    if ui.button("✕ 移除").clicked() {
                                        remove_idx = Some(i);
                                    }
                                } else {
                                    ui.label("—");
                                }
                                ui.end_row();
                            }
                            if let Some(ri) = remove_idx {
                                menu.slots[ri].active = false;
                                menu.room_chat_log.push(format!("[房间] 已移除 P{}。", ri + 1));
                            }
                        });
                    });
                });

                cols[1].vertical(|ui| {
                    ui.strong("-- 房间聊天 / 日志 --");
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut menu.room_chat_input)
                                .hint_text("输入房间消息后回车...")
                                .desired_width(280.0),
                        );
                        if (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            || ui.button("发送").clicked()
                        {
                            let msg = menu.room_chat_input.trim().to_string();
                            if !msg.is_empty() {
                                menu.room_chat_log.push(format!("[房主] {msg}"));
                                menu.room_chat_input.clear();
                            }
                        }
                    });
                    egui::Frame::window(ui.style()).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(330.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                for line in &menu.room_chat_log {
                                    ui.label(line);
                                }
                            });
                    });
                });
            });
        });
}

/// Post-match Victory / Defeat dialog with full per-faction Battle Report & Continue Spectating option.
pub fn draw_match_over_report(
    ctx: &egui::Context,
    world: &SimWorld,
    menu: &mut MenuState,
    actions: &mut Vec<MenuAction>,
) {
    let show = menu.report_open
        || (world.match_outcome != MatchOutcome::Ongoing && !menu.match_end_dismissed);
    if !show {
        return;
    }

    let (title, title_col, subtitle) = match world.match_outcome {
        MatchOutcome::Victory { winning_team } => {
            let team_ch = (b'A' + (winning_team % 10)) as char;
            let player_won = world
                .human_faction
                .map_or(false, |hf| world.faction_teams[hf.0 as usize] == winning_team);
            if player_won {
                (
                    "🏆  战役胜利！",
                    Color32::from_rgb(96, 245, 130),
                    format!("队伍 {team_ch} 取得全面胜利！"),
                )
            } else {
                (
                    "⚔  对局结束",
                    Color32::from_rgb(245, 200, 80),
                    format!("队伍 {team_ch} 赢得本场对局胜利。"),
                )
            }
        }
        MatchOutcome::PlayerDefeated => (
            "💀  指挥部覆灭 (战败)",
            Color32::from_rgb(255, 96, 92),
            "你的所有生产建筑与建造单位已被摧毁。可选择继续观战或查看战后报表。".to_string(),
        ),
        MatchOutcome::Draw => (
            "⚖  两败俱伤 (平局)",
            Color32::from_rgb(200, 210, 225),
            "所有参战阵营均失去生产能力。".to_string(),
        ),
        MatchOutcome::Ongoing => (
            "📊  实时战况报表",
            Color32::from_rgb(130, 210, 255),
            "对局仍在进行中。".to_string(),
        ),
    };

    let secs = world.tick / 30;
    let mins = secs / 60;
    let rem_s = secs % 60;

    egui::Window::new("战后报表")
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .default_width(680.0)
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(title).size(26.0).strong().color(title_col));
                ui.label(
                    RichText::new(format!("{subtitle}  |  战斗时长: {mins:02}:{rem_s:02}"))
                        .size(13.0)
                        .color(Color32::from_rgb(185, 205, 225)),
                );
            });
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                egui::Grid::new("post_match_report_grid")
                    .striped(true)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        ui.strong("阵营");
                        ui.strong("队伍");
                        ui.strong("状态");
                        ui.strong("生产单位");
                        ui.strong("击杀数");
                        ui.strong("战损数");
                        ui.strong("造成伤害");
                        ui.strong("累计收入");
                        ui.strong("点防拦截");
                        ui.end_row();

                        for f in 0..MAX_FACTIONS {
                            let st = &world.faction_stats[f];
                            if !st.active {
                                continue;
                            }
                            let c4 = FactionId(f as u8).primary_color();
                            let col = Color32::from_rgb(
                                (c4[0] * 255.0) as u8,
                                (c4[1] * 255.0) as u8,
                                (c4[2] * 255.0) as u8,
                            );
                            let label = if world.human_faction == Some(FactionId(f as u8)) {
                                format!("■ P{} (玩家)", f + 1)
                            } else {
                                format!("■ P{} (AI)", f + 1)
                            };
                            ui.colored_label(col, label);
                            let team_ch = (b'A' + (world.faction_teams[f] % 10)) as char;
                            ui.label(format!("队 {team_ch}"));
                            if let Some(et) = st.eliminated_at_tick {
                                let es = et / 30;
                                ui.colored_label(
                                    Color32::from_rgb(235, 110, 100),
                                    format!("阵亡 {:02}:{:02}", es / 60, es % 60),
                                );
                            } else {
                                ui.colored_label(Color32::from_rgb(100, 235, 130), "存活");
                            }
                            ui.label(format!("{}", st.units_produced));
                            ui.label(format!("{}", st.units_killed));
                            ui.label(format!("{} / 建{}", st.units_lost, st.buildings_lost));
                            ui.label(format!("{:.0}", st.damage_dealt));
                            ui.label(format!("${:.0}", st.credits_earned));
                            ui.label(format!("{}", st.pd_intercepts));
                            ui.end_row();
                        }
                    });
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if world.match_outcome == MatchOutcome::Ongoing {
                    // Player is still alive — ONLY allow closing the live stats panel (NEVER unlock God View!)
                    if ui.button(RichText::new("✖ 关闭报表").size(14.0)).clicked() {
                        menu.report_open = false;
                    }
                } else {
                    if ui
                        .button(RichText::new("👁 继续观战 (上帝视野)").size(14.0))
                        .clicked()
                    {
                        menu.match_end_dismissed = true;
                        menu.report_open = false;
                        actions.push(MenuAction::ContinueSpectating);
                    }
                    if ui.button(RichText::new("🔄 再来一局").size(14.0)).clicked() {
                        menu.match_end_dismissed = false;
                        menu.report_open = false;
                        actions.push(MenuAction::RestartMatch);
                    }
                    if ui.button(RichText::new("⚙ 返回战役房间").size(14.0)).clicked() {
                        menu.match_end_dismissed = false;
                        menu.report_open = false;
                        actions.push(MenuAction::OpenMatchRoom);
                    }
                    if ui.button(RichText::new("🏠 返回主菜单").size(14.0)).clicked() {
                        menu.match_end_dismissed = false;
                        menu.report_open = false;
                        actions.push(MenuAction::ReturnToMainMenu);
                    }
                }
            });
        });
}
