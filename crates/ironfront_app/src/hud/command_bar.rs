use egui::{Align2, Color32, Pos2, Rect, RichText, Stroke, Vec2 as EguiVec2};
use ironfront_core::{FactionId, FlightState, MovementDomain, UnitDefId, UnitId};
use ironfront_data::{AbilityTargetMode, DataRegistry, HudAnchor, UserSettings};
use ironfront_sim::SimWorld;

use super::palette::{apply_anchor, HudPalette};
use super::HudAction;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_command_panel(
    ctx: &egui::Context,
    world: &SimWorld,
    registry: &DataRegistry,
    selected: &[UnitId],
    placing_building: Option<UnitDefId>,
    settings: &UserSettings,
    local_faction: FactionId,
    pal: &HudPalette,
    actions: &mut Vec<HudAction>,
) {
    let mm_sz = settings.minimap_size.max(204.0);
    // 4. Docked Right-Side Military Command Panel (directly underneath Minimap like Rusted Warfare!)
    if selected.is_empty() && placing_building.is_none() {
        return;
    }

    let top_offset = if settings.command_panel_anchor == settings.minimap_anchor
        && matches!(settings.minimap_anchor, HudAnchor::TopRight | HudAnchor::TopLeft)
    {
        mm_sz + 18.0
    } else {
        6.0
    };

    let panel_w = mm_sz + 8.0;
    let mut cmd_win = egui::Window::new("指挥面板")
        .resizable(false)
        .collapsible(false)
        .title_bar(settings.command_panel_anchor == HudAnchor::FreeDrag)
        .default_width(panel_w)
        .max_width(panel_w)
        .frame(pal.frame().inner_margin(egui::Margin::same(5.0)));
    cmd_win = apply_anchor(cmd_win, settings.command_panel_anchor, top_offset);

    cmd_win.show(ctx, |ui| {
        if let Some(bdef) = placing_building {
            let def = registry.get(bdef);
            egui::Frame::none()
                .fill(Color32::from_rgb(24, 38, 24))
                .stroke(Stroke::new(1.0_f32, pal.green))
                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                .show(ui, |ui| {
                    let req = if def.requires_resource_node {
                        " [必须放在绿色矿脉坑上]"
                    } else {
                        ""
                    };
                    ui.label(
                        RichText::new(format!(
                            "建造: {}{}\n左键放置/拖拽连建 | Shift连续 | 右键取消",
                            def.display_name, req
                        ))
                        .size(11.5)
                        .color(pal.green),
                    );
                });
            ui.add_space(4.0);
        }

        let Some(first_idx) = selected.first().and_then(|&id| world.units.resolve(id)) else {
            return;
        };
        let def_id = world.units.def_id[first_idx];
        let def = registry.get(def_id);
        let unit_fac = world.units.faction[first_idx];
        let is_controllable = world.can_control(local_faction, unit_fac);
        let is_ally = world.is_ally(local_faction, unit_fac);
        let rank_stars = "★".repeat(world.units.rank[first_idx] as usize);

        // Military Status Header Plate
        egui::Frame::none()
            .fill(pal.header)
            .stroke(Stroke::new(1.0_f32, pal.border_inner))
            .inner_margin(egui::Margin::symmetric(6.0, 5.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let rel_col = if unit_fac == local_faction {
                        pal.green
                    } else if is_ally {
                        pal.cyan
                    } else {
                        pal.red
                    };
                    let rel_tag = if unit_fac == local_faction {
                        ""
                    } else if is_ally {
                        "[友] "
                    } else {
                        "[敌] "
                    };
                    ui.colored_label(
                        rel_col,
                        RichText::new(format!(
                            "{rel_tag}{} ×{} {}",
                            def.display_name,
                            selected.len(),
                            rank_stars
                        ))
                        .size(13.0)
                        .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{:.0}/{:.0}",
                                world.units.hp[first_idx],
                                world.units.effective_max_hp(first_idx, def)
                            ))
                            .size(12.0)
                            .color(pal.text),
                        );
                    });
                });

                let extra_status = if def.domain == MovementDomain::Air {
                    match world.units.flight_state[first_idx] {
                        FlightState::Grounded => "停机待命",
                        FlightState::TakingOff => "起飞爬升",
                        FlightState::Airborne => "巡航高空",
                        FlightState::Landing => "降落中",
                    }
                } else if world.units.build_completion[first_idx] < 0.99 {
                    "施工中"
                } else {
                    ""
                };
                let max_sh = def.shield.as_ref().map_or(0.0, |s| s.max_shield);
                let w_info = def
                    .weapons
                    .first()
                    .map(|w| format!(" | 攻:{:.0} 射:{:.0}", w.damage, w.range))
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "P{} | 甲:{:.0}{} {} {}",
                        unit_fac.0 + 1,
                        def.armor,
                        if max_sh > 0.0 {
                            format!(" 盾:{:.0}/{:.0}", world.units.shield[first_idx], max_sh)
                        } else {
                            String::new()
                        },
                        w_info,
                        extra_status
                    ))
                    .size(11.0)
                    .color(pal.muted),
                );
            });

        // Under-construction progress bar
        let comp = world.units.build_completion[first_idx];
        if comp < 0.99 {
            ui.add_space(3.0);
            ui.add(
                egui::ProgressBar::new(comp)
                    .text(format!("建造进度: {:.0}%", comp * 100.0))
                    .fill(pal.amber),
            );
        }

        if !is_controllable {
            ui.add_space(4.0);
            ui.label(
                RichText::new(if is_ally {
                    "仅查看状态 (可在房间开启友军控制权)"
                } else {
                    "敌方单位侦察状态"
                })
                .size(11.0)
                .color(pal.muted),
            );
            return;
        }

        ui.add_space(4.0);
        let cell_w = ((panel_w - 16.0) * 0.5).max(88.0);
        let cell_sz = EguiVec2::new(cell_w, 38.0);
        let player_credits = world.credits(local_faction);

        // Combat Unit Tactical Orders Grid
        if !def.is_building {
            egui::Grid::new("unit_order_grid")
                .spacing([4.0, 4.0])
                .show(ui, |ui| {
                    if ui.add_sized(EguiVec2::new(cell_w, 28.0), egui::Button::new("⚔ 进军 (A)")).clicked() {
                        actions.push(HudAction::ArmAttackMove);
                    }
                    if ui.add_sized(EguiVec2::new(cell_w, 28.0), egui::Button::new("🔁 巡逻 (P)")).clicked() {
                        actions.push(HudAction::ArmPatrol);
                    }
                    ui.end_row();
                    if ui.add_sized(EguiVec2::new(cell_w, 28.0), egui::Button::new("🛡 固守 (H)")).clicked() {
                        actions.push(HudAction::HoldPosition);
                    }
                    if ui.add_sized(EguiVec2::new(cell_w, 28.0), egui::Button::new("⏹ 停止 (S)")).clicked() {
                        actions.push(HudAction::StopUnits);
                    }
                    ui.end_row();
                });
        }

        // Unit Active Abilities Grid (`[[abilities]]` in unit/mod TOML!)
        if !def.abilities.is_empty() && comp >= 0.99 {
            ui.add_space(4.0);
            let cd = world.units.ability_cd.get(first_idx).copied().unwrap_or(0.0);
            let buff_rem = world.units.buff_timer.get(first_idx).copied().unwrap_or(0.0);
            for ab in &def.abilities {
                let lbl = if cd > 0.1 {
                    format!("⏳ {} ({:.1}s)", ab.display_name, cd)
                } else if buff_rem > 0.1 {
                    format!("⚡ {} [生效 {:.1}s]", ab.display_name, buff_rem)
                } else {
                    format!("⚡ {}", ab.display_name)
                };
                let btn = egui::Button::new(
                    RichText::new(lbl)
                        .size(12.0)
                        .strong()
                        .color(if cd > 0.1 { pal.muted } else { pal.amber }),
                )
                .fill(if cd > 0.1 { pal.header } else { Color32::from_rgb(38, 44, 28) })
                .stroke(Stroke::new(
                    1.0_f32,
                    if cd > 0.1 { pal.border_inner } else { pal.amber },
                ));
                let resp = ui.add_enabled(
                    cd <= 0.1,
                    btn.min_size(EguiVec2::new(panel_w - 12.0, 28.0)),
                );
                if resp.clicked() {
                    actions.push(HudAction::CastAbility {
                        ability_id: ab.id.clone(),
                        point_target: ab.target_mode == AbilityTargetMode::PointTarget,
                    });
                }
                if !ab.description.is_empty() {
                    resp.on_hover_text(format!("{}\n冷却: {:.0}s", ab.description, ab.cooldown));
                }
            }
        }

        // Collect all selected controllable buildings & factories for multi-factory production & sell refund!
        let selected_indices: Vec<usize> = selected
            .iter()
            .filter_map(|&uid| world.units.resolve(uid))
            .filter(|&i| world.can_control(local_faction, world.units.faction[i]))
            .collect();

        // Production Grid (aggregates ALL selected capable factories + live `(N)` queue count + Right-click cancel!)
        let producible = registry.producible_ids(def_id);
        if !producible.is_empty() {
            ui.add_space(4.0);
            if def.is_building {
                // Show active production summary across selected factories
                let total_queued_all: usize = selected_indices
                    .iter()
                    .map(|&i| world.units.build_queue[i].len())
                    .sum();
                if let Some(&front_pid) = world.units.build_queue[first_idx].front() {
                    let pdef = registry.get(front_pid);
                    let frac = (world.units.build_progress[first_idx] / pdef.build_time.max(0.1))
                        .clamp(0.0, 1.0);
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!(
                                "生产: {} ({:.0}%) | 总队列 {}",
                                pdef.display_name,
                                frac * 100.0,
                                total_queued_all
                            ))
                            .fill(pal.cyan),
                    );
                    ui.add_space(3.0);
                }

                egui::Grid::new("prod_grid")
                    .spacing([4.0, 4.0])
                    .show(ui, |ui| {
                        for (i, &pid) in producible.iter().enumerate() {
                            let pdef = registry.get(pid);
                            // Sum queued count of `pid` across ALL selected factories!
                            let queued_cnt: usize = selected_indices
                                .iter()
                                .map(|&si| {
                                    world.units.build_queue[si]
                                        .iter()
                                        .filter(|&&q| q == pid)
                                        .count()
                                })
                                .sum();
                            // Highest active progress among selected factories currently building `pid`
                            let active_prog: Option<f32> = selected_indices
                                .iter()
                                .filter(|&&si| world.units.build_queue[si].front() == Some(&pid))
                                .map(|&si| {
                                    (world.units.build_progress[si] / pdef.build_time.max(0.1))
                                        .clamp(0.0, 1.0)
                                })
                                .fold(None, |acc, v| Some(acc.map_or(v, |a: f32| a.max(v))));

                            let affordable = player_credits >= pdef.cost;
                            let resp = draw_tactical_card(pal, 
                                ui,
                                cell_sz,
                                &pdef.display_name,
                                pdef.cost,
                                queued_cnt,
                                active_prog,
                                affordable,
                                None,
                            );
                            if resp.clicked() {
                                let count = if ui.input(|inp| inp.modifiers.shift) { 5 } else { 1 };
                                actions.push(HudAction::QueueUnitMulti { def_id: pid, count });
                            } else if resp.secondary_clicked() && queued_cnt > 0 {
                                actions.push(HudAction::CancelUnitMulti { def_id: pid });
                            }
                            resp.on_hover_text(format!(
                                "{} (${:.0} | {:.1}s)\n左键: +1 (多工厂自动均衡分配)\nShift+左键: +5\n右键: 取消 1 个并 100% 退款",
                                pdef.display_name, pdef.cost, pdef.build_time
                            ));
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
            } else if def.build_power > 0.0 {
                egui::Grid::new("build_grid")
                    .spacing([4.0, 4.0])
                    .show(ui, |ui| {
                        for (i, &bid) in producible.iter().enumerate() {
                            let bdef = registry.get(bid);
                            let affordable = player_credits >= bdef.cost;
                            let tag = if bdef.requires_resource_node {
                                Some("💎矿脉")
                            } else {
                                None
                            };
                            let resp = draw_tactical_card(pal, 
                                ui,
                                cell_sz,
                                &bdef.display_name,
                                bdef.cost,
                                0,
                                None,
                                affordable,
                                tag,
                            );
                            if resp.clicked() {
                                actions.push(HudAction::StartPlaceBuilding(bid));
                            }
                            resp.on_hover_text(format!(
                                "{} (${:.0}){}",
                                bdef.display_name,
                                bdef.cost,
                                if bdef.requires_resource_node {
                                    "\n必须建造在地图绿色战略矿脉坑上！"
                                } else {
                                    "\n左键放置 / 拖拽一字连建 / Shift连续摆放"
                                }
                            ));
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
            }
        }

        // Sell / Reclaim Building Footer (75% refund + 100% queue refund!)
        let mut total_sell_refund = 0.0f32;
        let mut building_cnt = 0usize;
        for &si in &selected_indices {
            let sdef = registry.get(world.units.def_id[si]);
            if sdef.is_building {
                building_cnt += 1;
                let rate = if world.units.build_completion[si] < 0.15 {
                    1.0
                } else {
                    0.75
                };
                total_sell_refund += sdef.cost * rate;
                for &qid in &world.units.build_queue[si] {
                    total_sell_refund += registry.get(qid).cost;
                }
            }
        }
        if building_cnt > 0 {
            ui.add_space(5.0);
            let sell_btn = egui::Button::new(
                RichText::new(format!(
                    "💰 出售/回收 ({building_cnt})  +${total_sell_refund:.0}"
                ))
                .size(12.0)
                .strong()
                .color(pal.amber),
            )
            .fill(Color32::from_rgb(48, 28, 22))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(148, 72, 52)));
            if ui
                .add_sized(EguiVec2::new(panel_w - 12.0, 28.0), sell_btn)
                .on_hover_text("拆除选中建筑并回收 75% 造价 + 100% 待产队列退款 (快捷键 Delete)")
                .clicked()
            {
                actions.push(HudAction::SellSelectedBuildings);
            }
        }
    });
}

