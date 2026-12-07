use egui::{Align2, Color32, RichText};
use ironfront_core::{FactionId, MAX_FACTIONS};
use ironfront_sim::{MatchOutcome, SimWorld};

use super::{MenuAction, MenuState};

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
                            } else if let Some(b) = world.bots[f].as_ref() {
                                let short: String = b.name().chars().take(18).collect();
                                format!("■ P{} ({short})", f + 1)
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

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            // Bot Developer Match Report Pack bar (HTML charts + Markdown/JSON summary + Replay + Bot Diagnostics)
            egui::Frame::none()
                .fill(Color32::from_rgb(24, 30, 23))
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(66, 82, 62)))
                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if let Some(dir) = &menu.last_report_dir {
                            ui.colored_label(
                                Color32::from_rgb(104, 240, 128),
                                format!("📦 对局数据包已就绪: {}", dir.display()),
                            );
                        } else {
                            ui.colored_label(
                                Color32::from_rgb(185, 200, 178),
                                "📦 导出 Bot 开发者战报包 (含 HTML 曲线 / summary.md / summary.json / 录像 / Bot 诊断):",
                            );
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(RichText::new("📦 导出/刷新战报包").size(13.0))
                            .clicked()
                        {
                            actions.push(MenuAction::ExportReportPack);
                        }
                        if let Some(html_p) = &menu.last_report_html {
                            if ui
                                .button(RichText::new("🌐 浏览器打开可视化战报").size(13.0))
                                .clicked()
                            {
                                actions.push(MenuAction::OpenPath(html_p.clone()));
                            }
                        }
                        if let Some(dir_p) = &menu.last_report_dir {
                            if ui
                                .button(RichText::new("📂 打开战报包文件夹 (发给开发者)").size(13.0))
                                .clicked()
                            {
                                actions.push(MenuAction::OpenPath(dir_p.clone()));
                            }
                        }
                    });
                });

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
                    if ui.button(RichText::new("🎞 保存本局录像").size(14.0)).clicked() {
                        actions.push(MenuAction::SaveReplay("战后录像".to_string()));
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
