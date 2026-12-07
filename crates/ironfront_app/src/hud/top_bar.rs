use egui::{Align2, Color32, RichText, Stroke, Vec2 as EguiVec2};
use ironfront_core::{FactionId, UnitId};
use ironfront_data::{DataRegistry, HudAnchor, ResourceKind, UserSettings};
use ironfront_sim::{BattleAlertKind, SimWorld};

use super::palette::HudPalette;
use super::{HudAction, HudState};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_top_and_resource_bars(
    ctx: &egui::Context,
    world: &SimWorld,
    registry: &DataRegistry,
    selected: &[UnitId],
    fog_perspective: Option<FactionId>,
    settings: &UserSettings,
    paused: bool,
    sim_speed: f32,
    fps: f32,
    local_faction: FactionId,
    pal: &HudPalette,
    state: &mut HudState,
    actions: &mut Vec<HudAction>,
) {
    // 1. Unified Top-Left Military Tactical Command Strip (cohesive dark olive-steel housing!)
    egui::Area::new(egui::Id::new("tl_corner_tools"))
        .anchor(Align2::LEFT_TOP, [6.0, 6.0])
        .show(ctx, |ui| {
            pal.frame()
                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ui
                            .add_sized(EguiVec2::new(30.0, 26.0), egui::Button::new("⚙"))
                            .on_hover_text("菜单与设置 (ESC)")
                            .clicked()
                        {
                            actions.push(HudAction::OpenMenu);
                        }
                        if ui
                            .add_sized(
                                EguiVec2::new(30.0, 26.0),
                                egui::Button::new(if paused { "▶" } else { "⏸" }),
                            )
                            .on_hover_text("暂停/继续 (Space)")
                            .clicked()
                        {
                            actions.push(HudAction::TogglePause);
                        }
                        let spd_lbl = if sim_speed > 1.5 { "⏩ 2x" } else { "▶ 1x" };
                        if ui
                            .add_sized(
                                EguiVec2::new(48.0, 26.0),
                                egui::Button::new(RichText::new(spd_lbl).size(12.0).color(
                                    if sim_speed > 1.5 { pal.amber } else { pal.text },
                                )),
                            )
                            .on_hover_text("切换 1x / 2x 仿真倍速")
                            .clicked()
                        {
                            actions.push(HudAction::SetSpeed(if sim_speed > 1.5 { 1.0 } else { 2.0 }));
                        }
                        let fog_icon = match fog_perspective {
                            None => "👁 全图",
                            Some(f) if f == local_faction => "👁 己方",
                            Some(_) => "👁 敌方",
                        };
                        if ui
                            .add_sized(EguiVec2::new(56.0, 26.0), egui::Button::new(fog_icon))
                            .on_hover_text("切换视野视角")
                            .clicked()
                        {
                            actions.push(HudAction::CycleFogPerspective);
                        }
                        if ui
                            .add_sized(EguiVec2::new(56.0, 26.0), egui::Button::new("📊 战报"))
                            .on_hover_text("打开实时/战后统计报表")
                            .clicked()
                        {
                            actions.push(HudAction::OpenBattleReport);
                        }
                        let fps_col = if fps >= 55.0 {
                            pal.green
                        } else if fps >= 30.0 {
                            pal.amber
                        } else {
                            pal.red
                        };
                        if ui
                            .add_sized(
                                EguiVec2::new(70.0, 26.0),
                                egui::Button::new(
                                    RichText::new(format!("{:.0} FPS", fps))
                                        .size(12.0)
                                        .strong()
                                        .color(fps_col),
                                ),
                            )
                            .on_hover_text("点击展开/收起性能监控、万级压测与 F9 Modder 工具")
                            .clicked()
                        {
                            state.show_debug_drawer = !state.show_debug_drawer;
                        }
                    });
                });

            if state.show_debug_drawer {
                ui.add_space(4.0);
                pal.frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "单位: {} | 弹药: {} | 点防拦截: {} | 仿真: {:.2}ms",
                            world.metrics.unit_count,
                            world.metrics.projectile_count,
                            world.metrics.interceptions_total,
                            world.metrics.last_tick_ms
                        ))
                        .size(12.0)
                        .color(pal.text),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("⚔ +1000").clicked() {
                            actions.push(HudAction::SpawnStressWave(500));
                        }
                        if ui.button("🔥 +5000").clicked() {
                            actions.push(HudAction::SpawnStressWave(2500));
                        }
                        if ui.button("💥 万级压测").clicked() {
                            actions.push(HudAction::SpawnStressWave(5000));
                        }
                        if ui.button("↺ 重置").clicked() {
                            actions.push(HudAction::ResetBattle);
                        }
                    });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(state.show_mount_gizmos, "🔧 F9 挂点调试")
                            .clicked()
                        {
                            actions.push(HudAction::ToggleMountGizmos);
                        }
                        if ui.button("🔄 热重载 TOML/特效/贴图").clicked() {
                            actions.push(HudAction::HotReloadAssets);
                        }
                    });
                });
            }
        });

    // 1b. Bottom-Left Military Battlefield Alert & Production Ticker (clickable to jump camera!)
    if !state.alerts.is_empty() && !state.show_mount_gizmos {
        egui::Area::new(egui::Id::new("bl_battle_alerts"))
            .anchor(Align2::LEFT_BOTTOM, [8.0, -10.0])
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for entry in &state.alerts {
                        let remain = (entry.max_age - entry.age).clamp(0.0, 1.0);
                        let alpha = (remain * 235.0) as u8;
                        let (stripe_col, txt_col) = match entry.kind {
                            BattleAlertKind::UnderAttack | BattleAlertKind::StructureLost => {
                                (pal.red, Color32::from_rgba_unmultiplied(255, 190, 180, alpha))
                            }
                            BattleAlertKind::BuildingCompleted => {
                                (pal.amber, Color32::from_rgba_unmultiplied(245, 224, 160, alpha))
                            }
                            BattleAlertKind::UnitProduced => {
                                (pal.green, Color32::from_rgba_unmultiplied(195, 240, 200, alpha))
                            }
                        };
                        let bg = Color32::from_rgba_unmultiplied(16, 20, 16, (alpha as f32 * 0.85) as u8);
                        let resp = egui::Frame::none()
                            .fill(bg)
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(64, 74, 58, alpha)))
                            .inner_margin(egui::Margin::symmetric(8.0, 3.5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (srect, _) = ui.allocate_exact_size(EguiVec2::new(3.0, 14.0), egui::Sense::hover());
                                    ui.painter().rect_filled(srect, 0.0, stripe_col);
                                    ui.label(RichText::new(&entry.message).size(12.5).color(txt_col));
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            actions.push(HudAction::JumpCameraTo(entry.pos));
                        }
                        if resp.hovered() {
                            resp.on_hover_text("点击立即定位视角 (或按 Tab 跳转最新警报)");
                        }
                    }
                });
            });
    }

    // Optional F9 Modder Mount-Point Gizmo Inspector Window
    if state.show_mount_gizmos {
        egui::Window::new("🔧 Modder 挂点与特效调试器 (F9)")
            .anchor(Align2::LEFT_BOTTOM, [8.0, -8.0])
            .resizable(false)
            .collapsible(false)
            .default_width(340.0)
            .frame(pal.frame())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::WHITE, "─ 前向轴");
                    ui.colored_label(Color32::from_rgb(255, 215, 40), "◆ 炮塔座");
                    ui.colored_label(Color32::from_rgb(255, 65, 55), "● 炮口");
                    ui.colored_label(Color32::from_rgb(55, 240, 255), "○ 发射器");
                    ui.colored_label(Color32::from_rgb(65, 250, 115), "■ 附件");
                });
                ui.horizontal(|ui| {
                    if ui.button("🔄 热重载 TOML / 特效 / 贴图").clicked() {
                        actions.push(HudAction::HotReloadAssets);
                    }
                    if ui.button("关闭 (F9)").clicked() {
                        actions.push(HudAction::ToggleMountGizmos);
                    }
                });
                ui.separator();
                if let Some(idx) = selected.first().and_then(|&uid| world.units.resolve(uid)) {
                    let def = registry.get(world.units.def_id[idx]);
                    ui.strong(format!(
                        "{} ({}) | visual_size: {:.1}",
                        def.display_name, def.id, def.visual_size
                    ));
                    egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                        for (wi, w) in def.weapons.iter().enumerate() {
                            ui.label(
                                RichText::new(format!(
                                    "◆ 武器#{wi} {} mount:[{:.1},{:.1}] recoil:{:.1}",
                                    w.name, w.mount_offset[0], w.mount_offset[1], w.recoil_distance
                                ))
                                .size(11.5)
                                .color(Color32::from_rgb(255, 220, 100)),
                            );
                        }
                        for em in &def.emitters {
                            ui.label(
                                RichText::new(format!(
                                    "○ 发射器 {} offset:[{:.1},{:.1}] -> {} ({:?})",
                                    em.name, em.offset[0], em.offset[1], em.effect, em.trigger
                                ))
                                .size(11.5)
                                .color(Color32::from_rgb(90, 235, 255)),
                            );
                        }
                        for att in &def.attachments {
                            ui.label(
                                RichText::new(format!(
                                    "■ 附件 {} offset:[{:.1},{:.1}] ({:?})",
                                    att.name, att.offset[0], att.offset[1], att.mode
                                ))
                                .size(11.5)
                                .color(Color32::from_rgb(100, 245, 130)),
                            );
                        }
                    });
                } else {
                    ui.label(
                        RichText::new("请点击选中任意单位或建筑以查看其挂载点坐标。").color(pal.muted),
                    );
                }
            });
    }

    // 2. Dynamic Multi-Resource Military LED Strip (renders `credits` + ANY Mod-defined Stockpile/Balance/Cap resources!)
    let mm_sz = settings.minimap_size.max(204.0);
    let credits_offset_x = if settings.minimap_anchor == HudAnchor::TopRight {
        -(mm_sz + 20.0)
    } else {
        -8.0
    };
    let pf_idx = local_faction.0 as usize;
    egui::Area::new(egui::Id::new("credits_badge"))
        .anchor(Align2::RIGHT_TOP, [credits_offset_x, 6.0])
        .show(ctx, |ui| {
            pal.frame()
                .fill(pal.header)
                .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for (slot, rdef) in registry.resources.iter().enumerate() {
                            let base_col = Color32::from_rgb(rdef.color[0], rdef.color[1], rdef.color[2]);
                            let (txt, col) = match rdef.kind {
                                ResourceKind::Stockpile => {
                                    let amt = world.resource_amount(local_faction, slot);
                                    let rate = if slot == 0 {
                                        world.income(local_faction)
                                    } else {
                                        world.faction_resource_rates[pf_idx][slot]
                                    };
                                    let sign = if rate >= 0.0 { "+" } else { "" };
                                    (
                                        format!("{}{:.0}{} ({}{:.0})", rdef.prefix, amt, rdef.suffix, sign, rate),
                                        base_col,
                                    )
                                }
                                ResourceKind::Balance => {
                                    let net = world.faction_resource_rates[pf_idx][slot];
                                    let sign = if net >= 0.0 { "+" } else { "" };
                                    if net < -0.01 {
                                        (
                                            format!("{} {}{:.0}{} (低效!)", rdef.display_name, sign, net, rdef.suffix),
                                            pal.red,
                                        )
                                    } else {
                                        (
                                            format!("{} {}{:.0}{}", rdef.display_name, sign, net, rdef.suffix),
                                            base_col,
                                        )
                                    }
                                }
                                ResourceKind::Cap => {
                                    let used = world.faction_resource_rates[pf_idx][slot];
                                    let cap = world.faction_resource_caps[pf_idx][slot];
                                    let col = if used >= cap && cap > 0.0 { pal.red } else { base_col };
                                    (
                                        format!("{} {:.0}/{:.0}{}", rdef.display_name, used, cap, rdef.suffix),
                                        col,
                                    )
                                }
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(txt)
                                        .size(if slot == 0 { 16.0 } else { 13.5 })
                                        .strong()
                                        .color(col),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        }
                    });
                });
        });

}
