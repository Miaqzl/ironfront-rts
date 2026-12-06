use egui::{Align2, Color32, RichText, Vec2 as EguiVec2};
use ironfront_sim::{ReplayPlayback, SimWorld};

use super::{MenuAction, MenuState, MenuSubPanel};

pub(super) fn draw_saves_window(
    ctx: &egui::Context,
    menu: &mut MenuState,
    in_game: bool,
    actions: &mut Vec<MenuAction>,
) {
    egui::Window::new("💾 存档与读档管理")
        .anchor(Align2::CENTER_CENTER, [40.0, 0.0])
        .resizable(false)
        .collapsible(false)
        .default_width(540.0)
        .show(ctx, |ui| {
            if in_game {
                ui.horizontal(|ui| {
                    ui.label("新存档名称:");
                    ui.add(
                        egui::TextEdit::singleline(&mut menu.save_name_input)
                            .desired_width(220.0)
                            .hint_text("例如: 决战前夕"),
                    );
                    if ui.button("💾 保存当前战局").clicked() {
                        let name = if menu.save_name_input.trim().is_empty() {
                            "快速存档".to_string()
                        } else {
                            menu.save_name_input.trim().to_string()
                        };
                        actions.push(MenuAction::SaveGame(name));
                    }
                });
                ui.separator();
            }

            if let Some(msg) = &menu.status_toast {
                ui.colored_label(Color32::from_rgb(100, 240, 140), msg);
            }

            ui.horizontal(|ui| {
                ui.strong(format!("本地存档列表 ({} 个)", menu.saved_games.len()));
                if ui.small_button("🔄 刷新").clicked() {
                    menu.refresh_saves_and_replays();
                }
            });

            if menu.saved_games.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("暂无本地存档。在对局中按 ESC 即可随时保存战局。").color(Color32::GRAY));
            } else {
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    egui::Grid::new("saves_list_grid")
                        .striped(true)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            ui.strong("存档名");
                            ui.strong("地图");
                            ui.strong("时长");
                            ui.strong("单位数");
                            ui.strong("操作");
                            ui.end_row();

                            for s in &menu.saved_games {
                                let secs = s.ticks / 30;
                                ui.label(&s.name);
                                ui.label(&s.map_label);
                                ui.label(format!("{:02}:{:02}", secs / 60, secs % 60));
                                ui.label(format!("{}", s.unit_or_cmd_count));
                                ui.horizontal(|ui| {
                                    if ui.button("📂 读取").clicked() {
                                        actions.push(MenuAction::LoadGame(s.path.clone()));
                                    }
                                    if ui
                                        .button(
                                            RichText::new("🗑")
                                                .color(Color32::from_rgb(240, 110, 100)),
                                        )
                                        .clicked()
                                    {
                                        actions.push(MenuAction::DeleteSave(s.path.clone()));
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });
            }

            ui.add_space(10.0);
            if ui.button("关闭").clicked() {
                menu.sub_panel = MenuSubPanel::None;
            }
        });
}

pub(super) fn draw_replays_window(
    ctx: &egui::Context,
    menu: &mut MenuState,
    in_game: bool,
    actions: &mut Vec<MenuAction>,
) {
    egui::Window::new("🎞 战斗录像回放影院")
        .anchor(Align2::CENTER_CENTER, [40.0, 0.0])
        .resizable(false)
        .collapsible(false)
        .default_width(560.0)
        .show(ctx, |ui| {
            if in_game {
                ui.horizontal(|ui| {
                    ui.label("录像名称:");
                    ui.add(
                        egui::TextEdit::singleline(&mut menu.save_name_input)
                            .desired_width(220.0)
                            .hint_text("例如: AI大战精华"),
                    );
                    if ui.button("🎞 导出当前对局录像").clicked() {
                        let name = if menu.save_name_input.trim().is_empty() {
                            "战斗录像".to_string()
                        } else {
                            menu.save_name_input.trim().to_string()
                        };
                        actions.push(MenuAction::SaveReplay(name));
                    }
                });
                ui.separator();
            }

            if let Some(msg) = &menu.status_toast {
                ui.colored_label(Color32::from_rgb(100, 240, 140), msg);
            }

            ui.horizontal(|ui| {
                ui.strong(format!("已保存录像 ({} 场)", menu.saved_replays.len()));
                if ui.small_button("🔄 刷新").clicked() {
                    menu.refresh_saves_and_replays();
                }
            });

            if menu.saved_replays.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("暂无录像文件。可在暂停菜单或战后报表中点击「保存本局录像」。")
                        .color(Color32::GRAY),
                );
            } else {
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    egui::Grid::new("replays_list_grid")
                        .striped(true)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            ui.strong("录像名");
                            ui.strong("地图");
                            ui.strong("总时长");
                            ui.strong("指令数");
                            ui.strong("操作");
                            ui.end_row();

                            for r in &menu.saved_replays {
                                let secs = r.ticks / 30;
                                ui.label(&r.name);
                                ui.label(&r.map_label);
                                ui.label(format!("{:02}:{:02}", secs / 60, secs % 60));
                                ui.label(format!("{}", r.unit_or_cmd_count));
                                ui.horizontal(|ui| {
                                    if ui.button("▶ 播放").clicked() {
                                        actions.push(MenuAction::WatchReplay(r.path.clone()));
                                    }
                                    if ui
                                        .button(
                                            RichText::new("🗑")
                                                .color(Color32::from_rgb(240, 110, 100)),
                                        )
                                        .clicked()
                                    {
                                        actions.push(MenuAction::DeleteReplay(r.path.clone()));
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });
            }

            ui.add_space(10.0);
            if ui.button("关闭").clicked() {
                menu.sub_panel = MenuSubPanel::None;
            }
        });
}

/// Sleek bottom-center playback bar shown while watching a Deterministic Replay!
pub fn draw_replay_bar(
    ctx: &egui::Context,
    world: &SimWorld,
    playback: &ReplayPlayback,
    paused: &mut bool,
    sim_speed: &mut f32,
    actions: &mut Vec<MenuAction>,
) {
    let cur_s = world.tick / 30;
    let tot_s = playback.replay.total_ticks / 30;
    let frac = playback.progress(world);

    egui::Area::new(egui::Id::new("replay_playback_bar"))
        .anchor(Align2::CENTER_BOTTOM, [0.0, -14.0])
        .show(ctx, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        Color32::from_rgb(255, 195, 70),
                        RichText::new(format!("🎞 回放: {}", playback.replay.name)).strong(),
                    );
                    if ui
                        .add_sized(
                            EguiVec2::new(34.0, 24.0),
                            egui::Button::new(if *paused { "▶" } else { "⏸" }),
                        )
                        .clicked()
                    {
                        *paused = !*paused;
                    }
                    for (spd, lbl) in [(1.0_f32, "1x"), (2.0, "2x"), (4.0, "4x"), (8.0, "8x")] {
                        if ui
                            .selectable_label((*sim_speed - spd).abs() < 0.1, lbl)
                            .clicked()
                        {
                            *sim_speed = spd;
                        }
                    }
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(180.0)
                            .text(format!(
                                "{:02}:{:02} / {:02}:{:02}{}",
                                cur_s / 60,
                                cur_s % 60,
                                tot_s / 60,
                                tot_s % 60,
                                if playback.is_finished(world) {
                                    " (已结束)"
                                } else {
                                    ""
                                }
                            )),
                    );
                    if ui.button("✖ 退出回放").clicked() {
                        actions.push(MenuAction::ExitReplay);
                    }
                });
            });
        });
}
