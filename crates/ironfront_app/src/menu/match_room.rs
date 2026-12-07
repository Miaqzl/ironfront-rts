use egui::{Align2, Color32, Pos2, Rect, RichText, Stroke, Vec2 as EguiVec2};
use ironfront_core::{
    CustomMapArchetype, FactionId, MapGenConfig, MapPreset, StartingForcePreset, TerrainType,
    MAX_FACTIONS,
};
use ironfront_sim::{discover_external_bots, BotProfile, GameMap};

use super::{MenuAction, MenuState};

pub fn draw_match_room(
    ctx: &egui::Context,
    menu: &mut MenuState,
    actions: &mut Vec<MenuAction>,
) {
    // Regenerate live map preview thumbnail when map preset or custom seed params change
    if menu.preview_dirty || menu.preview_tex.is_none() {
        menu.preview_dirty = false;
        let preview_map = GameMap::generate_with_config(MapGenConfig {
            width: 80,
            height: 80,
            ..menu.map_cfg.clone()
        });
        let pww = preview_map.world_width().max(1.0);
        let pwh = preview_map.world_height().max(1.0);
        menu.preview_resource_nodes = preview_map
            .resource_nodes
            .iter()
            .map(|p| [p.x / pww, p.y / pwh])
            .collect();
        let mut pixels = Vec::with_capacity(preview_map.width * preview_map.height);
        for y in 0..preview_map.height {
            for x in 0..preview_map.width {
                let t = preview_map.terrain_at_tile(x, y);
                let tr = preview_map.tier_at_tile(x, y);
                let n_higher = y > 0 && preview_map.tier_at_tile(x, y - 1) > tr;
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
            size: [preview_map.width, preview_map.height],
            pixels,
        };
        menu.preview_tex = Some(ctx.load_texture("room_map_preview", img, egui::TextureOptions::NEAREST));
    }

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(Color32::from_rgba_unmultiplied(12, 16, 22, 244)))
        .show(ctx, |ui| {
            ui.add_space(10.0);
            // TOP SECTION: Left title/controls | Center Live Map Preview | Right Match Rules
            ui.columns(3, |cols| {
                // Left Column: Room Title & Quick Presets
                cols[0].vertical(|ui| {
                    ui.heading(RichText::new("自定义对局房间").size(22.0).strong());
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("⬅ 返回主菜单").clicked() {
                            actions.push(MenuAction::ReturnToMainMenu);
                        }
                        if ui.button("+ 添加 AI").clicked() {
                            if let Some((idx, slot)) =
                                menu.slots.iter_mut().enumerate().find(|(_, s)| !s.active)
                            {
                                slot.active = true;
                                slot.profile = BotProfile::BalancedCommander;
                                slot.team = (idx % 2) as u8;
                                menu.room_chat_log
                                    .push(format!("[房间] 已添加 AI 玩家 P{}。", idx + 1));
                            }
                        }
                        if ui.button("+ 添加外部 Bot").clicked() {
                            if let Some((idx, slot)) =
                                menu.slots.iter_mut().enumerate().find(|(_, s)| !s.active)
                            {
                                slot.active = true;
                                slot.profile = BotProfile::ExternalScript;
                                slot.team = (idx % 2) as u8;
                                menu.room_chat_log
                                    .push(format!("[房间] 已添加外部脚本 Bot P{}。", idx + 1));
                            }
                        }
                        if ui.button("🔄 扫描外部 Bot").clicked() {
                            menu.discovered_bots = discover_external_bots();
                            menu.room_chat_log.push(format!(
                                "[房间] 自动发现 {} 个外部 Bot (支持 bot.toml 与多语言脚本)。",
                                menu.discovered_bots.len()
                            ));
                        }
                    });
                    ui.add_space(8.0);
                    ui.label("一键阵营模式:");
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("1v1").clicked() { menu.apply_team_preset(1, 1, false); }
                        if ui.button("2v2").clicked() { menu.apply_team_preset(2, 2, false); }
                        if ui.button("3v3").clicked() { menu.apply_team_preset(3, 3, false); }
                        if ui.button("4v4").clicked() { menu.apply_team_preset(4, 4, false); }
                        if ui.button("5v5").clicked() { menu.apply_team_preset(5, 5, false); }
                        if ui.button("10人混战").clicked() { menu.apply_team_preset(10, 0, true); }
                    });
                });

                // Center Column: Live Map Preview with Exact Official/Custom Spawn Pins + Click-to-Place Custom Spawns!
                cols[1].vertical_centered(|ui| {
                    if let Some(tex) = &menu.preview_tex {
                        let sz = EguiVec2::splat(192.0);
                        let (rect, resp) = ui.allocate_exact_size(sz, egui::Sense::click());
                        ui.painter().image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.5_f32, Color32::from_rgb(76, 110, 140)));

                        // Click-to-place custom spawns OR click/right-click to author custom strategic resource veins!
                        if menu.editing_resource_nodes {
                            if resp.clicked() {
                                if let Some(p) = resp.interact_pointer_pos() {
                                    let u = ((p.x - rect.left()) / rect.width()).clamp(0.05, 0.95);
                                    let v = ((p.y - rect.top()) / rect.height()).clamp(0.05, 0.95);
                                    if !menu.map_cfg.use_custom_resource_nodes {
                                        menu.map_cfg.custom_resource_nodes =
                                            menu.preview_resource_nodes.clone();
                                        menu.map_cfg.use_custom_resource_nodes = true;
                                    }
                                    menu.map_cfg.custom_resource_nodes.push([u, v]);
                                    menu.preview_dirty = true;
                                }
                            } else if resp.secondary_clicked() {
                                if let Some(p) = resp.interact_pointer_pos() {
                                    let u = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                                    let v = ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                                    if !menu.map_cfg.use_custom_resource_nodes {
                                        menu.map_cfg.custom_resource_nodes =
                                            menu.preview_resource_nodes.clone();
                                        menu.map_cfg.use_custom_resource_nodes = true;
                                    }
                                    if let Some((ri, _)) = menu
                                        .map_cfg
                                        .custom_resource_nodes
                                        .iter()
                                        .enumerate()
                                        .min_by(|(_, a), (_, b)| {
                                            let da = (a[0] - u).hypot(a[1] - v);
                                            let db = (b[0] - u).hypot(b[1] - v);
                                            da.total_cmp(&db)
                                        })
                                    {
                                        let a = menu.map_cfg.custom_resource_nodes[ri];
                                        if (a[0] - u).hypot(a[1] - v) < 0.08 {
                                            menu.map_cfg.custom_resource_nodes.remove(ri);
                                            menu.preview_dirty = true;
                                        }
                                    }
                                }
                            }
                        } else if let Some(edit_slot) = menu.editing_spawn_slot {
                            if resp.clicked() {
                                if let Some(p) = resp.interact_pointer_pos() {
                                    let u = ((p.x - rect.left()) / rect.width()).clamp(0.08, 0.92);
                                    let v = ((p.y - rect.top()) / rect.height()).clamp(0.08, 0.92);
                                    if !menu.map_cfg.use_custom_spawns {
                                        menu.map_cfg.custom_spawns = menu.map_cfg.preset.official_spawns();
                                        menu.map_cfg.use_custom_spawns = true;
                                    }
                                    menu.map_cfg.custom_spawns[edit_slot] = [u, v];
                                    menu.preview_dirty = true;
                                    menu.room_chat_log.push(format!(
                                        "[地图] 已设置 P{} 出生点至 ({:.0}%, {:.0}%)。",
                                        edit_slot + 1,
                                        u * 100.0,
                                        v * 100.0
                                    ));
                                }
                            }
                        }

                        // Draw strategic resource vein markers (crisp emerald mineral dots!)
                        for &[vu, vv] in &menu.preview_resource_nodes {
                            let vp = Pos2::new(rect.left() + vu * rect.width(), rect.top() + vv * rect.height());
                            ui.painter().circle_filled(vp, 3.0, Color32::from_rgb(72, 238, 128));
                            ui.painter().circle_stroke(vp, 3.0, Stroke::new(0.8_f32, Color32::from_rgb(16, 48, 24)));
                        }

                        // Draw active spawn pins (1..10) at exact official or custom spawn coordinates!
                        let spawns = if menu.map_cfg.use_custom_spawns {
                            menu.map_cfg.custom_spawns
                        } else {
                            menu.map_cfg.preset.official_spawns()
                        };
                        let active_indices: Vec<usize> = (0..MAX_FACTIONS)
                            .filter(|&i| menu.slots[i].active)
                            .collect();
                        for (slot_ord, &fi) in active_indices.iter().enumerate() {
                            let [u, v] = spawns[slot_ord.min(MAX_FACTIONS - 1)];
                            let px = Pos2::new(rect.left() + u * rect.width(), rect.top() + v * rect.height());
                            let c4 = FactionId(fi as u8).primary_color();
                            let col = Color32::from_rgb((c4[0] * 255.0) as u8, (c4[1] * 255.0) as u8, (c4[2] * 255.0) as u8);
                            let is_editing = menu.editing_spawn_slot == Some(slot_ord);
                            ui.painter().circle_filled(px, if is_editing { 10.5 } else { 8.5 }, col);
                            ui.painter().circle_stroke(
                                px,
                                if is_editing { 10.5 } else { 8.5 },
                                Stroke::new(if is_editing { 2.0_f32 } else { 1.2_f32 }, if is_editing { Color32::YELLOW } else { Color32::BLACK }),
                            );
                            ui.painter().text(
                                px,
                                Align2::CENTER_CENTER,
                                format!("{}", fi + 1),
                                egui::FontId::proportional(11.0),
                                Color32::WHITE,
                            );
                        }
                    }

                    ui.horizontal_wrapped(|ui| {
                        let edit_lbl = match menu.editing_spawn_slot {
                            Some(s) => format!("📍 放置 P{} (完成)", s + 1),
                            None => "📍 自定义出生点".to_string(),
                        };
                        if ui.small_button(edit_lbl).clicked() {
                            menu.editing_resource_nodes = false;
                            menu.editing_spawn_slot = if menu.editing_spawn_slot.is_some() {
                                None
                            } else {
                                Some(0)
                            };
                        }
                        if let Some(s) = menu.editing_spawn_slot {
                            if ui.small_button("下一个").clicked() {
                                let cnt = menu.slots.iter().filter(|x| x.active).count().max(2);
                                menu.editing_spawn_slot = Some((s + 1) % cnt);
                            }
                        }
                        if ui
                            .selectable_label(
                                menu.editing_resource_nodes,
                                if menu.editing_resource_nodes {
                                    "💎 矿脉编辑中(左增/右删)"
                                } else {
                                    "💎 自定义矿脉"
                                },
                            )
                            .clicked()
                        {
                            menu.editing_resource_nodes = !menu.editing_resource_nodes;
                            if menu.editing_resource_nodes {
                                menu.editing_spawn_slot = None;
                            }
                        }
                        if (menu.map_cfg.use_custom_spawns || menu.map_cfg.use_custom_resource_nodes)
                            && ui.small_button("↺ 重置").clicked()
                        {
                            menu.map_cfg.use_custom_spawns = false;
                            menu.map_cfg.use_custom_resource_nodes = false;
                            menu.map_cfg.custom_resource_nodes.clear();
                            menu.editing_spawn_slot = None;
                            menu.editing_resource_nodes = false;
                            menu.preview_dirty = true;
                        }
                    });

                    ui.add_space(6.0);
                    if ui
                        .add_sized(
                            EguiVec2::new(186.0, 36.0),
                            egui::Button::new(
                                RichText::new("⚔ 开始对局")
                                    .size(16.0)
                                    .strong()
                                    .color(Color32::from_rgb(100, 245, 120)),
                            ),
                        )
                        .clicked()
                    {
                        let mut active_slots = Vec::new();
                        for i in 0..MAX_FACTIONS {
                            if menu.slots[i].active {
                                active_slots.push((
                                    FactionId(i as u8),
                                    menu.slots[i].team,
                                    menu.slots[i].profile,
                                    menu.slots[i].script_cmd.clone(),
                                    menu.slots[i].script_cwd.clone(),
                                ));
                            }
                        }
                        if active_slots.len() >= 2 {
                            actions.push(MenuAction::StartSkirmish {
                                map_cfg: menu.map_cfg.clone(),
                                starting_credits: menu.skirmish_credits,
                                economy_multiplier: menu.economy_multiplier,
                                shared_ally_vision: menu.shared_ally_vision,
                                shared_ally_control: menu.shared_ally_control,
                                starting_force: menu.starting_force,
                                fog_enabled: menu.match_fog_enabled,
                                slots: active_slots,
                            });
                        }
                    }
                });

                // Right Column: Match Rules (Official Maps hide Seed; CustomSeed shows full controls!)
                cols[2].vertical(|ui| {
                    ui.strong("对局规则设置");
                    let prev_preset = menu.map_cfg.preset;
                    egui::ComboBox::from_id_salt("room_map_cb")
                        .width(240.0)
                        .selected_text(menu.map_cfg.preset.display_name())
                        .show_ui(ui, |ui| {
                            for p in MapPreset::ALL {
                                ui.selectable_value(&mut menu.map_cfg.preset, p, p.display_name());
                            }
                        });
                    if menu.map_cfg.preset != prev_preset {
                        menu.preview_dirty = true;
                    }

                    // ONLY CustomSeed map exposes Archetype / Seed / Size / Water / Highland controls!
                    if menu.map_cfg.preset.is_custom_seed() {
                        let prev_arch = menu.map_cfg.custom_archetype;
                        egui::ComboBox::from_id_salt("room_arch_cb")
                            .width(240.0)
                            .selected_text(menu.map_cfg.custom_archetype.display_name())
                            .show_ui(ui, |ui| {
                                for a in CustomMapArchetype::ALL {
                                    ui.selectable_value(
                                        &mut menu.map_cfg.custom_archetype,
                                        a,
                                        a.display_name(),
                                    );
                                }
                            });
                        if menu.map_cfg.custom_archetype != prev_arch {
                            menu.preview_dirty = true;
                        }
                        ui.horizontal(|ui| {
                            ui.label("种子:");
                            if ui.add(egui::DragValue::new(&mut menu.map_cfg.seed)).changed() {
                                menu.preview_dirty = true;
                            }
                            if ui.button("🎲").clicked() {
                                menu.map_cfg.seed = menu
                                    .map_cfg
                                    .seed
                                    .wrapping_mul(6364136223846793005)
                                    .wrapping_add(1442695040888963407)
                                    % 99_999_999;
                                menu.preview_dirty = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("尺寸:");
                            for (sz, lbl) in [(120, "小"), (160, "标准"), (220, "大")] {
                                if ui.selectable_label(menu.map_cfg.width == sz, lbl).clicked() {
                                    menu.map_cfg.width = sz;
                                    menu.map_cfg.height = sz;
                                    menu.preview_dirty = true;
                                }
                            }
                        });
                        if ui
                            .add(egui::Slider::new(&mut menu.map_cfg.water_bias, -0.15..=0.15).text("海平面"))
                            .changed()
                        {
                            menu.preview_dirty = true;
                        }
                        if ui
                            .add(egui::Slider::new(&mut menu.map_cfg.highland_scale, 0.0..=1.6).text("高地"))
                            .changed()
                        {
                            menu.preview_dirty = true;
                        }
                    }

                    egui::ComboBox::from_id_salt("room_start_force_cb")
                        .width(240.0)
                        .selected_text(menu.starting_force.display_name())
                        .show_ui(ui, |ui| {
                            for sf in StartingForcePreset::ALL {
                                ui.selectable_value(&mut menu.starting_force, sf, sf.display_name());
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.label("经济倍率:");
                        for (mult, lbl) in [
                            (0.5_f32, "0.5x"),
                            (1.0, "1x"),
                            (1.5, "1.5x"),
                            (2.0, "2x"),
                            (3.0, "3x"),
                            (5.0, "5x"),
                        ] {
                            if ui
                                .selectable_label((menu.economy_multiplier - mult).abs() < 0.05, lbl)
                                .clicked()
                            {
                                menu.economy_multiplier = mult;
                            }
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut menu.skirmish_credits, 1000.0..=20000.0)
                            .step_by(500.0)
                            .text("初始资金"),
                    );
                    ui.checkbox(&mut menu.match_fog_enabled, "开启战争迷雾 (Line of Sight)");
                    ui.checkbox(&mut menu.shared_ally_vision, "开启友军视野共享 (Shared Vision)");
                    ui.checkbox(&mut menu.shared_ally_control, "开放友军单位控制权 (Shared Control)");
                });
            });

            ui.add_space(10.0);
            ui.separator();

            // BOTTOM SECTION: Left 10-Faction Roster Table | Right Room Chat / Log
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    let active_count = menu.slots.iter().filter(|s| s.active).count();
                    ui.strong(format!("参战阵营列表 ({active_count}/{MAX_FACTIONS})"));
                    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                        egui::Grid::new("room_slots_grid").striped(true).show(ui, |ui| {
                            ui.strong("位置");
                            ui.strong("队伍");
                            ui.strong("控制者");
                            ui.strong("外部脚本命令");
                            ui.strong("操作");
                            ui.end_row();

                            let mut remove_idx: Option<usize> = None;
                            for i in 0..MAX_FACTIONS {
                                if !menu.slots[i].active {
                                    continue;
                                }
                                let c4 = FactionId(i as u8).primary_color();
                                let col = Color32::from_rgb(
                                    (c4[0] * 255.0) as u8,
                                    (c4[1] * 255.0) as u8,
                                    (c4[2] * 255.0) as u8,
                                );
                                ui.colored_label(col, format!("■ P{}", i + 1));
                                let team_letter = (b'A' + (menu.slots[i].team % 10)) as char;
                                egui::ComboBox::from_id_salt(format!("rm_team_{i}"))
                                    .width(56.0)
                                    .selected_text(format!("队 {team_letter}"))
                                    .show_ui(ui, |ui| {
                                        for t in 0..10u8 {
                                            let ch = (b'A' + t) as char;
                                            ui.selectable_value(&mut menu.slots[i].team, t, format!("队 {ch}"));
                                        }
                                    });
                                let selected_bot_label = if menu.slots[i].profile == BotProfile::ExternalScript {
                                    menu.discovered_bots
                                        .iter()
                                        .find(|b| {
                                            b.command == menu.slots[i].script_cmd
                                                && b.working_dir == menu.slots[i].script_cwd
                                        })
                                        .map(|b| format!("🤖 [{}] {}", b.language, b.display_name))
                                        .unwrap_or_else(|| "外部脚本 Bot (自定义命令)".to_string())
                                } else {
                                    menu.slots[i].profile.display_name().to_string()
                                };
                                egui::ComboBox::from_id_salt(format!("rm_bot_{i}"))
                                    .width(196.0)
                                    .selected_text(selected_bot_label)
                                    .show_ui(ui, |ui| {
                                        for b in BotProfile::ALL {
                                            if b == BotProfile::Human && i != 0 {
                                                continue;
                                            }
                                            if ui
                                                .selectable_value(&mut menu.slots[i].profile, b, b.display_name())
                                                .clicked()
                                                && b == BotProfile::ExternalScript
                                            {
                                                menu.slots[i].script_cwd = None;
                                            }
                                        }
                                        if !menu.discovered_bots.is_empty() {
                                            ui.separator();
                                            for db in &menu.discovered_bots {
                                                let is_sel = menu.slots[i].profile
                                                    == BotProfile::ExternalScript
                                                    && menu.slots[i].script_cmd == db.command
                                                    && menu.slots[i].script_cwd == db.working_dir;
                                                let lbl = if db.author.is_empty() {
                                                    format!("🤖 [{}] {}", db.language, db.display_name)
                                                } else {
                                                    format!(
                                                        "🤖 [{}] {} ({})",
                                                        db.language, db.display_name, db.author
                                                    )
                                                };
                                                if ui.selectable_label(is_sel, lbl).clicked() {
                                                    menu.slots[i].profile = BotProfile::ExternalScript;
                                                    menu.slots[i].script_cmd = db.command.clone();
                                                    menu.slots[i].script_cwd = db.working_dir.clone();
                                                }
                                            }
                                        }
                                    });
                                if menu.slots[i].profile == BotProfile::ExternalScript {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut menu.slots[i].script_cmd)
                                            .desired_width(136.0),
                                    );
                                } else {
                                    ui.label("—");
                                }
                                if i == 0 {
                                    ui.label(RichText::new("房主").color(Color32::from_rgb(120, 210, 255)));
                                } else if active_count > 2 {
                                    if ui.button("✕ 移除").clicked() {
                                        remove_idx = Some(i);
                                    }
                                } else {
                                    ui.label("—");
                                }
                                ui.end_row();
                            }
                            if let Some(ri) = remove_idx {
                                menu.slots[ri].active = false;
                                menu.room_chat_log.push(format!("[房间] 已移除 P{}。", ri + 1));
                            }
                        });
                    });
                });

                cols[1].vertical(|ui| {
                    ui.strong("-- 房间聊天 / 日志 --");
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut menu.room_chat_input)
                                .hint_text("输入房间消息后回车...")
                                .desired_width(280.0),
                        );
                        if (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            || ui.button("发送").clicked()
                        {
                            let msg = menu.room_chat_input.trim().to_string();
                            if !msg.is_empty() {
                                menu.room_chat_log.push(format!("[房主] {msg}"));
                                menu.room_chat_input.clear();
                            }
                        }
                    });
                    egui::Frame::window(ui.style()).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(330.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                for line in &menu.room_chat_log {
                                    ui.label(line);
                                }
                            });
                    });
                });
            });
        });
}
