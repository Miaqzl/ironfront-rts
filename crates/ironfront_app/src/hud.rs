use std::collections::VecDeque;

use egui::{Align2, Color32, Pos2, Rect, RichText, Stroke, Vec2 as EguiVec2};
use glam::Vec2;
use ironfront_core::{FactionId, FlightState, MovementDomain, TerrainType, UnitDefId, UnitId};
use ironfront_data::{
    AbilityTargetMode, DataRegistry, HudAnchor, ResourceKind, UiPanelAnchor, UiWidgetKind,
    UserSettings,
};
use ironfront_render::Camera2D;
use ironfront_sim::{BattleAlert, BattleAlertKind, ModCustomAlert, SimWorld, FOG_EXPLORED};

// Cohesive Modern Military Command Console Palette (Olive-Gunmetal Matte Steel)
const MIL_BG: Color32 = Color32::from_rgb(18, 22, 18);
const MIL_HEADER: Color32 = Color32::from_rgb(13, 16, 13);
const MIL_BORDER: Color32 = Color32::from_rgb(76, 88, 70);
const MIL_BORDER_INNER: Color32 = Color32::from_rgb(46, 54, 42);
const MIL_CARD_BG: Color32 = Color32::from_rgb(29, 35, 27);
const MIL_CARD_HOVER: Color32 = Color32::from_rgb(44, 53, 39);
const MIL_CARD_QUEUED: Color32 = Color32::from_rgb(36, 54, 34);
const MIL_TEXT: Color32 = Color32::from_rgb(220, 226, 212);
const MIL_MUTED: Color32 = Color32::from_rgb(154, 166, 146);
const MIL_GREEN: Color32 = Color32::from_rgb(98, 242, 118);
const MIL_AMBER: Color32 = Color32::from_rgb(242, 194, 68);
const MIL_RED: Color32 = Color32::from_rgb(242, 86, 74);
const MIL_CYAN: Color32 = Color32::from_rgb(84, 214, 238);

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
    /// Load-balanced multi-factory production queue (distributes across ALL selected capable factories!).
    QueueUnitMulti {
        def_id: UnitDefId,
        count: u16,
    },
    /// Cancel 1 queued unit across selected factories and refund 100% cost!
    CancelUnitMulti {
        def_id: UnitDefId,
    },
    /// Sell / reclaim all selected controllable buildings for 75% refund (100% if blueprint).
    SellSelectedBuildings,
    /// Jump camera directly to a world coordinate (e.g. clicking a battlefield alert).
    JumpCameraTo(Vec2),
    /// Cast a data-driven or scripted unit active ability (`[[abilities]]`).
    CastAbility {
        ability_id: String,
        point_target: bool,
    },
    /// Trigger a declarative Mod custom UI button action (`ui/panels/*.toml` -> Rhai `on_ui_action`).
    ModUiAction {
        panel_id: String,
        action_id: String,
        point_target: bool,
    },
    StartPlaceBuilding(UnitDefId),
    SpawnStressWave(usize),
    ResetBattle,
}

#[derive(Debug, Clone)]
pub struct HudAlertEntry {
    pub kind: BattleAlertKind,
    pub pos: Vec2,
    pub message: String,
    pub age: f32,
    pub max_age: f32,
}

#[derive(Default)]
pub struct HudState {
    pub minimap_tex: Option<egui::TextureHandle>,
    pub show_debug_drawer: bool,
    pub show_mount_gizmos: bool,
    pub alerts: VecDeque<HudAlertEntry>,
    pub last_alert_pos: Option<Vec2>,
}

impl HudState {
    pub fn ingest_custom_alerts(
        &mut self,
        custom_alerts: &[ModCustomAlert],
        player_faction: FactionId,
    ) {
        for ca in custom_alerts {
            if ca.faction != player_faction {
                continue;
            }
            self.last_alert_pos = Some(ca.pos);
            self.alerts.push_back(HudAlertEntry {
                kind: BattleAlertKind::BuildingCompleted,
                pos: ca.pos,
                message: ca.message.clone(),
                age: 0.0,
                max_age: 7.0,
            });
            while self.alerts.len() > 6 {
                self.alerts.pop_front();
            }
        }
    }

