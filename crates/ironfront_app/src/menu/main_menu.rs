use egui::{Align2, Color32, RichText, Vec2 as EguiVec2};
use ironfront_data::{DataRegistry, UserSettings};

use super::settings::draw_sub_panel;
use super::{MenuAction, MenuState, MenuSubPanel};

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
        .fixed_size(EguiVec2::new(320.0, 520.0))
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
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let half = EguiVec2::new(140.0, 38.0);
                if ui
                    .add_sized(half, egui::Button::new(RichText::new("📂 读取存档").size(14.5)))
                    .clicked()
                {
                    menu.refresh_saves_and_replays();
                    menu.status_toast = None;
                    menu.sub_panel = MenuSubPanel::Saves;
                }
                if ui
                    .add_sized(half, egui::Button::new(RichText::new("🎞 录像回放").size(14.5)))
                    .clicked()
                {
                    menu.refresh_saves_and_replays();
                    menu.status_toast = None;
                    menu.sub_panel = MenuSubPanel::Replays;
                }
            });
            ui.add_space(6.0);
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

    draw_sub_panel(ctx, menu, settings, registry, false, actions);
}

pub fn draw_pause_overlay(
    ctx: &egui::Context,
    menu: &mut MenuState,
    settings: &mut UserSettings,
    registry: &DataRegistry,
    actions: &mut Vec<MenuAction>,
) {
    if menu.sub_panel != MenuSubPanel::None {
        draw_sub_panel(ctx, menu, settings, registry, true, actions);
        return;
    }

    egui::Window::new("游戏已暂停")
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .resizable(false)
        .collapsible(false)
        .fixed_size(EguiVec2::new(280.0, 355.0))
        .show(ctx, |ui| {
            let sz = EguiVec2::new(250.0, 36.0);
            ui.add_space(6.0);
            if ui.add_sized(sz, egui::Button::new("▶ 继续战斗")).clicked() {
                menu.pause_open = false;
                actions.push(MenuAction::ResumeGame);
            }
            ui.add_space(6.0);
            if ui.add_sized(sz, egui::Button::new("💾 存档 / 读档")).clicked() {
                menu.refresh_saves_and_replays();
                menu.status_toast = None;
                menu.sub_panel = MenuSubPanel::Saves;
            }
            ui.add_space(6.0);
            if ui.add_sized(sz, egui::Button::new("🎞 录像导出 / 回放")).clicked() {
                menu.refresh_saves_and_replays();
                menu.status_toast = None;
                menu.sub_panel = MenuSubPanel::Replays;
            }
            ui.add_space(6.0);
            if ui.add_sized(sz, egui::Button::new("⚙ 系统与键位设置")).clicked() {
                menu.sub_panel = MenuSubPanel::Settings;
            }
            ui.add_space(6.0);
            if ui.add_sized(sz, egui::Button::new("🏠 返回主界面")).clicked() {
                menu.pause_open = false;
                menu.sub_panel = MenuSubPanel::None;
                actions.push(MenuAction::ReturnToMainMenu);
            }
            ui.add_space(6.0);
            if ui.add_sized(sz, egui::Button::new("✖ 退出游戏")).clicked() {
                actions.push(MenuAction::ExitApp);
            }
        });
}

