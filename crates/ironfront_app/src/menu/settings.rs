use egui::{Align2, Color32, RichText};
use ironfront_data::{
    AttackRangeMode, DataRegistry, FrameRateMode, HudAnchor, MousePanMode, UserSettings,
};

use super::saves_replays::{draw_replays_window, draw_saves_window};
use super::{MenuAction, MenuState, MenuSubPanel, RebindTarget, SettingsTab};

pub(super) fn draw_sub_panel(
    ctx: &egui::Context,
    menu: &mut MenuState,
    settings: &mut UserSettings,
    registry: &DataRegistry,
    in_game: bool,
    actions: &mut Vec<MenuAction>,
) {
    match menu.sub_panel {
        MenuSubPanel::None => {}
        MenuSubPanel::Saves => draw_saves_window(ctx, menu, in_game, actions),
        MenuSubPanel::Replays => draw_replays_window(ctx, menu, in_game, actions),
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