    pub fn ingest_alerts(
        &mut self,
        sim_alerts: &[BattleAlert],
        registry: &DataRegistry,
        player_faction: FactionId,
        dt: f32,
    ) {
        for a in &mut self.alerts {
            a.age += dt;
        }
        while self.alerts.front().is_some_and(|a| a.age >= a.max_age) {
            self.alerts.pop_front();
        }
        for &ev in sim_alerts {
            if ev.faction != player_faction {
                continue;
            }
            let def = registry.get(ev.def_id);
            let (msg, max_age) = match ev.kind {
                BattleAlertKind::UnderAttack => (
                    format!("⚠ 警报: {} 遭遇敌军攻击!", def.display_name),
                    7.0,
                ),
                BattleAlertKind::StructureLost => (
                    format!("✖ 战损: {} 已被摧毁!", def.display_name),
                    8.0,
                ),
                BattleAlertKind::BuildingCompleted => (
                    format!("✔ 建造完工: {}", def.display_name),
                    5.5,
                ),
                BattleAlertKind::UnitProduced => (
                    format!("✔ 单位已生产: {} (x1)", def.display_name),
                    4.5,
                ),
            };
            if matches!(
                ev.kind,
                BattleAlertKind::UnderAttack | BattleAlertKind::StructureLost
            ) || self.last_alert_pos.is_none()
            {
                self.last_alert_pos = Some(ev.pos);
            }
            // Merge rapid identical UnitProduced messages into `(xN)` like Rusted Warfare!
            if ev.kind == BattleAlertKind::UnitProduced {
                if let Some(last) = self.alerts.back_mut() {
                    let prefix = format!("✔ 单位已生产: {} (x", def.display_name);
                    if last.kind == BattleAlertKind::UnitProduced
                        && last.age < 2.5
                        && last.message.starts_with(&prefix)
                    {
                        let n: u32 = last.message[prefix.len()..]
                            .trim_end_matches(')')
                            .parse()
                            .unwrap_or(1);
                        last.message = format!("{prefix}{})", n + 1);
                        last.age = 0.0;
                        last.pos = ev.pos;
                        continue;
                    }
                }
            }
            self.alerts.push_back(HudAlertEntry {
                kind: ev.kind,
                pos: ev.pos,
                message: msg,
                age: 0.0,
                max_age,
            });
            while self.alerts.len() > 6 {
                self.alerts.pop_front();
            }
        }
    }
}

