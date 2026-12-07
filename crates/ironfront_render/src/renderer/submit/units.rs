use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_core::{angle_to_vec2, visual_tier_lift, visual_vertical_lift, MovementDomain};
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
        dt: f32,
    ) {
        let in_view = |p: Vec2| in_bounds(p, min_b, max_b);
        let ulen = world.units.len();
        if self.unit_spin_phase.len() < ulen {
            self.unit_spin_phase.resize(ulen, 0.0);
        }
        // Advance per-unit mechanical spin phase ONCE per frame according to true engine/flight throttle:
        // - Grounded aircraft (`altitude < 0.5`): 0.0 -> propellers & rotors are 100% motionless on the ground!
        // - TakingOff / Airborne / Landing aircraft: smooth spool-up/down proportional to altitude!
        // - Idle hovercraft (`speed < 3`): 0.0 -> fans spin only while operating/moving!
        // - Completed buildings (radar dish, repair arm): 1.0 -> spins smoothly once built!
        for idx in 0..ulen {
            if !world.units.alive[idx] {
                self.unit_spin_phase[idx] = 0.0;
                continue;
            }
            let def = registry.get(world.units.def_id[idx]);
            let comp = world.units.build_completion[idx];
            let throttle = if def.domain == MovementDomain::Air {
                let alt = world.units.altitude[idx];
                if alt < 0.5 {
                    0.0
                } else {
                    (alt / def.effective_cruise_altitude().max(1.0)).clamp(0.20, 1.0)
                }
            } else if def.is_building {
                if comp >= 0.99 { 1.0 } else { 0.0 }
            } else if world.units.vel[idx].length_squared() > 9.0 {
                1.0
            } else {
                0.0
            };
            self.unit_spin_phase[idx] += dt * throttle;
        }

        // B. 4-Stratum Vertical Depth Render Passes:
        // 0 = Submerged (Submarines underwater beneath surface ships)
        // 1 = Surface (Land, Highland, Surface Ships, Buildings & Grounded Aircraft)
        // 2 = Low Air (VTOL Helicopters, Air Constructors, Climbing Aircraft)
        // 3 = High Air (Jets, Recon Drones, Heavy Bombers, Heavy Dropships, Flying Fortresses)
        for stratum in 0u8..4u8 {
            for idx in 0..ulen {
                if !world.units.alive[idx] {
                    continue;
                }
                let pos = world.units.pos[idx];
                if !in_view(pos) {
                    continue;
                }
                // Hide enemy units outside Fog of War or undetected submarines (respects alliances & radar/sonar!)
                if let Some(view_fac) = overlay.fog_perspective {
                    if !world.is_unit_visible_to(idx, view_fac, registry) {
                        continue;
                    }
                }
                let def = registry.get(world.units.def_id[idx]);
                let is_air = def.domain == MovementDomain::Air;
                let alt = world.units.altitude[idx];
                let unit_stratum = if def.is_submersible {
                    0u8
                } else if is_air && alt >= 28.0 {
                    3u8
                } else if is_air && alt >= 1.0 {
                    2u8
                } else {
                    1u8
                };
                if unit_stratum != stratum {
                    continue;
                }
                if self.sprite_scratch.len() + 3 >= MAX_SPRITES {
                    break;
                }

                let mut team_col = world.units.faction[idx].primary_color();
                if def.is_submersible {
                    // Submerged underwater refraction tint (blends cleanly under ocean surface!)
                    team_col = [
                        team_col[0] * 0.55 + 0.14,
                        team_col[1] * 0.72 + 0.22,
                        team_col[2] * 0.80 + 0.25,
                        0.60,
                    ];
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

                // Dynamic altitude lift, highland tier visual lift, hull recoil kickback & 3D depth parallax!
                let ground_tier = world.map.tier_at_world(pos);
                let tier_lift = visual_tier_lift(ground_tier);
                let alt_scale = 1.0 + (alt / 165.0).min(0.24);
                let size = [def.visual_size * alt_scale, def.visual_size * alt_scale];
                let heading = world.units.heading[idx];
                let hull_fwd = angle_to_vec2(heading);
                let hull_right = Vec2::new(-hull_fwd.y, hull_fwd.x);
                let hull_kick = world.units.hull_recoil.get(idx).copied().unwrap_or(0.0);
                let kick_dir = angle_to_vec2(world.units.turret_angle[idx]);
                let draw_pos = pos
                    + Vec2::new(0.0, -visual_vertical_lift(alt, ground_tier))
                    - kick_dir * hull_kick;

                // 0) Crisp razor-thin faction tactical identification ring underneath the sprite
                if self.decal_scratch.len() < MAX_SHAPES {
                    let ring_r = (def.radius * 2.15).max(def.visual_size * 0.54);
                    let mut fc = world.units.faction[idx].primary_color();
                    fc[3] = if def.is_building {
                        0.44
                    } else if def.is_submersible {
                        0.42
                    } else if is_air {
                        0.48
                    } else {
                        0.66
                    };
                    if comp < 0.99 {
                        fc[3] *= 0.5;
                    }
                    self.decal_scratch.push(ShapeInstance {
                        pos: (pos + Vec2::new(0.0, -tier_lift)).to_array(),
                        size: [ring_r, ring_r],
                        angle: 0.0,
                        kind: 5,
                        color: fc,
                    });
                }

                // 1) Crisp altitude-aware drop shadow (submerged submarines cast no above-water shadow!)
                if !def.is_submersible {
                    let shadow_off = if is_air {
                        Vec2::new(3.5 + alt * 0.54, 4.5 + alt * 0.72 - tier_lift)
                    } else {
                        Vec2::new(3.0, 4.0 - tier_lift)
                    };
                    let shadow_alpha = if is_air && alt > 1.0 {
                        (-0.28 + (alt / 180.0).min(0.08)).min(-0.18)
                    } else {
                        -0.36
                    };
                    self.sprite_scratch.push(SpriteInstance {
                        pos: (pos + shadow_off).to_array(),
                        size: [def.visual_size, def.visual_size],
                        angle: heading,
                        uv_min: base_uv.uv_min,
                        uv_max: base_uv.uv_max,
                        team_color: [0.0, 0.0, 0.0, shadow_alpha],
                    });
                }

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
                        heading + self.unit_spin_phase[idx] * 24.0 + (idx as f32 * 0.7)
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

                // 3b) Data-driven Mechanical & Lighting Attachments (Spinning radars/rotors/fans, Cranes, Blinking wingtip nav lights!)
                if !def.attachments.is_empty() {
                    let eff_max_hp = world.units.effective_max_hp(idx, def, registry).max(1.0);
                    let hp_ratio = world.units.hp[idx] / eff_max_hp;
                    for att in &def.attachments {
                        // Structural sprite attachments (radar dishes, rotors, propellers, cranes) ALWAYS render;
                        // subtle procedural nav lights & damage overlays wait for completion & close zoom.
                        let is_structural = att.sprite_key.is_some()
                            && att.mode != AttachmentMode::DamageOverlay
                            && att.mode != AttachmentMode::Blink;
                        if !is_structural && (comp < 0.99 || camera.zoom < 0.35) {
                            continue;
                        }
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
                            base_a + self.unit_spin_phase[idx] * att.spin_speed + (idx as f32 * 0.7)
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

                // Weapon charge-up pixel-art plasma flare (NO plain circle orbs!)
                if world.units.weapon_charge[idx] > 0.01 && self.sprite_scratch.len() < MAX_SPRITES {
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
                            let flare_sz = (8.0 + frac * 14.0) * w0.muzzle_flash_scale;
                            let fuv = atlas.uv("fx_hit_energy_0");
                            self.sprite_scratch.push(SpriteInstance {
                                pos: mpos.to_array(),
                                size: [flare_sz, flare_sz],
                                angle: self.elapsed * 7.5 + idx as f32,
                                uv_min: fuv.uv_min,
                                uv_max: fuv.uv_max,
                                team_color: [0.48, 0.96, 1.0, 2.0 + (0.45 + frac * 0.50)],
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

                // HP/Shield bars + Factory production bar + Veterancy gold stars (NO chunky yellow construction bar!)
                let eff_max_hp = world.units.effective_max_hp(idx, def, registry);
                let hp_frac = (world.units.hp[idx] / eff_max_hp).clamp(0.0, 1.0);
                let max_sh = def.shield.as_ref().map_or(0.0, |s| s.max_shield);
                let sh_frac = if max_sh > 0.0 {
                    (world.units.shield[idx] / max_sh).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if comp >= 0.99 {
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
                // Refined ultra-thin transport cargo capacity bar (ONLY shown when loaded or selected!)
                if def.transport_capacity > 0 && camera.zoom > 0.35 {
                    let used = world.units.used_cargo_slots(idx, registry);
                    let is_selected = overlay.selected_units.contains(&world.units.unit_id(idx));
                    let cap = def.transport_capacity.min(10);
                    if (used > 0 || is_selected)
                        && self.overlay_scratch.len() + (cap as usize) + 1 < MAX_SHAPES
                    {
                        let py = draw_pos.y + def.visual_size * 0.44;
                        let step = 3.2;
                        let total_w = (cap as f32) * step + 2.0;
                        self.overlay_scratch.push(ShapeInstance {
                            pos: [draw_pos.x, py],
                            size: [total_w, 3.0],
                            angle: 0.0,
                            kind: 2,
                            color: [0.04, 0.06, 0.08, 0.72],
                        });
                        for slot_i in 0..cap {
                            let ox = (slot_i as f32 - (cap as f32 - 1.0) * 0.5) * step;
                            let col = if slot_i < used {
                                [0.24, 0.96, 0.48, 0.96]
                            } else {
                                [0.28, 0.32, 0.38, 0.65]
                            };
                            self.overlay_scratch.push(ShapeInstance {
                                pos: [draw_pos.x + ox, py],
                                size: [2.2, 1.8],
                                angle: 0.0,
                                kind: 2,
                                color: col,
                            });
                        }
                    }
                }
            }
        }

    }
}
