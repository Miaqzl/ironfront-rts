use egui::{Align2, Color32, RichText, Stroke, Vec2 as EguiVec2};
use ironfront_data::{DataRegistry, UiPanelAnchor, UiWidgetKind};
use ironfront_sim::SimWorld;

use super::palette::HudPalette;
use super::HudAction;

pub(super) fn draw_mod_panels_and_toasts(
    ctx: &egui::Context,
    world: &SimWorld,
    registry: &DataRegistry,
    pal: &HudPalette,
    actions: &mut Vec<HudAction>,
) {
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
                pal.frame()
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.set_max_width(panel.width.max(160.0));
                        if !panel.title.is_empty() {
                            ui.label(RichText::new(&panel.title).size(12.5).strong().color(pal.amber));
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
                                            .color(custom_col.unwrap_or(pal.text)),
                                    );
                                }
                                UiWidgetKind::ProgressBar => {
                                    let val = world
                                        .mod_ui
                                        .get_progress(&panel.id, &w.id, w.value)
                                        .clamp(0.0, 1.0);
                                    let mut bar = egui::ProgressBar::new(val)
                                        .fill(custom_col.unwrap_or(pal.cyan));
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
                                            .color(custom_col.unwrap_or(pal.text)),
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

}