fn military_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(MIL_BG)
        .stroke(Stroke::new(1.5_f32, MIL_BORDER))
        .rounding(egui::Rounding::same(1.0))
        .inner_margin(egui::Margin::same(5.0))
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
    // 1. Unified Top-Left Military Tactical Command Strip (cohesive dark olive-steel housing!)
    egui::Area::new(egui::Id::new("tl_corner_tools"))
        .anchor(Align2::LEFT_TOP, [6.0, 6.0])
        .show(ctx, |ui| {
            military_frame()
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
                                    if sim_speed > 1.5 { MIL_AMBER } else { MIL_TEXT },
                                )),
                            )
                            .on_hover_text("切换 1x / 2x 仿真倍速")
                            .clicked()
                        {
                            actions.push(HudAction::SetSpeed(if sim_speed > 1.5 { 1.0 } else { 2.0 }));
                        }
                        let fog_icon = match fog_perspective {
                            None => "👁 全图",
                            Some(f) if f == FactionId::PLAYER => "👁 己方",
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
                            MIL_GREEN
                        } else if fps >= 30.0 {
                            MIL_AMBER
                        } else {
                            MIL_RED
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
                military_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "单位: {} | 弹药: {} | 点防拦截: {} | 仿真: {:.2}ms",
                            world.metrics.unit_count,
                            world.metrics.projectile_count,
                            world.metrics.interceptions_total,
                            world.metrics.last_tick_ms
                        ))
                        .size(12.0)
                        .color(MIL_TEXT),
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
                                (MIL_RED, Color32::from_rgba_unmultiplied(255, 190, 180, alpha))
                            }
                            BattleAlertKind::BuildingCompleted => {
                                (MIL_AMBER, Color32::from_rgba_unmultiplied(245, 224, 160, alpha))
                            }
                            BattleAlertKind::UnitProduced => {
                                (MIL_GREEN, Color32::from_rgba_unmultiplied(195, 240, 200, alpha))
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
            .frame(military_frame())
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
                        RichText::new("请点击选中任意单位或建筑以查看其挂载点坐标。").color(MIL_MUTED),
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
    let pf_idx = FactionId::PLAYER.0 as usize;
    egui::Area::new(egui::Id::new("credits_badge"))
        .anchor(Align2::RIGHT_TOP, [credits_offset_x, 6.0])
        .show(ctx, |ui| {
            military_frame()
                .fill(MIL_HEADER)
                .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for (slot, rdef) in registry.resources.iter().enumerate() {
                            let base_col = Color32::from_rgb(rdef.color[0], rdef.color[1], rdef.color[2]);
                            let (txt, col) = match rdef.kind {
                                ResourceKind::Stockpile => {
                                    let amt = world.resource_amount(FactionId::PLAYER, slot);
                                    let rate = if slot == 0 {
                                        world.income(FactionId::PLAYER)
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
                                            MIL_RED,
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
                                    let col = if used >= cap && cap > 0.0 { MIL_RED } else { base_col };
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

    // 2b. Declarative Mod Custom UI Panels (`ui/panels/*.toml` + live `world.mod_ui` script state!)
    for panel in &registry.ui_panels {
        if !world.mod_ui.is_panel_visible(&panel.id, panel.visible) {
            continue;
        }
        let anchor = match panel.anchor {
            UiPanelAnchor::TopCenter => Align2::CENTER_TOP,
            UiPanelAnchor::BottomCenter => Align2::CENTER_BOTTOM,
            UiPanelAnchor::LeftCenter => Align2::LEFT_CENTER,
            UiPanelAnchor::RightCenter => Align2::RIGHT_CENTER,
            UiPanelAnchor::TopLeft => Align2::LEFT_TOP,
            UiPanelAnchor::BottomLeft => Align2::LEFT_BOTTOM,
        };
        let default_off = match panel.anchor {
            UiPanelAnchor::TopCenter => [0.0, 8.0],
            UiPanelAnchor::BottomCenter => [0.0, -10.0],
            UiPanelAnchor::LeftCenter => [8.0, 0.0],
            UiPanelAnchor::RightCenter => [-8.0, 0.0],
            UiPanelAnchor::TopLeft => [8.0, 48.0],
            UiPanelAnchor::BottomLeft => [8.0, -120.0],
        };
        let off = [default_off[0] + panel.offset[0], default_off[1] + panel.offset[1]];
        egui::Area::new(egui::Id::new(format!("mod_panel_{}", panel.id)))
            .anchor(anchor, off)
            .show(ctx, |ui| {
                military_frame()
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.set_max_width(panel.width.max(160.0));
                        if !panel.title.is_empty() {
                            ui.label(RichText::new(&panel.title).size(12.5).strong().color(MIL_AMBER));
                            ui.separator();
                        }
                        for w in &panel.widgets {
                            if !world.mod_ui.is_widget_visible(&panel.id, &w.id, w.visible) {
                                continue;
                            }
                            let txt = world.mod_ui.get_text(&panel.id, &w.id, &w.text);
                            let custom_col = w.color.map(|c| Color32::from_rgb(c[0], c[1], c[2]));
                            match w.kind {
                                UiWidgetKind::Label => {
                                    ui.label(
                                        RichText::new(txt)
                                            .size(12.0)
                                            .color(custom_col.unwrap_or(MIL_TEXT)),
                                    );
                                }
                                UiWidgetKind::ProgressBar => {
                                    let val = world
                                        .mod_ui
                                        .get_progress(&panel.id, &w.id, w.value)
                                        .clamp(0.0, 1.0);
                                    let mut bar = egui::ProgressBar::new(val)
                                        .fill(custom_col.unwrap_or(MIL_CYAN));
                                    if !txt.is_empty() {
                                        bar = bar.text(txt);
                                    }
                                    ui.add(bar);
                                }
                                UiWidgetKind::Button => {
                                    let btn = egui::Button::new(
                                        RichText::new(txt)
                                            .size(12.0)
                                            .strong()
                                            .color(custom_col.unwrap_or(MIL_TEXT)),
                                    );
                                    let resp = ui.add_sized(
                                        EguiVec2::new((panel.width - 16.0).max(120.0), 26.0),
                                        btn,
                                    );
                                    if resp.clicked() {
                                        if let Some(ref act) = w.on_click {
                                            actions.push(HudAction::ModUiAction {
                                                panel_id: panel.id.clone(),
                                                action_id: act.clone(),
                                                point_target: w.point_target,
                                            });
                                        }
                                    }
                                    if !w.tooltip.is_empty() {
                                        resp.on_hover_text(&w.tooltip);
                                    }
                                }
                                UiWidgetKind::Separator => {
                                    ui.separator();
                                }
                            }
                        }
                    });
            });
    }

    // 2c. Scripted Mod Toast Banners (center-top ephemeral notifications!)
    if !world.mod_ui.toasts.is_empty() {
        egui::Area::new(egui::Id::new("mod_script_toasts"))
            .anchor(Align2::CENTER_TOP, [0.0, 148.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    for (txt, rem) in &world.mod_ui.toasts {
                        let a = (rem.clamp(0.0, 1.0) * 240.0) as u8;
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(18, 24, 18, a))
                            .stroke(Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(242, 194, 68, a)))
                            .inner_margin(egui::Margin::symmetric(12.0, 5.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(txt)
                                        .size(13.5)
                                        .strong()
                                        .color(Color32::from_rgba_unmultiplied(250, 224, 110, a)),
                                );
                            });
                    }
                });
            });
    }

    // 3. Tactical Minimap (Terrain + Explored Strategic Resource Veins + Units + Pulsing Alert Pings!)
    let mut mm_win = egui::Window::new("战术小地图")
        .resizable(false)
        .collapsible(false)
        .title_bar(settings.minimap_anchor == HudAnchor::FreeDrag)
        .frame(military_frame().inner_margin(egui::Margin::same(4.0)));
    mm_win = apply_anchor(mm_win, settings.minimap_anchor, 6.0);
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

        // Draw Strategic Resource Veins on minimap (emerald diamonds when terrain explored!)
        for &vn in &world.map.resource_nodes {
            let explored = match fog_perspective {
                Some(vf) => world.fog.state_at(vf, vn) >= FOG_EXPLORED,
                None => true,
            };
            if !explored {
                continue;
            }
            let sx = rect.left() + (vn.x / ww) * rect.width();
            let sy = rect.top() + (vn.y / wh) * rect.height();
            painter.circle_filled(Pos2::new(sx, sy), 2.4, Color32::from_rgb(80, 248, 132));
            painter.circle_stroke(
                Pos2::new(sx, sy),
                2.4,
                Stroke::new(0.8_f32, Color32::from_rgb(16, 42, 22)),
            );
        }

        // Draw units & buildings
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
                Rect::from_center_size(Pos2::new(sx, sy), EguiVec2::splat(2.5)),
                0.0,
                col,
            );
        }

        // Draw pulsing tactical radar ping rings for recent alerts!
        for entry in &state.alerts {
            if entry.age > 3.5 {
                continue;
            }
            let sx = rect.left() + (entry.pos.x / ww) * rect.width();
            let sy = rect.top() + (entry.pos.y / wh) * rect.height();
            let pulse = (entry.age * 1.8).fract();
            let r = 3.5 + pulse * 14.0;
            let a = ((1.0 - pulse) * 235.0) as u8;
            let col = match entry.kind {
                BattleAlertKind::UnderAttack | BattleAlertKind::StructureLost => {
                    Color32::from_rgba_unmultiplied(255, 65, 55, a)
                }
                _ => Color32::from_rgba_unmultiplied(90, 245, 165, a),
            };
            painter.circle_stroke(Pos2::new(sx, sy), r, Stroke::new(1.6_f32, col));
        }

        // Camera viewport rectangle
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
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, MIL_BORDER_INNER));

        if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some() {
            let p = resp.interact_pointer_pos().unwrap();
            let u = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            camera.pos = Vec2::new(u * ww, v * wh);
        }
    });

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
        .frame(military_frame().inner_margin(egui::Margin::same(5.0)));
    cmd_win = apply_anchor(cmd_win, settings.command_panel_anchor, top_offset);

    cmd_win.show(ctx, |ui| {
        if let Some(bdef) = placing_building {
            let def = registry.get(bdef);
            egui::Frame::none()
                .fill(Color32::from_rgb(24, 38, 24))
                .stroke(Stroke::new(1.0_f32, MIL_GREEN))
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
                        .color(MIL_GREEN),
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
        let is_controllable = world.can_control(FactionId::PLAYER, unit_fac);
        let is_ally = world.is_ally(FactionId::PLAYER, unit_fac);
        let rank_stars = "★".repeat(world.units.rank[first_idx] as usize);

        // Military Status Header Plate
        egui::Frame::none()
            .fill(MIL_HEADER)
            .stroke(Stroke::new(1.0_f32, MIL_BORDER_INNER))
            .inner_margin(egui::Margin::symmetric(6.0, 5.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let rel_col = if unit_fac == FactionId::PLAYER {
                        MIL_GREEN
                    } else if is_ally {
                        MIL_CYAN
                    } else {
                        MIL_RED
                    };
                    let rel_tag = if unit_fac == FactionId::PLAYER {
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
                            .color(MIL_TEXT),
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
                    .color(MIL_MUTED),
                );
            });

        // Under-construction progress bar
        let comp = world.units.build_completion[first_idx];
        if comp < 0.99 {
            ui.add_space(3.0);
            ui.add(
                egui::ProgressBar::new(comp)
                    .text(format!("建造进度: {:.0}%", comp * 100.0))
                    .fill(MIL_AMBER),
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
                .color(MIL_MUTED),
            );
            return;
        }

        ui.add_space(4.0);
        let cell_w = ((panel_w - 16.0) * 0.5).max(88.0);
        let cell_sz = EguiVec2::new(cell_w, 38.0);
        let player_credits = world.credits(FactionId::PLAYER);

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
                        .color(if cd > 0.1 { MIL_MUTED } else { MIL_AMBER }),
                )
                .fill(if cd > 0.1 { MIL_HEADER } else { Color32::from_rgb(38, 44, 28) })
                .stroke(Stroke::new(
                    1.0_f32,
                    if cd > 0.1 { MIL_BORDER_INNER } else { MIL_AMBER },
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
            .filter(|&i| world.can_control(FactionId::PLAYER, world.units.faction[i]))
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
                            .fill(MIL_CYAN),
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
                            let resp = draw_tactical_card(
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
                            let resp = draw_tactical_card(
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
                .color(MIL_AMBER),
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

#[allow(clippy::too_many_arguments)]
fn draw_tactical_card(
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
        MIL_CARD_HOVER
    } else if queued_cnt > 0 {
        MIL_CARD_QUEUED
    } else {
        MIL_CARD_BG
    };
    let border = if resp.hovered() {
        MIL_AMBER
    } else if queued_cnt > 0 {
        MIL_GREEN
    } else {
        MIL_BORDER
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
        painter.rect_filled(bar_rect, 0.0, MIL_CYAN);
    }

    // Unit/Building title + Rusted-Warfare-style `(N)` queue count!
    let header_txt = if queued_cnt > 0 {
        format!("{title} ({queued_cnt})")
    } else {
        title.to_string()
    };
    let title_col = if queued_cnt > 0 {
        MIL_GREEN
    } else if affordable {
        MIL_TEXT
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
        MIL_AMBER
    } else {
        MIL_RED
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

fn apply_anchor(win: egui::Window<'_>, anchor: HudAnchor, top_y: f32) -> egui::Window<'_> {
    match anchor {
        HudAnchor::BottomLeft => win.anchor(Align2::LEFT_BOTTOM, [6.0, -6.0]),
        HudAnchor::BottomRight => win.anchor(Align2::RIGHT_BOTTOM, [-6.0, -6.0]),
        HudAnchor::TopLeft => win.anchor(Align2::LEFT_TOP, [6.0, top_y]),
        HudAnchor::TopRight => win.anchor(Align2::RIGHT_TOP, [-6.0, top_y]),
        HudAnchor::FreeDrag => win.movable(true),
    }
}
