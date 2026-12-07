use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_core::MovementDomain;
use ironfront_data::{AttackRangeMode, DataRegistry};
use ironfront_sim::{SimWorld, FOG_EXPLORED};

use crate::camera::Camera2D;
use crate::vfx::VfxSystem;

use super::super::{RenderOverlayState, ShapeInstance, SpriteInstance, WorldRenderer, MAX_SHAPES, MAX_SPRITES};
use super::{in_bounds, is_fog_visible};

impl WorldRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn submit_ground_and_selection(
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
                        let elev = world.map.elevation_tier_at_world(pos);
                        let r = w.range
                            * if elev.is_highland() && def.domain != MovementDomain::Air {
                                let mult = if elev == ironfront_core::ElevationTier::Peak {
                                    1.35
                                } else {
                                    1.0
                                };
                                1.0 + registry.rules.combat.highland_range_bonus * mult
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

                // Factory Rally Point Line (ONLY shown when player/Bot explicitly set a custom rally point!)
                let has_rally = world
                    .units
                    .has_rally_point
                    .get(idx)
                    .copied()
                    .unwrap_or(false);
                if def.is_building && !def.can_produce.is_empty() && has_rally {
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

        // A2. Pixel-Art Ground & Water Decals (tank treads, tire tracks, footprints, naval bow-waves & foam — drawn beneath units!)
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
            let ground_tier = world.map.tier_at_world(fx.pos);
            let tier_lift = if ground_tier >= 2 {
                (ground_tier - 1) as f32 * 4.5
            } else {
                0.0
            };
            self.sprite_scratch.push(SpriteInstance {
                pos: (fx.pos + Vec2::new(0.0, -tier_lift)).to_array(),
                size: fx.size.to_array(),
                angle: fx.angle,
                uv_min: uv.uv_min,
                uv_max: uv.uv_max,
                team_color: [fx.tint[0], fx.tint[1], fx.tint[2], 2.0 + a.clamp(0.0, 1.0)],
            });
        }

        // A3. Submerged Underwater Torpedoes (drawn UNDERNEATH surface ships with translucent underwater teal tint!)
        let torp_uv = atlas.uv("proj_torpedo");
        for p in &world.projectiles {
            if !p.alive
                || p.category != ironfront_data::AmmoCategory::Torpedo
                || !in_view(p.pos)
                || !fog_visible(p.pos)
                || self.sprite_scratch.len() >= MAX_SPRITES
            {
                continue;
            }
            let sz = 14.5;
            self.sprite_scratch.push(SpriteInstance {
                pos: p.pos.to_array(),
                size: [sz, sz],
                angle: p.vel.to_angle(),
                uv_min: torp_uv.uv_min,
                uv_max: torp_uv.uv_max,
                // Submerged translucent aqua-teal tint matching underwater submarines!
                team_color: [0.62, 0.88, 0.96, 2.0 + 0.56],
            });
        }

    }
}
