use std::time::Instant;

use ironfront_audio::SfxKind;
use ironfront_core::{FactionId, SimCommand, UnitDefId, UnitId};
use winit::keyboard::KeyCode;

use crate::menu::{AppScreen, MenuSubPanel, RebindTarget};
use crate::placement::{
    compute_build_line_positions, is_building_placement_valid, snap_building_for_def,
};

use super::IronfrontApp;

impl IronfrontApp {
    pub(crate) fn handle_left_release(&mut self) {
        let Some(start) = self.left_drag_start.take() else {
            return;
        };
        let end = self.mouse_screen;
        let world_pos = self.camera.screen_to_world(end);

        if let Some((panel_id, action_id)) = self.armed_mod_ui_action.take() {
            self.pending_cmds.push(SimCommand::ModUiAction {
                faction: self.local_faction(),
                panel_id,
                action_id,
                target_pos: Some(world_pos),
            });
            self.audio.play_ui(SfxKind::OrderAck);
            return;
        }
        if let Some(ability_id) = self.armed_ability.take() {
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::CastAbility {
                    faction: self.local_faction(),
                    units: self.selected.clone(),
                    ability_id,
                    target_pos: Some(world_pos),
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }

        if let Some(bdef) = self.placing_building {
            let def = self.registry.get(bdef);
            let g = self.settings.build_grid_size.max(8.0);
            let fp = def.effective_footprint_tiles(g);
            let start_world = self.camera.screen_to_world(start);
            let line_pts = if def.requires_resource_node {
                vec![snap_building_for_def(&self.world, world_pos, g, def)]
            } else {
                compute_build_line_positions(start_world, world_pos, g, fp)
            };
            let mut placed_any = false;
            for pt in line_pts {
                if is_building_placement_valid(&self.world, &self.registry, pt, def, g) {
                    self.pending_cmds.push(SimCommand::BuildStructure {
                        faction: self.local_faction(),
                        builders: self.selected.clone(),
                        def_id: bdef,
                        pos: pt,
                    });
                    placed_any = true;
                }
            }
            if placed_any {
                self.audio.play_ui(SfxKind::OrderAck);
            }
            let shift_held = self.keys_down.contains(&KeyCode::ShiftLeft)
                || self.keys_down.contains(&KeyCode::ShiftRight);
            if !shift_held {
                self.placing_building = None;
            }
            return;
        }

        if self.patrol_armed {
            let shift = self.keys_down.contains(&KeyCode::ShiftLeft)
                || self.keys_down.contains(&KeyCode::ShiftRight);
            let append = shift && self.patrol_placed_any;
            self.patrol_placed_any = true;
            if !shift {
                self.patrol_armed = false;
                self.patrol_placed_any = false;
            }
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::Patrol {
                    faction: self.local_faction(),
                    units: self.selected.clone(),
                    target: world_pos,
                    append,
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }

        if self.unload_armed {
            self.unload_armed = false;
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::UnloadTransport {
                    faction: self.local_faction(),
                    transports: self.selected.clone(),
                    target: Some(world_pos),
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }

        if self.attack_move_armed {
            self.attack_move_armed = false;
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::Move {
                    faction: self.local_faction(),
                    units: self.selected.clone(),
                    target: world_pos,
                    attack_move: true,
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }

        self.selected.clear();
        if start.distance(end) < 6.0 {
            let mut best: Option<(UnitId, UnitDefId, FactionId, f32)> = None;
            for idx in 0..self.world.units.len() {
                if !self.world.units.alive[idx] {
                    continue;
                }
                let u_fac = self.world.units.faction[idx];
                // Allow clicking ANY visible unit (Player, Ally, OR Enemy — respecting submarine stealth!) to inspect status!
                if let Some(vf) = self.fog_perspective {
                    if !self.world.is_unit_visible_to(idx, vf, &self.registry) {
                        continue;
                    }
                }
                let r = self.registry.get(self.world.units.def_id[idx]).radius.max(14.0);
                let d = self.world.units.pos[idx].distance(world_pos);
                if d <= r && best.map_or(true, |(_, _, _, bd)| d < bd) {
                    best = Some((
                        self.world.units.unit_id(idx),
                        self.world.units.def_id[idx],
                        u_fac,
                        d,
                    ));
                }
            }
            if let Some((uid, clicked_def, clicked_fac, _)) = best {
                let now = Instant::now();
                let is_double_click = self.last_clicked_def == Some(clicked_def)
                    && now.duration_since(self.last_click_time).as_millis() < 360;
                self.last_click_time = now;
                self.last_clicked_def = Some(clicked_def);

                if is_double_click && self.world.can_control(self.local_faction(), clicked_fac) {
                    // Double-click selects all visible controllable units of the same type!
                    let (vmin, vmax) = self.camera.visible_bounds(20.0);
                    for idx in 0..self.world.units.len() {
                        if self.world.units.alive[idx]
                            && self.world.can_control(self.local_faction(), self.world.units.faction[idx])
                            && self.world.units.def_id[idx] == clicked_def
                        {
                            let p = self.world.units.pos[idx];
                            if p.x >= vmin.x && p.x <= vmax.x && p.y >= vmin.y && p.y <= vmax.y {
                                self.selected.push(self.world.units.unit_id(idx));
                            }
                        }
                    }
                } else {
                    self.selected.push(uid);
                }
                self.audio.play_ui(SfxKind::UiClick);
            }
        } else {
            let wa = self.camera.screen_to_world(start);
            let wb = world_pos;
            let min_p = wa.min(wb);
            let max_p = wa.max(wb);
            let mut mobile = Vec::new();
            let mut buildings = Vec::new();
            for idx in 0..self.world.units.len() {
                if !self.world.units.alive[idx]
                    || !self.world.can_control(self.local_faction(), self.world.units.faction[idx])
                {
                    continue;
                }
                let p = self.world.units.pos[idx];
                if p.x >= min_p.x && p.x <= max_p.x && p.y >= min_p.y && p.y <= max_p.y {
                    let uid = self.world.units.unit_id(idx);
                    if self.registry.get(self.world.units.def_id[idx]).is_building {
                        buildings.push(uid);
                    } else {
                        mobile.push(uid);
                    }
                }
            }
            self.selected = if !mobile.is_empty() { mobile } else { buildings };
            if !self.selected.is_empty() {
                self.audio.play_ui(SfxKind::UiClick);
            }
        }
    }

    pub(crate) fn handle_right_tap(&mut self) {
        if self.placing_building.is_some() {
            self.placing_building = None;
            return;
        }
        self.attack_move_armed = false;
        self.patrol_armed = false;
        self.patrol_placed_any = false;
        self.unload_armed = false;
        if self.selected.is_empty() {
            return;
        }

        let world_pos = self.camera.screen_to_world(self.mouse_screen);

        let mut clicked_enemy = None;
        let mut clicked_friendly_transport = None;
        for idx in 0..self.world.units.len() {
            if !self.world.units.alive[idx] {
                continue;
            }
            let ufac = self.world.units.faction[idx];
            let def = self.registry.get(self.world.units.def_id[idx]);
            let r = def.radius + 10.0;
            if self.world.units.pos[idx].distance(world_pos) > r {
                continue;
            }
            if self.world.is_enemy(ufac, self.local_faction()) {
                if self
                    .fog_perspective
                    .map_or(true, |vf| self.world.is_unit_visible_to(idx, vf, &self.registry))
                {
                    clicked_enemy = Some(self.world.units.unit_id(idx));
                    break;
                }
            } else if self.world.is_ally(ufac, self.local_faction())
                && self.world.units.build_completion[idx] >= 0.99
                && def.transport_capacity > 0
            {
                clicked_friendly_transport = Some(self.world.units.unit_id(idx));
            }
        }

        let now = Instant::now();
        let is_double_right = now.duration_since(self.last_right_tap_time).as_millis() < 380
            && self.mouse_screen.distance(self.last_right_tap_pos) < 28.0;
        self.last_right_tap_time = now;
        self.last_right_tap_pos = self.mouse_screen;

        let has_transportable_selected = self.selected.iter().any(|&uid| {
            self.world.units.resolve(uid).is_some_and(|i| {
                self.registry
                    .get(self.world.units.def_id[i])
                    .effective_transport_size()
                    > 0
            })
        });

        if let Some(target) = clicked_enemy {
            self.pending_cmds.push(SimCommand::AttackTarget {
                faction: self.local_faction(),
                units: self.selected.clone(),
                target,
            });
        } else if let (Some(transport), true) = (clicked_friendly_transport, has_transportable_selected) {
            self.pending_cmds.push(SimCommand::LoadIntoTransport {
                faction: self.local_faction(),
                units: self.selected.clone(),
                transport,
            });
        } else {
            let march_attack = is_double_right
                || self.keys_down.contains(&KeyCode::ShiftLeft)
                || self.keys_down.contains(&KeyCode::ShiftRight);
            self.pending_cmds.push(SimCommand::Move {
                faction: self.local_faction(),
                units: self.selected.clone(),
                target: world_pos,
                attack_move: march_attack,
            });
        }
        self.audio.play_ui(SfxKind::OrderAck);
    }


    pub(super) fn is_action_key_down(&self, name: &str) -> bool {
        self.keys_down.iter().any(|k| format!("{k:?}") == name)
    }

    pub(crate) fn handle_hotkey(&mut self, code: KeyCode) {
        // Handle key rebinding in Settings panel
        if let Some(target) = self.menu_state.rebinding {
            if code == KeyCode::Escape {
                self.menu_state.rebinding = None;
                return;
            }
            let key_name = format!("{code:?}");
            match target {
                RebindTarget::PanUp => self.settings.key_pan_up = key_name,
                RebindTarget::PanDown => self.settings.key_pan_down = key_name,
                RebindTarget::PanLeft => self.settings.key_pan_left = key_name,
                RebindTarget::PanRight => self.settings.key_pan_right = key_name,
                RebindTarget::AttackMove => self.settings.key_attack_move = key_name,
                RebindTarget::Stop => self.settings.key_stop = key_name,
            }
            self.menu_state.rebinding = None;
            self.audio.play_ui(SfxKind::UiClick);
            return;
        }

        if self.screen == AppScreen::MainMenu {
            if code == KeyCode::Escape {
                self.menu_state.sub_panel = MenuSubPanel::None;
            }
            return;
        }

        if code == KeyCode::F9 && self.screen == AppScreen::InGame {
            self.hud_state.show_mount_gizmos = !self.hud_state.show_mount_gizmos;
            self.audio.play_ui(SfxKind::UiClick);
            return;
        }
        if code == KeyCode::Tab && self.screen == AppScreen::InGame {
            if let Some(pos) = self.hud_state.last_alert_pos {
                self.camera.pos = pos;
                self.camera
                    .clamp_to_world(self.world.map.world_width(), self.world.map.world_height());
                self.audio.play_ui(SfxKind::UiClick);
            }
            return;
        }
        if code == KeyCode::Delete && self.screen == AppScreen::InGame && !self.menu_state.pause_open {
            let blds: Vec<UnitId> = self
                .selected
                .iter()
                .copied()
                .filter(|&uid| {
                    self.world.units.resolve(uid).is_some_and(|idx| {
                        self.world
                            .can_control(self.local_faction(), self.world.units.faction[idx])
                            && self.registry.get(self.world.units.def_id[idx]).is_building
                    })
                })
                .collect();
            if !blds.is_empty() {
                self.pending_cmds.push(SimCommand::SellBuilding {
                    faction: self.local_faction(),
                    buildings: blds,
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }
        if code == KeyCode::Escape {
            if self.placing_building.is_some()
                || self.attack_move_armed
                || self.unload_armed
                || self.armed_ability.is_some()
                || self.armed_mod_ui_action.is_some()
            {
                self.placing_building = None;
                self.attack_move_armed = false;
                self.unload_armed = false;
                self.armed_ability = None;
                self.armed_mod_ui_action = None;
            } else if self.menu_state.sub_panel != MenuSubPanel::None {
                self.menu_state.sub_panel = MenuSubPanel::None;
            } else {
                self.menu_state.pause_open = !self.menu_state.pause_open;
            }
            return;
        }

        if self.menu_state.pause_open {
            return;
        }

        let ctrl = self.keys_down.contains(&KeyCode::ControlLeft)
            || self.keys_down.contains(&KeyCode::ControlRight);
        let code_name = format!("{code:?}");

        if code == KeyCode::Space {
            self.paused = !self.paused;
        } else if code == KeyCode::KeyP {
            if !self.selected.is_empty() {
                self.patrol_armed = true;
                self.patrol_placed_any = false;
                self.attack_move_armed = false;
            }
        } else if code == KeyCode::KeyH {
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::HoldPosition {
                    faction: self.local_faction(),
                    units: self.selected.clone(),
                });
            }
        } else if code == KeyCode::KeyU {
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::UnloadTransport {
                    faction: self.local_faction(),
                    transports: self.selected.clone(),
                    target: None,
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
        } else if code_name == self.settings.key_attack_move {
            if !self.selected.is_empty() {
                self.attack_move_armed = true;
            }
        } else if code_name == self.settings.key_stop {
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::Stop {
                    faction: self.local_faction(),
                    units: self.selected.clone(),
                });
            }
        } else if matches!(
            code,
            KeyCode::Digit1
                | KeyCode::Digit2
                | KeyCode::Digit3
                | KeyCode::Digit4
                | KeyCode::Digit5
                | KeyCode::Digit6
                | KeyCode::Digit7
                | KeyCode::Digit8
                | KeyCode::Digit9
        ) {
            let g = match code {
                KeyCode::Digit1 => 1,
                KeyCode::Digit2 => 2,
                KeyCode::Digit3 => 3,
                KeyCode::Digit4 => 4,
                KeyCode::Digit5 => 5,
                KeyCode::Digit6 => 6,
                KeyCode::Digit7 => 7,
                KeyCode::Digit8 => 8,
                _ => 9,
            };
            if ctrl {
                self.control_groups[g] = self.selected.clone();
            } else {
                self.selected = self.control_groups[g].clone();
            }
        }
    }
}
