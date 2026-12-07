use egui::{Color32, Pos2, Rect, Stroke, Vec2 as EguiVec2};
use glam::Vec2;
use ironfront_core::{FactionId, TerrainType};
use ironfront_data::{HudAnchor, UserSettings};
use ironfront_render::Camera2D;
use ironfront_sim::{BattleAlertKind, SimWorld, FOG_EXPLORED};

use super::palette::{apply_anchor, HudPalette};
use super::HudState;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_minimap(
    ctx: &egui::Context,
    world: &SimWorld,
    camera: &mut Camera2D,
    fog_perspective: Option<FactionId>,
    settings: &UserSettings,
    pal: &HudPalette,
    state: &mut HudState,
) {
    let mm_sz = settings.minimap_size.max(204.0);
    // 3. Tactical Minimap (Terrain + Explored Strategic Resource Veins + Units + Pulsing Alert Pings!)
    let mut mm_win = egui::Window::new("战术小地图")
        .resizable(false)
        .collapsible(false)
        .title_bar(settings.minimap_anchor == HudAnchor::FreeDrag)
        .frame(pal.frame().inner_margin(egui::Margin::same(4.0)));
    mm_win = apply_anchor(mm_win, settings.minimap_anchor, 6.0);
    mm_win.show(ctx, |ui| {
        let tex = state.minimap_tex.get_or_insert_with(|| {
            let w = world.map.width;
            let h = world.map.height;
            let mut pixels = Vec::with_capacity(w * h);
            for y in 0..h {
                for x in 0..w {
                    let t = world.map.terrain_at_tile(x, y);
                    let tr = world.map.tier_at_tile(x, y);
                    let n_higher = y > 0 && world.map.tier_at_tile(x, y - 1) > tr;
                    let mut c = match t {
                        TerrainType::Grass => Color32::from_rgb(76, 146, 56),
                        TerrainType::Dirt => Color32::from_rgb(152, 124, 82),
                        TerrainType::Sand => Color32::from_rgb(218, 194, 126),
                        TerrainType::Snow => Color32::from_rgb(210, 228, 244),
                        TerrainType::ShallowWater => Color32::from_rgb(44, 140, 184),
                        TerrainType::DeepWater => Color32::from_rgb(18, 72, 142),
                        TerrainType::Cliff => {
                            if tr >= 3 {
                                Color32::from_rgb(78, 86, 102)
                            } else {
                                Color32::from_rgb(92, 70, 52)
                            }
                        }
                        TerrainType::HighlandGrass => {
                            if tr >= 3 {
                                Color32::from_rgb(132, 200, 92)
                            } else {
                                Color32::from_rgb(104, 174, 70)
                            }
                        }
                        TerrainType::HighlandSnow => {
                            if tr >= 3 {
                                Color32::from_rgb(246, 252, 255)
                            } else {
                                Color32::from_rgb(228, 240, 252)
                            }
                        }
                        TerrainType::Ramp => Color32::from_rgb(196, 178, 138),
                    };
                    // Crisp south drop-shadow underneath cliffs on the minimap too!
                    if n_higher && t != TerrainType::Cliff && t != TerrainType::Ramp {
                        c = Color32::from_rgb(
                            (c.r() as f32 * 0.72) as u8,
                            (c.g() as f32 * 0.74) as u8,
                            (c.b() as f32 * 0.78) as u8,
                        );
                    }
                    pixels.push(c);
                }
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
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, pal.border_inner));

        if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some() {
            let p = resp.interact_pointer_pos().unwrap();
            let u = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            camera.pos = Vec2::new(u * ww, v * wh);
        }
    });

}
