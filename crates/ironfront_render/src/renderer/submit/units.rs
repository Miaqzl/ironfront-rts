use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_core::{angle_to_vec2, MovementDomain};
use ironfront_data::{AttachmentMode, DataRegistry};
use ironfront_sim::SimWorld;

use crate::camera::Camera2D;

use super::super::{RenderOverlayState, ShapeInstance, SpriteInstance, WorldRenderer, MAX_SHAPES, MAX_SPRITES};
use super::in_bounds;

impl WorldRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn submit_units(
        &mut self,
        camera: &Camera2D,
        world: &SimWorld,
        registry: &DataRegistry,
        atlas: &SpriteAtlas,
        overlay: &RenderOverlayState<'_>,
        min_b: Vec2,
        max_b: Vec2,
    ) {
        let in_view = |p: Vec2| in_bounds(p, min_b, max_b);
        // B. Units & Buildings (layered: Ground/Sea first, then Air on top with altitude shadows)
        for pass_air in [false, true] {
            for idx in 0..world.units.len() {
                if !world.units.alive[idx] {
                    continue;
                }
                let pos = world.units.pos[idx];
                if !in_view(pos) {
                    continue;
                }
                // Hide enemy units outside Fog of War visibility (respects allied teams!)
                if let Some(view_fac) = overlay.fog_perspective {
                    if !world.is_ally(world.units.faction[idx], view_fac)
                        && !world.fog.is_visible(view_fac, pos)
                    {
                        continue;
                    }
                }
                let def = registry.get(world.units.def_id[idx]);
                let is_air = def.domain == MovementDomain::Air;
                if is_air != pass_air {
                    continue;
                }
                if self.sprite_scratch.len() + 3 >= MAX_SPRITES {
                    break;
                }

                let mut team_col = world.units.faction[idx].primary_color();
                if def.is_submersible {
                    team_col[3] = 0.62;
                }
                let comp = world.units.build_completion[idx];
                if comp < 0.99 {
                    team_col[3] *= 0.35 + comp * 0.55; // Semi-transparent blueprint under construction
                }
                // Animate treads & walking legs (supports multi-frame `sprite_move_frames` OR 2-frame `sprite_move_key`!)
                let sprite_key = if !def.sprite_move_frames.is_empty() {
                    let fidx = (world.units.anim_phase[idx] as usize) % def.sprite_move_frames.len();
                    def.sprite_move_frames[fidx].as_str()
                } else {
                    let frame_odd = ((world.units.anim_phase[idx] as u32) & 1) == 1;
                    if frame_odd {
                        def.sprite_move_key.as_deref().unwrap_or(&def.sprite_key)
                    } else {
                        &def.sprite_key
                    }
                };
                let base_uv = atlas.uv(sprite_key);

                // Dynamic altitude lift, hull recoil kickback & shadow separation!
                let alt = world.units.altitude[idx];
                let alt_scale = 1.0 + (alt / 180.0).min(0.22);
                let size = [def.visual_size * alt_scale, def.visual_size * alt_scale];
                let heading = world.units.heading[idx];
                let hull_fwd = angle_to_vec2(heading);
                let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
                let hull_kick = world.units.hull_recoil.get(idx).copied().unwrap_or(0.0);
                let kick_dir = angle_to_vec2(world.units.turret_angle[idx]);
                let draw_pos = pos + Vec2::new(0.0, -alt * 0.35) - kick_dir * hull_kick;

                // 0) Crisp razor-thin faction tactical identification ring underneath the sprite
                //    (keeps 100% of realistic military pixel art unobscured while making friend vs foe unmistakable!)
                if self.decal_scratch.len() < MAX_SHAPES {
                    let ring_r = (def.radius * 2.15).max(def.visual_size * 0.58);
                    let mut fc = world.units.faction[idx].primary_color();
                    fc[3] = if def.is_building {
                        0.46
                    } else if is_air {
                        0.50
                    } else {
                        0.68
                    };
                    if comp < 0.99 {
                        fc[3] *= 0.5;
                    }
                    self.decal_scratch.push(ShapeInstance {
                        pos: pos.to_array(),
                        size: [ring_r, ring_r],
                        angle: 0.0,
                        kind: 5,
                        color: fc,
                    });
                }

                // 1) Crisp altitude-aware drop shadow
                let shadow_off = if is_air {
                    Vec2::new(3.0 + alt * 0.45, 4.0 + alt * 0.60)
                } else {
                    Vec2::new(3.0, 4.0)
                };
                self.sprite_scratch.push(SpriteInstance {
                    pos: (pos + shadow_off).to_array(),
                    size: [def.visual_size, def.visual_size],
                    angle: heading,
                    uv_min: base_uv.uv_min,
                    uv_max: base_uv.uv_max,
                    team_color: [0.0, 0.0, 0.0, if is_air { -0.26 } else { -0.36 }],
                });

                // 2) Unit chassis
                self.sprite_scratch.push(SpriteInstance {
                    pos: draw_pos.to_array(),
                    size,
                    angle: heading,
                    uv_min: base_uv.uv_min,
                    uv_max: base_uv.uv_max,
                    team_color: team_col,
                });

                // 3) Independent rotating turret(s) with smooth cannon recoil kickback!
                let has_weapon_turrets = def.weapons.iter().any(|w| w.turret_sprite_key.is_some());
                if has_weapon_turrets {
                    let mut order_indices: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
                    let w_cnt = def.weapons.len().min(8);
                    order_indices[..w_cnt].sort_by_key(|&wi| def.weapons[wi].render_order);

                    for &wi in &order_indices[..w_cnt] {
                        let w = &def.weapons[wi];
                        let Some(tkey) = &w.turret_sprite_key else {
                            continue;
                        };
                        if self.sprite_scratch.len() >= MAX_SPRITES {
                            break;
                        }
                        let tuv = atlas.uv(tkey);
                        let (tangle, recoil) = if wi == 0 {
                            (
                                world.units.turret_angle[idx],
                                world.units.turret_recoil.get(idx).copied().unwrap_or(0.0),
                            )
                        } else {
                            world
                                .units
                                .extra_turrets[idx]
                                .get(wi - 1)
                                .map_or((heading, 0.0), |e| (e.angle, e.recoil))
                        };
                        let tfwd = angle_to_vec2(tangle);
                        let mpos = draw_pos
                            + hull_fwd * (w.mount_offset[0] * alt_scale)
                            + hull_right * (w.mount_offset[1] * alt_scale)
                            - tfwd * recoil;
                        let ts = [size[0] * w.turret_scale, size[1] * w.turret_scale];
                        self.sprite_scratch.push(SpriteInstance {
                            pos: mpos.to_array(),
                            size: ts,
                            angle: tangle,
                            uv_min: tuv.uv_min,
                            uv_max: tuv.uv_max,
                            team_color: team_col,
                        });
                    }
                } else if let Some(tkey) = &def.turret_sprite_key {
                    let tuv = atlas.uv(tkey);
                    let tangle = if tkey == "rotor_blades" {
                        let spin_rate = if alt > 0.5 { 24.0 } else { 4.0 };
                        self.elapsed * spin_rate + idx as f32
                    } else {
                        world.units.turret_angle[idx]
                    };
                    let recoil = world.units.turret_recoil.get(idx).copied().unwrap_or(0.0);
                    let tpos = draw_pos - angle_to_vec2(tangle) * recoil;
                    self.sprite_scratch.push(SpriteInstance {
                        pos: tpos.to_array(),
                        size,
                        angle: tangle,
                        uv_min: tuv.uv_min,
                        uv_max: tuv.uv_max,
                        team_color: team_col,
                    });
                }

                // 3b) Data-driven Mechanical & Lighting Attachments (Spinning radars, Blinking wingtip nav lights, Damage overlays!)
                if !def.attachments.is_empty() && comp >= 0.99 && camera.zoom >= 0.35 {
                    let eff_max_hp = world.units.effective_max_hp(idx, def, registry).max(1.0);
                    let hp_ratio = world.units.hp[idx] / eff_max_hp;
                    for att in &def.attachments {
                        if att.mode == AttachmentMode::DamageOverlay && hp_ratio >= att.hp_threshold {
                            continue;
                        }
                        let mut alpha_scale = 1.0f32;
                        if att.mode == AttachmentMode::Blink {
                            let cycle = (self.elapsed * att.blink_freq + att.blink_phase).fract();
                            if cycle > 0.32 {
                                continue;
                            }
                            alpha_scale = (1.0 - cycle / 0.32).clamp(0.25, 1.0);
                        }
                        let (base_p, base_a) = if let Some(ti) = att.attach_to_turret {
                            let m_off = def
                                .weapons
                                .get(ti)
                                .map_or([0.0, 0.0], |w| w.mount_offset);
                            let tang = if ti == 0 {
                                world.units.turret_angle[idx]
                            } else {
                                world
                                    .units
                                    .extra_turrets[idx]
                                    .get(ti - 1)
                                    .map_or(heading, |e| e.angle)
                            };
                            let tf = angle_to_vec2(tang);
                            let tr = Vec2::new(-tf.y, tf.x);
                            let mp = draw_pos
                                + hull_fwd * (m_off[0] * alt_scale)
                                + hull_right * (m_off[1] * alt_scale);
                            (
                                mp + tf * (att.offset[0] * alt_scale)
                                    + tr * (att.offset[1] * alt_scale),
                                tang,
                            )
                        } else {
                            (
                                draw_pos
                                    + hull_fwd * (att.offset[0] * alt_scale)
                                    + hull_right * (att.offset[1] * alt_scale),
                                heading,
                            )
                        };
                        let final_ang = if att.mode == AttachmentMode::Spin {
                            base_a + self.elapsed * att.spin_speed + (idx as f32 * 0.7)
                        } else {
                            base_a
                        };
                        let asz = [att.size[0] * alt_scale, att.size[1] * alt_scale];
                        if let Some(skey) = &att.sprite_key {
                            if self.sprite_scratch.len() < MAX_SPRITES {
                                let auv = atlas.uv(skey);
                                let mut tc = team_col;
                                tc[3] *= alpha_scale;
                                self.sprite_scratch.push(SpriteInstance {
                                    pos: base_p.to_array(),
                                    size: asz,
                                    angle: final_ang,
                                    uv_min: auv.uv_min,
                                    uv_max: auv.uv_max,
                                    team_color: tc,
                                });
                            }
                        } else if let Some(mut col) = att.shape_color {
                            if self.overlay_scratch.len() < MAX_SHAPES {
                                col[3] *= alpha_scale;
                                let shape_kind = if att.mode == AttachmentMode::Spin { 2 } else { 0 };
                                self.overlay_scratch.push(ShapeInstance {
                                    pos: base_p.to_array(),
                                    size: asz,
                                    angle: final_ang,
                                    kind: shape_kind,
                                    color: col,
                                });
                            }
                        }
                    }
                }

                // Weapon charge-up glow orb (e.g. Railgun / Siege Cannon warming up!)
                if world.units.weapon_charge[idx] > 0.01 && self.overlay_scratch.len() < MAX_SHAPES {
                    if let Some(w0) = def.weapons.first() {
                        if w0.charge_time > 0.0 {
                            let frac = (world.units.weapon_charge[idx] / w0.charge_time).clamp(0.0, 1.0);
                            let ang = if w0.turret_fixed || w0.turret_turn_rate <= 0.0 {
                                heading
                            } else {
                                world.units.turret_angle[idx]
                            };
                            let fwd = angle_to_vec2(ang);
                            let mpos = draw_pos + fwd * (def.radius * 0.95);
                            let orb_sz = (4.0 + frac * 11.0) * w0.muzzle_flash_scale;
                            self.overlay_scratch.push(ShapeInstance {
                                pos: mpos.to_array(),
                                size: [orb_sz, orb_sz],
                                angle: 0.0,
                                kind: 0,
                                color: [0.40, 0.94, 1.0, 0.45 + frac * 0.55],
                            });
                        }
                    }
                }

                // 4) Ultra-thin Sci-Fi Energy Shield Rim (kind == 3)
                if overlay.show_shield_rings {
                    if let Some(sh) = &def.shield {
                        if world.units.shield[idx] > 1.0 && self.overlay_scratch.len() < MAX_SHAPES {
                            let flash = world.units.shield_flash[idx];
                            if sh.aura_radius > 0.0 {
                                self.overlay_scratch.push(ShapeInstance {
                                    pos: draw_pos.to_array(),
                                    size: [sh.aura_radius * 2.0, sh.aura_radius * 2.0],
                                    angle: 0.0,
                                    kind: 3,
                                    color: [0.24, 0.88, 1.0, 0.42 + flash * 0.48],
                                });
                            } else if flash > 0.04 || camera.zoom > 0.55 {
                                self.overlay_scratch.push(ShapeInstance {
                                    pos: draw_pos.to_array(),
                                    size: [def.radius * 2.7, def.radius * 2.7],
                                    angle: 0.0,
                                    kind: 3,
                                    color: [0.28, 0.90, 1.0, 0.25 + flash * 0.65],
                                });
                            }
                        }
                    }
                }

                // Construction progress bar (gold) or HP/Shield bars + Veterancy gold stars!
                let eff_max_hp = world.units.effective_max_hp(idx, def, registry);
                let hp_frac = (world.units.hp[idx] / eff_max_hp).clamp(0.0, 1.0);
                let max_sh = def.shield.as_ref().map_or(0.0, |s| s.max_shield);
                let sh_frac = if max_sh > 0.0 {
                    (world.units.shield[idx] / max_sh).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if comp < 0.99 && self.overlay_scratch.len() + 2 < MAX_SHAPES {
                    let bw = def.visual_size.max(36.0) * 0.92;
                    let by = draw_pos.y - def.visual_size * 0.58;
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [draw_pos.x, by],
                        size: [bw + 3.0, 6.5],
                        angle: 0.0,
                        kind: 2,
                        color: [0.05, 0.06, 0.08, 0.92],
                    });
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [draw_pos.x - bw * (1.0 - comp) * 0.5, by],
                        size: [bw * comp, 4.0],
                        angle: 0.0,
                        kind: 2,
                        color: [1.0, 0.84, 0.22, 0.98],
                    });
                } else {
                    // Factory production progress bar (bright cyan bar above active factories!)
                    if def.is_building
                        && !world.units.build_queue[idx].is_empty()
                        && self.overlay_scratch.len() + 2 < MAX_SHAPES
                    {
                        if let Some(&front_def_id) = world.units.build_queue[idx].front() {
                            let pdef = registry.get(front_def_id);
                            let pfrac = (world.units.build_progress[idx] / pdef.build_time.max(0.1))
                                .clamp(0.0, 1.0);
                            let bw = def.visual_size.max(38.0) * 0.90;
                            let by = draw_pos.y - def.visual_size * 0.60;
                            self.overlay_scratch.push(ShapeInstance {
                                pos: [draw_pos.x, by],
                                size: [bw + 3.0, 6.0],
                                angle: 0.0,
                                kind: 2,
                                color: [0.04, 0.08, 0.12, 0.90],
                            });
                            self.overlay_scratch.push(ShapeInstance {
                                pos: [draw_pos.x - bw * (1.0 - pfrac) * 0.5, by],
                                size: [bw * pfrac.max(0.03), 3.6],
                                angle: 0.0,
                                kind: 2,
                                color: [0.22, 0.88, 1.0, 0.98],
                            });
                        }
                    }
                    if overlay.show_health_bars
                        && (hp_frac < 0.99 || (max_sh > 0.0 && sh_frac < 0.99))
                        && camera.zoom > 0.35
                        && self.overlay_scratch.len() + 3 < MAX_SHAPES
                    {
                        let bw = def.visual_size * 0.78;
                        let by = draw_pos.y - def.visual_size * 0.52;
                        self.overlay_scratch.push(ShapeInstance {
                            pos: [draw_pos.x, by],
                            size: [bw + 2.0, 4.0],
                            angle: 0.0,
                            kind: 2,
                            color: [0.05, 0.06, 0.08, 0.85],
                        });
                        let hp_col = if hp_frac > 0.5 {
                            [0.24, 0.92, 0.36, 0.95]
                        } else if hp_frac > 0.25 {
                            [0.98, 0.78, 0.18, 0.95]
                        } else {
                            [0.96, 0.22, 0.20, 0.95]
                        };
                        self.overlay_scratch.push(ShapeInstance {
                            pos: [draw_pos.x - bw * (1.0 - hp_frac) * 0.5, by],
                            size: [bw * hp_frac, 2.5],
                            angle: 0.0,
                            kind: 2,
                            color: hp_col,
                        });
                        if max_sh > 0.0 && sh_frac > 0.01 {
                            self.overlay_scratch.push(ShapeInstance {
                                pos: [draw_pos.x - bw * (1.0 - sh_frac) * 0.5, by - 3.5],
                                size: [bw * sh_frac, 2.2],
                                angle: 0.0,
                                kind: 2,
                                color: [0.25, 0.90, 1.0, 0.95],
                            });
                        }
                    }
                }
                // Veterancy golden rank pips (1..3)
                let rank = world.units.rank[idx];
                if rank > 0 && camera.zoom > 0.4 && self.overlay_scratch.len() + 3 < MAX_SHAPES {
                    let sy = draw_pos.y - def.visual_size * 0.68;
                    for r_i in 0..rank {
                        let ox = (r_i as f32 - (rank as f32 - 1.0) * 0.5) * 6.0;
                        self.overlay_scratch.push(ShapeInstance {
                            pos: [draw_pos.x + ox, sy],
                            size: [4.2, 4.2],
                            angle: 0.785,
                            kind: 2,
                            color: [1.0, 0.84, 0.20, 0.96],
                        });
                    }
                }
            }
        }

    }
}