fn draw_tactical_card(
    pal: &HudPalette,
    ui: &mut egui::Ui,
    size: EguiVec2,
    title: &str,
    cost: f32,
    queued_cnt: usize,
    active_progress: Option<f32>,
    affordable: bool,
    badge: Option<&str>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter();

    let bg = if resp.hovered() {
        pal.card_hover
    } else if queued_cnt > 0 {
        pal.card_queued
    } else {
        pal.card_bg
    };
    let border = if resp.hovered() {
        pal.amber
    } else if queued_cnt > 0 {
        pal.green
    } else {
        pal.border
    };

    painter.rect_filled(rect, 1.0, bg);
    painter.rect_stroke(rect, 1.0, Stroke::new(1.0_f32, border));

    // Active production progress fill along bottom edge (3px glowing cyan bar!)
    if let Some(frac) = active_progress {
        let bar_h = 3.5;
        let bar_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 1.0, rect.bottom() - bar_h - 1.0),
            EguiVec2::new((rect.width() - 2.0) * frac.clamp(0.04, 1.0), bar_h),
        );
        painter.rect_filled(bar_rect, 0.0, pal.cyan);
    }

    // Unit/Building title + Rusted-Warfare-style `(N)` queue count!
    let header_txt = if queued_cnt > 0 {
        format!("{title} ({queued_cnt})")
    } else {
        title.to_string()
    };
    let title_col = if queued_cnt > 0 {
        pal.green
    } else if affordable {
        pal.text
    } else {
        Color32::from_rgb(138, 132, 128)
    };
    painter.text(
        Pos2::new(rect.center().x, rect.top() + 12.0),
        Align2::CENTER_CENTER,
        header_txt,
        egui::FontId::proportional(11.8),
        title_col,
    );

    // Bottom cost + optional mineral tag
    let cost_txt = match badge {
        Some(b) => format!("${cost:.0} {b}"),
        None => format!("${cost:.0}"),
    };
    let cost_col = if affordable {
        pal.amber
    } else {
        pal.red
    };
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 10.5),
        Align2::CENTER_CENTER,
        cost_txt,
        egui::FontId::proportional(11.0),
        cost_col,
    );

    resp
}
