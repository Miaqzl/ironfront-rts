use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_core::{angle_to_vec2, MovementDomain};
use ironfront_data::{AttachmentMode, AttackRangeMode, DataRegistry, ProjectileKind};
use ironfront_sim::{SimWorld, FOG_EXPLORED, FOG_VISIBLE};

use crate::camera::Camera2D;
use crate::vfx::VfxSystem;

use super::{
    CameraUniform, RenderOverlayState, ShapeInstance, SpriteInstance, WorldRenderer, MAX_SHAPES,
    MAX_SPRITES,
};

impl WorldRenderer {
    pub fn render(
        &mut self,
        queue: &wgpu::Queue,
        rpass: &mut wgpu::RenderPass<'_>,
        camera: &Camera2D,
        world: &SimWorld,
        registry: &DataRegistry,
        atlas: &SpriteAtlas,
        vfx: &VfxSystem,
        overlay: &RenderOverlayState<'_>,
        dt: f32,
    ) {
        self.elapsed += dt;
        let cam_uni = CameraUniform {
            cam_pos: camera.pos.to_array(),
            viewport: camera.viewport.to_array(),
            zoom: camera.zoom,
            time: self.elapsed,
            world_size: [world.map.world_width(), world.map.world_height()],
        };
        queue.write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&cam_uni));

        let (min_b, max_b) = camera.visible_bounds(90.0);
        let in_view = |p: Vec2| p.x >= min_b.x && p.x <= max_b.x && p.y >= min_b.y && p.y <= max_b.y;

        self.decal_scratch.clear();
        self.sprite_scratch.clear();
        self.overlay_scratch.clear();

        // A. Ground decals (strictly culled inside Fog of War!)
        let fog_visible = |p: Vec2| match overlay.fog_perspective {
            Some(vf) => world.fog.is_visible(vf, p),
            None => true,
        };
        for d in &vfx.decals {
            if self.decal_scratch.len() >= MAX_SHAPES {
                break;
            }
            if !in_view(d.pos) || !fog_visible(d.pos) {
                continue;
            }
            let alpha_fade = (d.life / d.max_life).clamp(0.0, 1.0);
            let mut c = d.color;
            c[3] *= alpha_fade;
            self.decal_scratch.push(ShapeInstance {
                pos: d.pos.to_array(),
                size: d.size.to_array(),
                angle: d.angle,
                kind: d.shape,
                color: c,
            });
        }

        // Selection circles, attack range rings, rally lines & tactical navigation order lines!
        let show_ranges = match overlay.attack_range_mode {
            AttackRangeMode::SingleSelected => overlay.selected_units.len() == 1,
            AttackRangeMode::AllSelected => !overlay.selected_units.is_empty(),
            AttackRangeMode::Never => false,
        };
        for &uid in overlay.selected_units {
            if let Some(idx) = world.units.resolve(uid) {
                let pos = world.units.pos[idx];
                let def = registry.get(world.units.def_id[idx]);
                if in_view(pos) && self.decal_scratch.len() < MAX_SHAPES {
                    let r = def.radius * 2.5;
                    self.decal_scratch.push(ShapeInstance {
                        pos: pos.to_array(),
                        size: [r, r],
                        angle: 0.0,
                        kind: 1,
                        color: [0.22, 0.96, 0.36, 0.92],
                    });
                }

                // Razor-thin screen-space Weapon Attack Range Ring + Point-Defense Range Ring (kind == 5)
                if show_ranges && self.overlay_scratch.len() + 2 < MAX_SHAPES {
                    if let Some(w) = def.weapons.first() {
                        let on_high = world.map.terrain_at_world(pos).elevation_tier()
                            == ironfront_core::ElevationTier::Upper;
                        let r = w.range
                            * if on_high && def.domain != MovementDomain::Air {
                                1.12
                            } else {
                                1.0
                            };
                        self.overlay_scratch.push(ShapeInstance {
                            pos: pos.to_array(),
                            size: [r * 2.0, r * 2.0],
                            angle: 0.0,
                            kind: 5,
                            color: [1.0, 0.36, 0.28, 0.65],
                        });
                    }
                    if let Some(pd) = &def.point_defense {
                        self.overlay_scratch.push(ShapeInstance {
                            pos: pos.to_array(),
                            size: [pd.range * 2.0, pd.range * 2.0],
                            angle: 0.0,
                            kind: 5,
                            color: [0.25, 0.95, 0.88, 0.55],
                        });
                    }
                }

                // Factory Rally Point Line
                if def.is_building && !def.can_produce.is_empty() {
                    let dst = world.units.rally_point[idx];
                    let delta = dst - pos;
                    let len = delta.length();
                    if len > 16.0 && self.overlay_scratch.len() + 2 < MAX_SHAPES {
                        let line_w = (1.6 / camera.zoom).clamp(1.2, 3.8);
                        self.overlay_scratch.push(ShapeInstance {
                            pos: ((pos + dst) * 0.5).to_array(),
                            size: [len, line_w],
                            angle: delta.to_angle(),
                            kind: 2,
                            color: [0.25, 0.85, 1.0, 0.75],
                        });
                        self.overlay_scratch.push(ShapeInstance {
                            pos: dst.to_array(),
                            size: [line_w * 4.0, line_w * 4.0],
                            angle: 0.0,
                            kind: 1,
                            color: [0.25, 0.85, 1.0, 0.90],
                        });
                    }
                }

                // Navigation lines (supports multi-point closed Patrol loops P0->P1->P2->P0!)
                let order = world.units.order[idx];
                if order == ironfront_sim::OrderKind::Patrol
                    && world.units.patrol_waypoints[idx].len() >= 2
                {
                    let wps = &world.units.patrol_waypoints[idx];
                    let line_col = [0.28, 0.82, 1.0, 0.78];
                    let line_w = (1.6 / camera.zoom).clamp(1.2, 3.6);
                    // Segment from unit to active waypoint + full loop segments
                    let active = world.units.move_target[idx];
                    let d0 = active - pos;
                    if d0.length() > 8.0 && self.overlay_scratch.len() + 2 < MAX_SHAPES {
                        self.overlay_scratch.push(ShapeInstance {
                            pos: ((pos + active) * 0.5).to_array(),
                            size: [d0.length(), line_w],
                            angle: d0.to_angle(),
                            kind: 2,
                            color: line_col,
                        });
                    }
                    for wi in 0..wps.len() {
                        if self.overlay_scratch.len() + 2 >= MAX_SHAPES {
                            break;
                        }
                        let a = wps[wi];
                        let b = wps[(wi + 1) % wps.len()];
                        let seg = b - a;
                        if seg.length() > 6.0 {
                            self.overlay_scratch.push(ShapeInstance {
                                pos: ((a + b) * 0.5).to_array(),
                                size: [seg.length(), line_w],
                                angle: seg.to_angle(),
                                kind: 2,
                                color: [0.28, 0.82, 1.0, 0.50],
                            });
                        }
                        self.overlay_scratch.push(ShapeInstance {
                            pos: a.to_array(),
                            size: [line_w * 3.5, line_w * 3.5],
                            angle: 0.0,
                            kind: 1,
                            color: line_col,
                        });
                    }
                } else {
                    let nav_opt = match order {
                        ironfront_sim::OrderKind::Move => {
                            Some((world.units.move_target[idx], [0.18, 0.95, 0.32, 0.72]))
                        }
                        ironfront_sim::OrderKind::AttackMove => {
                            Some((world.units.move_target[idx], [1.0, 0.65, 0.18, 0.76]))
                        }
                        ironfront_sim::OrderKind::AttackTarget => world
                            .units
                            .resolve(world.units.attack_target[idx])
                            .map(|tidx| (world.units.pos[tidx], [1.0, 0.24, 0.20, 0.82])),
                        _ => None,
                    };
                    if let Some((dst, line_col)) = nav_opt {
                        let delta = dst - pos;
                        let len = delta.length();
                        if len > 12.0 && self.overlay_scratch.len() + 2 < MAX_SHAPES {
                            let line_w = (1.6 / camera.zoom).clamp(1.2, 4.0);
                            self.overlay_scratch.push(ShapeInstance {
                                pos: ((pos + dst) * 0.5).to_array(),
                                size: [len, line_w],
                                angle: delta.to_angle(),
                                kind: 2,
                                color: line_col,
                            });
                            self.overlay_scratch.push(ShapeInstance {
                                pos: dst.to_array(),
                                size: [line_w * 3.2, line_w * 3.2],
                                angle: 0.0,
                                kind: 1,
                                color: line_col,
                            });
                        }
                    }
                }
            }
        }

        // A1. Strategic Resource Veins (64x64 pixel-art mineral pits — visible once terrain is explored!)
        let vein_uv = atlas.uv("fx_resource_vein");
        for &node_pos in &world.map.resource_nodes {
            if self.sprite_scratch.len() >= MAX_SPRITES {
                break;
            }
            if !in_view(node_pos) {
                continue;
            }
            let explored = match overlay.fog_perspective {
                Some(vf) => world.fog.state_at(vf, node_pos) >= FOG_EXPLORED,
                None => true,
            };
            if !explored {
                continue;
            }
            self.sprite_scratch.push(SpriteInstance {
                pos: node_pos.to_array(),
                size: [58.0, 58.0],
                angle: 0.0,
                uv_min: vein_uv.uv_min,
                uv_max: vein_uv.uv_max,
                team_color: [1.0, 1.0, 1.0, 3.0], // Pure un-tinted pixel ore pit
            });
        }

        // A2. Pixel-Art Ground Decals (blast craters, scorch marks — drawn beneath units!)
        for fx in &vfx.sprite_decals {
            if self.sprite_scratch.len() >= MAX_SPRITES {
                break;
            }
            if !in_view(fx.pos) || !fog_visible(fx.pos) {
                continue;
            }
            let uv = atlas.uv(fx.sprite_key());
            let mut a = fx.tint[3];
            if fx.fade_out {
                a *= (fx.life / fx.max_life.max(0.001)).clamp(0.0, 1.0);
            }
            self.sprite_scratch.push(SpriteInstance {
                pos: fx.pos.to_array(),
                size: fx.size.to_array(),
                angle: fx.angle,
                uv_min: uv.uv_min,
                uv_max: uv.uv_max,
                team_color: [fx.tint[0], fx.tint[1], fx.tint[2], 2.0 + a.clamp(0.0, 1.0)],
            });
        }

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
                    let eff_max_hp = world.units.effective_max_hp(idx, def).max(1.0);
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
                let eff_max_hp = world.units.effective_max_hp(idx, def);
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

        // C. Pixel-Art Projectiles (strictly culled inside Fog of War!)
        for p in &world.projectiles {
            if !p.alive
                || !in_view(p.pos)
                || !fog_visible(p.pos)
                || self.sprite_scratch.len() >= MAX_SPRITES
            {
                continue;
            }
            let angle = p.vel.to_angle();
            let (skey, base_sz) = match p.kind {
                ProjectileKind::Bullet => ("proj_bullet", 12.0f32),
                ProjectileKind::Shell => ("proj_shell", 18.0),
                ProjectileKind::Missile => ("proj_missile", 20.0),
                ProjectileKind::Torpedo => ("proj_torpedo", 19.0),
                ProjectileKind::Bomb => ("proj_bomb", 18.0),
                ProjectileKind::Railgun => ("proj_railgun", 30.0),
                ProjectileKind::Plasma => ("proj_plasma", 19.0),
                ProjectileKind::Laser => ("proj_laser", 24.0),
            };
            let caliber_scale = (p.visual_size[0] / 10.0).clamp(0.75, 1.55);
            let arc_scale = 1.0 + (p.height / 160.0).min(0.45);
            let sz = base_sz * caliber_scale * arc_scale;
            if p.height > 1.0 && self.overlay_scratch.len() + 1 < MAX_SHAPES {
                // Crisp ground shadow for parabolic artillery shells & aerial bombs
                self.overlay_scratch.push(ShapeInstance {
                    pos: p.pos.to_array(),
                    size: [sz * 0.45, sz * 0.25],
                    angle,
                    kind: 0,
                    color: [0.0, 0.0, 0.0, 0.35],
                });
            }
            let draw_p = p.pos - Vec2::new(0.0, p.height);
            let uv = atlas.uv(skey);
            self.sprite_scratch.push(SpriteInstance {
                pos: draw_p.to_array(),
                size: [sz, sz],
                angle,
                uv_min: uv.uv_min,
                uv_max: uv.uv_max,
                team_color: [1.0, 1.0, 1.0, 3.0], // Pure un-tinted pixel ordnance (2.0 + 1.0 alpha)
            });
        }

        // C2. Animated Pixel-Art Explosions, Water Geysers, Ricochet Sparks, Muzzle Blasts & Volumetric Smoke!
        for fx in &vfx.sprite_effects {
            if self.sprite_scratch.len() >= MAX_SPRITES {
                break;
            }
            if !in_view(fx.pos) || !fog_visible(fx.pos) {
                continue;
            }
            let uv = atlas.uv(fx.sprite_key());
            let mut a = fx.tint[3];
            if fx.fade_out {
                a *= (fx.life / fx.max_life.max(0.001)).clamp(0.0, 1.0);
            }
            self.sprite_scratch.push(SpriteInstance {
                pos: fx.pos.to_array(),
                size: fx.size.to_array(),
                angle: fx.angle,
                uv_min: uv.uv_min,
                uv_max: uv.uv_max,
                team_color: [fx.tint[0], fx.tint[1], fx.tint[2], 2.0 + a.clamp(0.0, 1.0)],
            });
        }

        // D. Point-Defense & Engineer Nano-Beams (strictly culled inside Fog of War!)
        for b in &vfx.beams {
            if self.overlay_scratch.len() >= MAX_SHAPES {
                break;
            }
            if !fog_visible(b.from) && !fog_visible(b.to) {
                continue;
            }
            let mid = (b.from + b.to) * 0.5;
            let delta = b.to - b.from;
            let len = delta.length();
            if len < 0.5 {
                continue;
            }
            let fade = (b.life / b.max_life).clamp(0.0, 1.0);
            let mut col = b.color;
            col[3] *= fade;
            self.overlay_scratch.push(ShapeInstance {
                pos: mid.to_array(),
                size: [len, b.width * fade.max(0.4)],
                angle: delta.to_angle(),
                kind: 2,
                color: col,
            });
        }

        // E. Airborne Particles (strictly culled inside Fog of War!)
        for p in &vfx.particles {
            if self.overlay_scratch.len() >= MAX_SHAPES {
                break;
            }
            if !in_view(p.pos) || !fog_visible(p.pos) {
                continue;
            }
            let fade = (p.life / p.max_life).clamp(0.0, 1.0);
            let mut col = p.color;
            col[3] *= fade;
            self.overlay_scratch.push(ShapeInstance {
                pos: p.pos.to_array(),
                size: p.size.to_array(),
                angle: p.angle,
                kind: p.shape,
                color: col,
            });
        }

        // F. Crisp Hollow Green Box-Selection Outline (Rusted Warfare style, zero muddy fill!)
        if let Some((a, b)) = overlay.drag_box_world {
            let min_p = a.min(b);
            let max_p = a.max(b);
            let mid = (min_p + max_p) * 0.5;
            let sz = max_p - min_p;
            let bw = (1.5 / camera.zoom).clamp(0.9, 3.2);
            let border_col = [0.20, 0.98, 0.44, 0.95];
            if self.overlay_scratch.len() + 4 < MAX_SHAPES {
                // Top & Bottom horizontal edges
                self.overlay_scratch.push(ShapeInstance {
                    pos: [mid.x, min_p.y],
                    size: [sz.x + bw, bw],
                    angle: 0.0,
                    kind: 2,
                    color: border_col,
                });
                self.overlay_scratch.push(ShapeInstance {
                    pos: [mid.x, max_p.y],
                    size: [sz.x + bw, bw],
                    angle: 0.0,
                    kind: 2,
                    color: border_col,
                });
                // Left & Right vertical edges
                self.overlay_scratch.push(ShapeInstance {
                    pos: [min_p.x, mid.y],
                    size: [bw, sz.y + bw],
                    angle: 0.0,
                    kind: 2,
                    color: border_col,
                });
                self.overlay_scratch.push(ShapeInstance {
                    pos: [max_p.x, mid.y],
                    size: [bw, sz.y + bw],
                    angle: 0.0,
                    kind: 2,
                    color: border_col,
                });
            }
        }
        // Multi-ghost grid-aligned building placement preview (supports drag-line row placement!)
        if let Some(&(anchor_pos, _, _, _)) = overlay.build_ghosts.last() {
            let g = overlay.build_grid_size.max(8.0);
            if self.overlay_scratch.len() + 40 < MAX_SHAPES {
                let span = g * 6.0;
                let base_x = (anchor_pos.x / g).floor() * g;
                let base_y = (anchor_pos.y / g).floor() * g;
                let lw = (1.0 / camera.zoom).clamp(0.8, 2.2);
                for k in -5..=6 {
                    let gx = base_x + k as f32 * g;
                    let gy = base_y + k as f32 * g;
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [gx, base_y + g * 0.5],
                        size: [lw, span * 2.0],
                        angle: 0.0,
                        kind: 2,
                        color: [0.65, 0.90, 1.0, 0.20],
                    });
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [base_x + g * 0.5, gy],
                        size: [span * 2.0, lw],
                        angle: 0.0,
                        kind: 2,
                        color: [0.65, 0.90, 1.0, 0.20],
                    });
                }
            }
            for &(gpos, radius, [fw, fh], valid) in overlay.build_ghosts {
                let cell_col = if valid {
                    [0.18, 0.96, 0.42, 0.30]
                } else {
                    [1.0, 0.22, 0.22, 0.36]
                };
                let border_col = if valid {
                    [0.24, 1.0, 0.46, 0.92]
                } else {
                    [1.0, 0.26, 0.26, 0.92]
                };
                let foot_w = fw as f32 * g;
                let foot_h = fh as f32 * g;
                let start_x = gpos.x - foot_w * 0.5 + g * 0.5;
                let start_y = gpos.y - foot_h * 0.5 + g * 0.5;
                for ty in 0..fh.min(8) {
                    for tx in 0..fw.min(8) {
                        if self.overlay_scratch.len() < MAX_SHAPES {
                            self.overlay_scratch.push(ShapeInstance {
                                pos: [start_x + tx as f32 * g, start_y + ty as f32 * g],
                                size: [g - 2.0, g - 2.0],
                                angle: 0.0,
                                kind: 2,
                                color: cell_col,
                            });
                        }
                    }
                }
                // Crisp outer footprint frame
                let bw = (1.5 / camera.zoom).clamp(1.0, 2.6);
                if self.overlay_scratch.len() + 5 < MAX_SHAPES {
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [gpos.x, gpos.y - foot_h * 0.5],
                        size: [foot_w, bw],
                        angle: 0.0,
                        kind: 2,
                        color: border_col,
                    });
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [gpos.x, gpos.y + foot_h * 0.5],
                        size: [foot_w, bw],
                        angle: 0.0,
                        kind: 2,
                        color: border_col,
                    });
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [gpos.x - foot_w * 0.5, gpos.y],
                        size: [bw, foot_h],
                        angle: 0.0,
                        kind: 2,
                        color: border_col,
                    });
                    self.overlay_scratch.push(ShapeInstance {
                        pos: [gpos.x + foot_w * 0.5, gpos.y],
                        size: [bw, foot_h],
                        angle: 0.0,
                        kind: 2,
                        color: border_col,
                    });
                    self.overlay_scratch.push(ShapeInstance {
                        pos: gpos.to_array(),
                        size: [radius * 2.1, radius * 2.1],
                        angle: 0.0,
                        kind: 5,
                        color: border_col,
                    });
                }
            }
        }

        // G. F9 Modder Mount-Point Gizmo Overlay (renders cleanly ON TOP of selected units!)
        if overlay.show_mount_gizmos {
            let pip = (4.5 / camera.zoom).clamp(2.2, 7.0);
            let lw = (1.4 / camera.zoom).clamp(0.8, 2.5);
            for &uid in overlay.selected_units.iter().take(4) {
                let Some(idx) = world.units.resolve(uid) else {
                    continue;
                };
                if self.overlay_scratch.len() + 48 >= MAX_SHAPES {
                    break;
                }
                let def = registry.get(world.units.def_id[idx]);
                let pos = world.units.pos[idx];
                let alt = world.units.altitude[idx];
                let draw_pos = pos + Vec2::new(0.0, -alt * 0.35);
                let heading = world.units.heading[idx];
                let fwd = angle_to_vec2(heading);
                let right = Vec2::new(-fwd.y, fwd.x);

                // 1) White Forward Axis (+X) & Lateral Axis (+Y)
                self.overlay_scratch.push(ShapeInstance {
                    pos: (draw_pos + fwd * (def.visual_size * 0.35)).to_array(),
                    size: [def.visual_size * 0.70, lw],
                    angle: heading,
                    kind: 2,
                    color: [1.0, 1.0, 1.0, 0.85],
                });
                self.overlay_scratch.push(ShapeInstance {
                    pos: (draw_pos + right * (def.visual_size * 0.22)).to_array(),
                    size: [def.visual_size * 0.44, lw],
                    angle: heading + std::f32::consts::FRAC_PI_2,
                    kind: 2,
                    color: [0.75, 0.75, 0.75, 0.55],
                });

                // 2) Gold Diamonds = Turret mount_offset pivots; Red Pips = Muzzle points
                for (wi, w) in def.weapons.iter().enumerate() {
                    let mpos = draw_pos + fwd * w.mount_offset[0] + right * w.mount_offset[1];
                    let tang = if wi == 0 {
                        world.units.turret_angle[idx]
                    } else {
                        world
                            .units
                            .extra_turrets[idx]
                            .get(wi - 1)
                            .map_or(heading, |e| e.angle)
                    };
                    let tf = angle_to_vec2(tang);
                    let tr = Vec2::new(-tf.y, tf.x);
                    self.overlay_scratch.push(ShapeInstance {
                        pos: mpos.to_array(),
                        size: [pip * 1.4, pip * 1.4],
                        angle: 0.785,
                        kind: 2,
                        color: [1.0, 0.84, 0.15, 0.96],
                    });
                    let muzzles = if w.muzzle_points.is_empty() {
                        vec![[w.muzzle_offset, 0.0]]
                    } else {
                        w.muzzle_points.clone()
                    };
                    for [mf, ml] in muzzles {
                        let mp = mpos + tf * mf + tr * ml;
                        self.overlay_scratch.push(ShapeInstance {
                            pos: mp.to_array(),
                            size: [pip, pip],
                            angle: 0.0,
                            kind: 0,
                            color: [1.0, 0.22, 0.20, 0.98],
                        });
                    }
                    if let Some([ef, el]) = w.eject_casing_offset {
                        let ep = mpos + tf * ef + tr * el;
                        self.overlay_scratch.push(ShapeInstance {
                            pos: ep.to_array(),
                            size: [pip * 0.9, pip * 0.9],
                            angle: 0.0,
                            kind: 2,
                            color: [1.0, 0.65, 0.20, 0.92],
                        });
                    }
                }

                // 3) Cyan Crosses + Direction Arrows = [[emitters]]
                for em in &def.emitters {
                    let (epos, eang) = if let Some(ti) = em.attach_to_turret {
                        let mo = def.weapons.get(ti).map_or([0.0, 0.0], |w| w.mount_offset);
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
                        let mp = draw_pos + fwd * mo[0] + right * mo[1];
                        (mp + tf * em.offset[0] + tr * em.offset[1], tang)
                    } else {
                        (draw_pos + fwd * em.offset[0] + right * em.offset[1], heading)
                    };
                    let dir_a = eang + em.dir_angle_deg.to_radians();
                    let dv = angle_to_vec2(dir_a);
                    self.overlay_scratch.push(ShapeInstance {
                        pos: epos.to_array(),
                        size: [pip * 1.1, pip * 1.1],
                        angle: 0.0,
                        kind: 1,
                        color: [0.22, 0.94, 1.0, 0.96],
                    });
                    self.overlay_scratch.push(ShapeInstance {
                        pos: (epos + dv * (pip * 1.3)).to_array(),
                        size: [pip * 2.2, lw],
                        angle: dir_a,
                        kind: 2,
                        color: [0.22, 0.94, 1.0, 0.85],
                    });
                }

                // 4) Emerald Squares = [[attachments]]
                for att in &def.attachments {
                    let apos = draw_pos + fwd * att.offset[0] + right * att.offset[1];
                    self.overlay_scratch.push(ShapeInstance {
                        pos: apos.to_array(),
                        size: [pip * 1.1, pip * 1.1],
                        angle: 0.0,
                        kind: 2,
                        color: [0.25, 0.98, 0.45, 0.95],
                    });
                }
            }
        }

        // Upload buffers & record draw calls
        if !self.decal_scratch.is_empty() {
            queue.write_buffer(&self.decal_buf, 0, bytemuck::cast_slice(&self.decal_scratch));
        }
        if !self.sprite_scratch.is_empty() {
            queue.write_buffer(&self.sprite_buf, 0, bytemuck::cast_slice(&self.sprite_scratch));
        }
        if !self.overlay_scratch.is_empty() {
            queue.write_buffer(&self.overlay_buf, 0, bytemuck::cast_slice(&self.overlay_scratch));
        }

        // Draw Call 1: Multi-biome animated pixel-art terrain
        rpass.set_pipeline(&self.terrain_pipeline);
        rpass.set_bind_group(0, &self.camera_bg, &[]);
        rpass.set_bind_group(1, &self.terrain_bg, &[]);
        rpass.draw(0..6, 0..1);

        // Draw Call 2: Ground decals
        if !self.decal_scratch.is_empty() {
            rpass.set_pipeline(&self.shape_pipeline);
            rpass.set_bind_group(0, &self.camera_bg, &[]);
            rpass.set_vertex_buffer(0, self.decal_buf.slice(..));
            rpass.draw(0..6, 0..self.decal_scratch.len() as u32);
        }

        // Draw Call 3: All unit shadows, hulls, buildings, and rotating turrets
        if !self.sprite_scratch.is_empty() {
            rpass.set_pipeline(&self.sprite_pipeline);
            rpass.set_bind_group(0, &self.camera_bg, &[]);
            rpass.set_bind_group(1, &self.sprite_bg, &[]);
            rpass.set_vertex_buffer(0, self.sprite_buf.slice(..));
            rpass.draw(0..6, 0..self.sprite_scratch.len() as u32);
        }

        // Draw Call 4: Smooth bilinear GPU Fog of War (zero grid lines!)
        if let Some(view_fac) = overlay.fog_perspective {
            let fidx = view_fac.0 as usize;
            if fidx < world.fog.grids.len() {
                let grid = &world.fog.grids[fidx];
                for (i, &st) in grid.iter().enumerate() {
                    let v = if st == FOG_VISIBLE {
                        255
                    } else if st == FOG_EXPLORED {
                        128
                    } else {
                        0
                    };
                    self.fog_rgba_scratch[i * 4] = v;
                }
                queue.write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &self.fog_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &self.fog_rgba_scratch,
                    wgpu::ImageDataLayout {
                        offset: 0,
                        bytes_per_row: Some(world.fog.width as u32 * 4),
                        rows_per_image: Some(world.fog.height as u32),
                    },
                    wgpu::Extent3d {
                        width: world.fog.width as u32,
                        height: world.fog.height as u32,
                        depth_or_array_layers: 1,
                    },
                );
                rpass.set_pipeline(&self.fog_pipeline);
                rpass.set_bind_group(0, &self.camera_bg, &[]);
                rpass.set_bind_group(1, &self.fog_bg, &[]);
                rpass.draw(0..6, 0..1);
            }
        }

        // Draw Call 5: Projectiles, PD lasers, shield domes, hairline ranges, nav lines, particles
        if !self.overlay_scratch.is_empty() {
            rpass.set_pipeline(&self.shape_pipeline);
            rpass.set_bind_group(0, &self.camera_bg, &[]);
            rpass.set_vertex_buffer(0, self.overlay_buf.slice(..));
            rpass.draw(0..6, 0..self.overlay_scratch.len() as u32);
        }
    }
}
