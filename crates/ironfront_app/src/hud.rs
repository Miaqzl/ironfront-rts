use egui::{Align2, Color32, Pos2, Rect, RichText, Stroke, Vec2 as EguiVec2};
use glam::Vec2;
use ironfront_core::{FactionId, FlightState, MovementDomain, TerrainType, UnitDefId, UnitId};
use ironfront_data::{DataRegistry, HudAnchor, UserSettings};
use ironfront_render::Camera2D;
use ironfront_sim::SimWorld;

pub enum HudAction {
    TogglePause,
    OpenMenu,
    OpenBattleReport,
    ToggleMountGizmos,
    HotReloadAssets,
    SetSpeed(f32),
    CycleFogPerspective,
    ArmPatrol,
    HoldPosition,
    ArmAttackMove,
    StopUnits,
    QueueUnit {
        factory: UnitId,
        def_id: UnitDefId,
        count: u16,
    },
    StartPlaceBuilding(UnitDefId),
    SpawnStressWave(usize),
    ResetBattle,
}

#[derive(Default)]
pub struct HudState {
    pub minimap_tex: Option<egui::TextureHandle>,
    pub show_debug_drawer: bool,
    pub show_mount_gizmos: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_hud(
    ctx: &egui::Context,
    world: &SimWorld,
    registry: &DataRegistry,
    camera: &mut Camera2D,
    selected: &[UnitId],
    placing_building: Option<UnitDefId>,
    fog_perspective: Option<FactionId>,
    settings: &UserSettings,
    paused: bool,
    sim_speed: f32,
    fps: f32,
    state: &mut HudState,
    actions: &mut Vec<HudAction>,
) {
    // 1. Minimal Rusted-Warfare-style Top-Left Gear + Optional Collapsible Debug/Stress Pill
    egui::Area::new(egui::Id::new("tl_corner_tools"))
        .anchor(Align2::LEFT_TOP, [8.0, 8.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_sized(EguiVec2::new(34.0, 30.0), egui::Button::new("⚙"))
                    .on_hover_text("菜单与设置 (ESC)")
                    .clicked()
                {
                    actions.push(HudAction::OpenMenu);
                }
                if ui
                    .add_sized(
                        EguiVec2::new(34.0, 30.0),
                        egui::Button::new(if paused { "▶" } else { "⏸" }),
                    )
                    .on_hover_text("暂停/继续 (Space)")
                    .clicked()
                {
                    actions.push(HudAction::TogglePause);
                }
                if ui
                    .selectable_label((sim_speed - 2.0).abs() < 0.1, "2x")
                    .on_hover_text("切换 1x / 2x 倍速")
                    .clicked()
                {
                    actions.push(HudAction::SetSpeed(if sim_speed > 1.5 { 1.0 } else { 2.0 }));
                }
                let fog_icon = match fog_perspective {
                    None => "👁 全图",
                    Some(f) if f == FactionId::PLAYER => "👁 己方",
                    Some(_) => "👁 敌方",
                };
                if ui.button(fog_icon).clicked() {
                    actions.push(HudAction::CycleFogPerspective);
                }
                if ui
                    .selectable_label(state.show_debug_drawer, format!("⚡ {:.0} FPS", fps))
                    .on_hover_text("展开/收起性能监控与万级压测工具")
                    .clicked()
                {
                    state.show_debug_drawer = !state.show_debug_drawer;
                }
                if ui
                    .button("📊 战报")
                    .on_hover_text("打开实时/战后统计报表")
                    .clicked()
                {
                    actions.push(HudAction::OpenBattleReport);
                }
            });

            if state.show_debug_drawer {
                egui::Frame::window(ui.style()).show(ui, |ui| {
                    ui.label(format!(
                        "单位: {} | 弹药: {} | 点防拦截: {} | 仿真: {:.2}ms",
                        world.metrics.unit_count,
                        world.metrics.projectile_count,
                        world.metrics.interceptions_total,
                        world.metrics.last_tick_ms
                    ));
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

    // Optional F9 Modder Mount-Point Gizmo Inspector Window
    if state.show_mount_gizmos {
        egui::Window::new("🔧 Modder 挂点与特效调试器 (F9)")
            .anchor(Align2::LEFT_BOTTOM, [8.0, -8.0])
            .resizable(false)
            .collapsible(false)
            .default_width(340.0)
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
                    ui.strong(format!("{} ({}) | visual_size: {:.1}", def.display_name, def.id, def.visual_size));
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
                    ui.label(RichText::new("请点击选中任意单位或建筑以查看其挂载点坐标。").color(Color32::GRAY));
                }
            });
    }

    // 2. Crisp Green Credits Badge (Rusted-Warfare style, positioned cleanly left of top-right minimap!)
    let mm_sz = settings.minimap_size;
    let credits_offset_x = if settings.minimap_anchor == HudAnchor::TopRight {
        -(mm_sz + 24.0)
    } else {
        -12.0
    };
    egui::Area::new(egui::Id::new("credits_badge"))
        .anchor(Align2::RIGHT_TOP, [credits_offset_x, 8.0])
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(16, 22, 28, 215))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 86, 68)))
                .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                .rounding(2.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "${:.0} (+{:.0})",
                                world.credits(FactionId::PLAYER),
                                world.income(FactionId::PLAYER)
                            ))
                            .size(16.0)
                            .strong()
                            .color(Color32::from_rgb(72, 232, 88)),
                        )
                        .wrap_mode(egui::TextWrapMode::Extend),
                    );
                });
        });

    // 3. Tactical Minimap (default Top-Right like Rusted Warfare, customizable to any corner or FreeDrag!)
    let mut mm_win = egui::Window::new("战术小地图")
        .resizable(false)
        .collapsible(false)
        .title_bar(settings.minimap_anchor == HudAnchor::FreeDrag)
        .frame(
            egui::Frame::window(&ctx.style())
                .inner_margin(egui::Margin::same(4.0)),
        );
    mm_win = apply_anchor(mm_win, settings.minimap_anchor, 8.0);
    mm_win.show(ctx, |ui| {
        let tex = state.minimap_tex.get_or_insert_with(|| {
            let w = world.map.width;
            let h = world.map.height;
            let mut pixels = Vec::with_capacity(w * h);
            for &t in &world.map.tiles {
                let c = match t {
                    TerrainType::Grass => Color32::from_rgb(56, 98, 48),
                    TerrainType::Dirt => Color32::from_rgb(96, 76, 54),
                    TerrainType::Sand => Color32::from_rgb(176, 154, 104),
                    TerrainType::Snow => Color32::from_rgb(198, 212, 226),
                    TerrainType::ShallowWater => Color32::from_rgb(34, 102, 134),
                    TerrainType::DeepWater => Color32::from_rgb(15, 46, 82),
                    TerrainType::Cliff => Color32::from_rgb(76, 60, 48),
                    TerrainType::HighlandGrass => Color32::from_rgb(82, 126, 68),
                    TerrainType::HighlandSnow => Color32::from_rgb(220, 232, 244),
                    TerrainType::Ramp => Color32::from_rgb(122, 108, 86),
                };
                pixels.push(c);
            }
            let img = egui::ColorImage {
                size: [w, h],
                pixels,
            };
            ctx.load_texture("minimap_terrain", img, egui::TextureOptions::NEAREST)
        });

        let map_px = EguiVec2::splat(mm_sz);
        let (rect, resp) = ui.allocate_exact_size(map_px, egui::Sense::click_and_drag());
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );

        let ww = world.map.world_width();
        let wh = world.map.world_height();
        let painter = ui.painter();

        let stride = (world.units.alive_count / 3000).max(1);
        for idx in (0..world.units.len()).step_by(stride) {
            if !world.units.alive[idx] {
                continue;
            }
            let p = world.units.pos[idx];
            if let Some(vf) = fog_perspective {
                if !world.is_ally(world.units.faction[idx], vf) && !world.fog.is_visible(vf, p) {
                    continue;
                }
            }
            let sx = rect.left() + (p.x / ww) * rect.width();
            let sy = rect.top() + (p.y / wh) * rect.height();
            let c4 = world.units.faction[idx].primary_color();
            let col = Color32::from_rgb(
                (c4[0] * 255.0) as u8,
                (c4[1] * 255.0) as u8,
                (c4[2] * 255.0) as u8,
            );
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(sx, sy), EguiVec2::splat(2.4)),
                0.0,
                col,
            );
        }

        let (vmin, vmax) = camera.visible_bounds(0.0);
        let cr = Rect::from_min_max(
            Pos2::new(
                rect.left() + (vmin.x / ww).clamp(0.0, 1.0) * rect.width(),
                rect.top() + (vmin.y / wh).clamp(0.0, 1.0) * rect.height(),
            ),
            Pos2::new(
                rect.left() + (vmax.x / ww).clamp(0.0, 1.0) * rect.width(),
                rect.top() + (vmax.y / wh).clamp(0.0, 1.0) * rect.height(),
            ),
        );
        painter.rect_stroke(cr, 0.0, Stroke::new(1.2_f32, Color32::WHITE));

        if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some() {
            let p = resp.interact_pointer_pos().unwrap();
            let u = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            camera.pos = Vec2::new(u * ww, v * wh);
        }
    });

    // 4. Compact Rusted-Warfare-Style 2-Column Sidebar Command Grid (directly beneath minimap when TopRight!)
    if selected.is_empty() && placing_building.is_none() {
        return;
    }

    let top_offset = if settings.command_panel_anchor == settings.minimap_anchor
        && matches!(settings.minimap_anchor, HudAnchor::TopRight | HudAnchor::TopLeft)
    {
        mm_sz + 22.0
    } else {
        8.0
    };

    let mut cmd_win = egui::Window::new("指挥面板")
        .resizable(false)
        .collapsible(false)
        .title_bar(settings.command_panel_anchor == HudAnchor::FreeDrag)
        .default_width(mm_sz.max(204.0));
    cmd_win = apply_anchor(cmd_win, settings.command_panel_anchor, top_offset);

    cmd_win.show(ctx, |ui| {
        if let Some(bdef) = placing_building {
            let def = registry.get(bdef);
            ui.colored_label(
                Color32::from_rgb(95, 240, 110),
                format!("建造: {} (单击/拖拽一字连建 | Shift连续放置 | 右键取消)", def.display_name),
            );
            ui.separator();
        }

        let Some(first_idx) = selected.first().and_then(|&id| world.units.resolve(id)) else {
            return;
        };
        let def_id = world.units.def_id[first_idx];
        let def = registry.get(def_id);
        let unit_fac = world.units.faction[first_idx];
        let is_controllable = world.can_control(FactionId::PLAYER, unit_fac);
        let is_ally = world.is_ally(FactionId::PLAYER, unit_fac);
        let rank_stars = "★".repeat(world.units.rank[first_idx] as usize);

        // Compact 2-cell Header (Unit Name xN | HP/MaxHP) + Faction Tag for inspecting Allies/Enemies!
        ui.horizontal(|ui| {
            let rel_col = if unit_fac == FactionId::PLAYER {
                Color32::from_rgb(110, 235, 130)
            } else if is_ally {
                Color32::from_rgb(90, 210, 255)
            } else {
                Color32::from_rgb(255, 105, 95)
            };
            let rel_tag = if unit_fac == FactionId::PLAYER {
                ""
            } else if is_ally {
                "[友军] "
            } else {
                "[敌军] "
            };
            ui.colored_label(
                rel_col,
                RichText::new(format!("{rel_tag}{} x{} {}", def.display_name, selected.len(), rank_stars))
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.0}/{:.0}",
                        world.units.hp[first_idx],
                        world.units.effective_max_hp(first_idx, def)
                    ))
                    .color(Color32::from_rgb(160, 220, 170)),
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
            .map(|w| format!(" | 攻:{:.0} 射程:{:.0}", w.damage, w.range))
            .unwrap_or_default();
        ui.label(
            RichText::new(format!(
                "P{} | 护甲:{:.0}{} {} {}",
                unit_fac.0 + 1,
                def.armor,
                if max_sh > 0.0 {
                    format!(" 护盾:{:.0}/{:.0}", world.units.shield[first_idx], max_sh)
                } else {
                    String::new()
                },
                w_info,
                extra_status
            ))
            .size(11.5)
            .color(Color32::from_rgb(150, 185, 210)),
        );

        // Under-construction progress bar in Sidebar HUD
        let comp = world.units.build_completion[first_idx];
        if comp < 0.99 {
            ui.add(
                egui::ProgressBar::new(comp)
                    .text(format!("建造进度: {:.0}%", comp * 100.0))
                    .fill(Color32::from_rgb(230, 185, 50)),
            );
        }

        // Only show command / production / build buttons if the player has control over this unit!
        if !is_controllable {
            ui.label(
                RichText::new(if is_ally {
                    "仅查看状态 (可在房间开启友军控制权)"
                } else {
                    "敌方单位侦察状态"
                })
                .size(11.0)
                .color(Color32::GRAY),
            );
            return;
        }

        ui.separator();
        let cell_w = ((mm_sz.max(204.0) - 18.0) * 0.5).max(88.0);
        let cell_sz = EguiVec2::new(cell_w, 34.0);

        if !def.is_building {
            egui::Grid::new("unit_order_grid")
                .spacing([4.0, 4.0])
                .show(ui, |ui| {
                    if ui.add_sized(cell_sz, egui::Button::new("P 设置巡逻")).clicked() {
                        actions.push(HudAction::ArmPatrol);
                    }
                    if ui.add_sized(cell_sz, egui::Button::new("H 原地警戒")).clicked() {
                        actions.push(HudAction::HoldPosition);
                    }
                    ui.end_row();
                    if ui.add_sized(cell_sz, egui::Button::new("Q 攻击移动")).clicked() {
                        actions.push(HudAction::ArmAttackMove);
                    }
                    if ui.add_sized(cell_sz, egui::Button::new("X 停止")).clicked() {
                        actions.push(HudAction::StopUnits);
                    }
                    ui.end_row();
                });
        }

        let producible = registry.producible_ids(def_id);
        if !producible.is_empty() {
            ui.add_space(4.0);
            if def.is_building {
                if let Some(&front_pid) = world.units.build_queue[first_idx].front() {
                    let pdef = registry.get(front_pid);
                    let frac = (world.units.build_progress[first_idx] / pdef.build_time.max(0.1))
                        .clamp(0.0, 1.0);
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!(
                                "生产中: {} ({:.0}%) | 队列 {}",
                                pdef.display_name,
                                frac * 100.0,
                                world.units.build_queue[first_idx].len()
                            ))
                            .fill(Color32::from_rgb(45, 195, 235)),
                    );
                }
                egui::Grid::new("prod_grid")
                    .spacing([4.0, 4.0])
                    .show(ui, |ui| {
                        for (i, &pid) in producible.iter().enumerate() {
                            let pdef = registry.get(pid);
                            let label = format!("{}\n${:.0}", pdef.display_name, pdef.cost);
                            if ui.add_sized(cell_sz, egui::Button::new(label)).clicked() {
                                let count = if ui.input(|inp| inp.modifiers.shift) { 5 } else { 1 };
                                actions.push(HudAction::QueueUnit {
                                    factory: selected[0],
                                    def_id: pid,
                                    count,
                                });
                            }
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
                            let label = format!("{}\n${:.0}", bdef.display_name, bdef.cost);
                            if ui.add_sized(cell_sz, egui::Button::new(label)).clicked() {
                                actions.push(HudAction::StartPlaceBuilding(bid));
                            }
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
            }
        }
    });
}

fn apply_anchor(win: egui::Window<'_>, anchor: HudAnchor, top_y: f32) -> egui::Window<'_> {
    match anchor {
        HudAnchor::BottomLeft => win.anchor(Align2::LEFT_BOTTOM, [8.0, -8.0]),
        HudAnchor::BottomRight => win.anchor(Align2::RIGHT_BOTTOM, [-8.0, -8.0]),
        HudAnchor::TopLeft => win.anchor(Align2::LEFT_TOP, [8.0, top_y]),
        HudAnchor::TopRight => win.anchor(Align2::RIGHT_TOP, [-8.0, top_y]),
        HudAnchor::FreeDrag => win.movable(true),
    }
}
