use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_core::{angle_to_vec2, visual_vertical_lift};
use ironfront_data::{AmmoCategory, DataRegistry, ProjectileKind};
use ironfront_sim::SimWorld;

use crate::camera::Camera2D;
use crate::vfx::VfxSystem;

use super::super::{RenderOverlayState, ShapeInstance, SpriteInstance, WorldRenderer, MAX_SHAPES, MAX_SPRITES};
use super::{in_bounds, is_fog_visible};

impl WorldRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn submit_projectiles_vfx_and_overlays(
        &mut self,
        camera: &Camera2D,
        world: &SimWorld,
        registry: &DataRegistry,
        atlas: &SpriteAtlas,
        vfx: &VfxSystem,
        overlay: &RenderOverlayState<'_>,
        min_b: Vec2,
        max_b: Vec2,
    ) {
        let in_view = |p: Vec2| in_bounds(p, min_b, max_b);
        let fog_visible = |p: Vec2| is_fog_visible(world, overlay, p);
        // C. Pixel-Art Projectiles (strictly culled inside Fog of War! Torpedoes are rendered underwater in ground.rs!)
        for p in &world.projectiles {
            if !p.alive
                || p.category == AmmoCategory::Torpedo
                || !in_view(p.pos)
                || !fog_visible(p.pos)
                || self.sprite_scratch.len() >= MAX_SPRITES
            {
                continue;
            }
            let angle = p.vel.to_angle();
            let custom_sprite = registry
                .get(p.source_def)
                .weapons
                .get(p.weapon_idx as usize)
                .and_then(|w| w.projectile_sprite_key.as_deref());
            // Calibrated cleanly to gun barrel bore widths (rifle tracers crisp & slim, tank shells proportional, 406mm heavy!)
            let (default_key, base_sz) = match p.category {
                AmmoCategory::Light => ("proj_light_bullet", 7.8f32),
                AmmoCategory::Medium => ("proj_medium_shell", 12.0),
                AmmoCategory::HeavyShell => ("proj_heavy_shell", 16.5),
                AmmoCategory::HeavyRailgun => ("proj_railgun", 19.5),
                AmmoCategory::Artillery => match p.kind {
                    ProjectileKind::Missile => ("proj_missile", 14.5),
                    ProjectileKind::Bomb => ("proj_bomb", 13.5),
                    _ => ("proj_heavy_shell", 15.0),
                },
                AmmoCategory::Missile => ("proj_missile", 14.0),
                AmmoCategory::Torpedo => ("proj_torpedo", 14.5),
                AmmoCategory::Beam => ("proj_laser", 18.0),
            };
            let skey = custom_sprite.unwrap_or(default_key);
            let caliber_scale = (p.visual_size[0] / 12.0).clamp(0.80, 1.28);
            let arc_scale = 1.0 + (p.height / 180.0).min(0.40);
            let sz = base_sz * caliber_scale * arc_scale;
            if p.height > 1.0 && p.ballistic_arc > 0.0 && self.decal_scratch.len() + 1 < MAX_SHAPES {
                // Crisp ground shadow on the terrain decal layer beneath units for parabolic shells & bombs
                self.decal_scratch.push(ShapeInstance {
                    pos: p.pos.to_array(),
                    size: [sz * 0.42, sz * 0.22],
                    angle,
                    kind: 0,
                    color: [0.0, 0.0, 0.0, 0.30],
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
                let ground_tier = world.map.tier_at_world(pos);
                let draw_pos = pos + Vec2::new(0.0, -visual_vertical_lift(alt, ground_tier));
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

    }
}
