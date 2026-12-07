use crate::canvas::PixelCanvas;

#[inline]
fn hash_f(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}

#[inline]
fn blend_px(c: &mut PixelCanvas, x: i32, y: i32, col: [u8; 4]) {
    if x < 0 || y < 0 || (x as usize) >= c.width || (y as usize) >= c.height || col[3] == 0 {
        return;
    }
    let idx = y as usize * c.width + x as usize;
    let dst = c.pixels[idx];
    let sa = col[3] as f32 / 255.0;
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.001 {
        return;
    }
    let mix = |s: u8, d: u8| -> u8 {
        ((s as f32 * sa + d as f32 * da * (1.0 - sa)) / out_a).clamp(0.0, 255.0) as u8
    };
    c.pixels[idx] = [
        mix(col[0], dst[0]),
        mix(col[1], dst[1]),
        mix(col[2], dst[2]),
        (out_a * 255.0).clamp(0.0, 255.0) as u8,
    ];
}

/// Appends 14 pixel-art environmental movement, naval wave/foam, and air VFX sprites into `out`.
pub fn append_env_vfx_sprites(out: &mut Vec<(&'static str, usize, usize, Vec<u8>)>) {
    let mut push = |key: &'static str, c: PixelCanvas| {
        let mut rgba = Vec::with_capacity(c.pixels.len() * 4);
        for p in &c.pixels {
            rgba.extend_from_slice(p);
        }
        out.push((key, c.width, c.height, rgba));
    };

    // Ground tracks & footprints (grayscale/white alpha masks -> tinted dynamically per terrain biome!)
    push("fx_tread_tank", draw_tread_tank());
    push("fx_tread_wheel", draw_tread_wheel());
    push("fx_mech_footprint", draw_mech_footprint());
    push("fx_boot_print", draw_boot_print());

    // Naval bow-wave V-crest, lacy sea-foam wakes, broken water ripples & submarine bubbles
    push("fx_bow_wave", draw_bow_wave());
    push("fx_wake_foam_0", draw_wake_foam(401));
    push("fx_wake_foam_1", draw_wake_foam(509));
    push("fx_wake_foam_2", draw_wake_foam(617));
    push("fx_water_ripple_0", draw_water_ripple(0));
    push("fx_water_ripple_1", draw_water_ripple(1));
    push("fx_water_ripple_2", draw_water_ripple(2));
    push("fx_bubble_cluster", draw_bubble_cluster());

    // Air rotor downwash spiral & continuous jet wingtip contrail ribbon
    push("fx_rotor_wash", draw_rotor_wash());
    push("fx_contrail_seg", draw_contrail_seg());

    // Hexagonal energy-shield impact ripple & crackling plasma arc (4 frames!)
    push("fx_shield_hit_0", draw_shield_hit(0));
    push("fx_shield_hit_1", draw_shield_hit(1));
    push("fx_shield_hit_2", draw_shield_hit(2));
    push("fx_shield_hit_3", draw_shield_hit(3));

    // Supersonic jet afterburner Mach-diamond flame plumes (3 flickering frames, facing +X -> flame trails -X!)
    push("fx_jet_flame_0", draw_jet_flame(0));
    push("fx_jet_flame_1", draw_jet_flame(1));
    push("fx_jet_flame_2", draw_jet_flame(2));
}

/// 32x32 Twin heavy steel-grouser tank tread impression (facing +X).
/// Softly feathered at x=0..4 & x=28..32 so sequential distance-stepped segments join seamlessly!
fn draw_tread_tank() -> PixelCanvas {
    let mut c = PixelCanvas::new(32);
    for &(y_min, y_max) in &[(4i32, 11i32), (20i32, 27i32)] {
        for x in 1..31i32 {
            // Smooth feather on leading/trailing ends for seamless continuous tread ribbons
            let end_fade = if x < 5 {
                (x as f32) / 5.0
            } else if x > 26 {
                ((31 - x) as f32) / 5.0
            } else {
                1.0
            };
            // Stamped steel grouser cleat pattern every 4 pixels (2px deep cleat, 2px lighter ridge)
            let phase = x % 4;
            let is_cleat = phase == 0 || phase == 1;
            for y in y_min..=y_max {
                let edge_y = y == y_min || y == y_max;
                let center_gap = y == (y_min + y_max) / 2;
                let n = hash_f(x, y, 71);
                let (v, base_a) = if is_cleat {
                    if center_gap {
                        (215u8, 130.0f32)
                    } else if edge_y {
                        (180u8, 175.0)
                    } else {
                        (235u8, 225.0)
                    }
                } else if edge_y {
                    (205u8, 110.0)
                } else {
                    (250u8, 82.0 + n * 28.0)
                };
                let a = (base_a * end_fade).clamp(0.0, 255.0) as u8;
                blend_px(&mut c, x, y, [v, v, v, a]);
            }
        }
    }
    c
}

/// 32x32 Sleek twin chevron-lug wheeled tire track impression (facing +X).
fn draw_tread_wheel() -> PixelCanvas {
    let mut c = PixelCanvas::new(32);
    for &(y_min, y_max) in &[(6i32, 10i32), (21i32, 25i32)] {
        let yc = (y_min + y_max) / 2;
        for x in 2..30i32 {
            let end_fade = if x < 6 {
                ((x - 1) as f32) / 5.0
            } else if x > 25 {
                ((30 - x) as f32) / 5.0
            } else {
                1.0
            };
            for y in y_min..=y_max {
                let dy = (y - yc).abs();
                // Angled chevron lug pattern
                let chevron = (x + dy) % 4;
                let a_base = if chevron == 0 || chevron == 1 {
                    215.0f32
                } else {
                    70.0
                };
                let v = if dy == 0 { 215u8 } else { 242u8 };
                let a = (a_base * end_fade).clamp(0.0, 255.0) as u8;
                blend_px(&mut c, x, y, [v, v, v, a]);
            }
        }
    }
    c
}

/// 24x24 Heavy armored biped 3-toe mechanical stomp footprint (facing +X).
fn draw_mech_footprint() -> PixelCanvas {
    let mut c = PixelCanvas::new(24);
    // Heel stabilizer pad (x=4..11, y=7..16)
    for y in 7..=16i32 {
        for x in 4..=11i32 {
            let edge = x == 4 || x == 11 || y == 7 || y == 16;
            let v = if edge { 200u8 } else { 245u8 };
            let a = if edge { 170u8 } else { 225u8 };
            blend_px(&mut c, x, y, [v, v, v, a]);
        }
    }
    // 3 articulated forward armored toes
    for &(ty_min, ty_max, tx_end) in &[(4i32, 8i32, 19i32), (10, 14, 21), (16, 20, 19)] {
        for y in ty_min..=ty_max {
            for x in 12..=tx_end {
                let edge = x == tx_end || y == ty_min || y == ty_max;
                let a = if edge { 155u8 } else { 220u8 };
                blend_px(&mut c, x, y, [235, 235, 235, a]);
            }
        }
    }
    c
}

/// 16x16 Crisp infantry boot sole impression (facing +X).
fn draw_boot_print() -> PixelCanvas {
    let mut c = PixelCanvas::new(16);
    // Heel (x=3..6, y=5..10)
    for y in 6..=10i32 {
        for x in 3..=6i32 {
            blend_px(&mut c, x, y, [230, 230, 230, 210]);
        }
    }
    // Forefoot sole (x=8..13, y=5..11)
    for y in 5..=11i32 {
        for x in 8..=13i32 {
            if (x == 13 && (y == 5 || y == 11)) || (x == 8 && (y == 5 || y == 11)) {
                continue;
            }
            blend_px(&mut c, x, y, [242, 242, 242, 225]);
        }
    }
    c
}

/// 48x48 Crisp white V-shaped naval prow bow-wave crest (facing +X)!
/// Sharp frothing white crest at the bow parting into twin turbulent V-arms + stray sea spray droplets!
fn draw_bow_wave() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let apex_x = 39.0f32;
    let apex_y = 24.0f32;

    for y in 0..48i32 {
        for x in 0..48i32 {
            let fx = x as f32;
            let fy = y as f32;
            let back = apex_x - fx; // 0 at bow tip, increases aft
            if back < -3.5 || back > 36.0 {
                continue;
            }
            let ay = (fy - apex_y).abs();
            // Swept hydrodynamic Kelvin-like V curve (`y_arm ~ 2.2 + 0.52 * back^0.94`)
            let arm_y = if back <= 0.0 {
                (2.4 + back * 0.7).max(0.0)
            } else {
                2.0 + back.powf(0.95) * 0.56
            };
            let dist_arm = (ay - arm_y).abs();
            let n = hash_f(x, y, 811);
            let along_t = (back / 36.0).clamp(0.0, 1.0);
            let arm_width = 2.6 + along_t * 3.8 + (n - 0.5) * 1.4;

            // Main frothy white V-crest arms
            if dist_arm < arm_width {
                let core = 1.0 - (dist_arm / arm_width);
                let tail_fade = (1.0 - along_t * along_t).clamp(0.0, 1.0);
                // Break up outer wake edges with organic pixel dither
                if core < 0.35 && n > core * 2.6 {
                    continue;
                }
                let col = if core > 0.55 {
                    [246, 253, 255, (235.0 * tail_fade) as u8]
                } else if core > 0.25 {
                    [196, 240, 252, (185.0 * tail_fade) as u8]
                } else {
                    [125, 214, 242, (118.0 * tail_fade) as u8]
                };
                blend_px(&mut c, x, y, col);
            } else if ay < arm_y && back > 2.0 && back < 26.0 {
                // Soft lacy turquoise churn right inside the bow pocket
                let inner_d = arm_y - ay;
                if inner_d < 4.5 && n > 0.58 {
                    let fade = (1.0 - back / 26.0) * (1.0 - inner_d / 4.5);
                    blend_px(&mut c, x, y, [178, 234, 248, (115.0 * fade) as u8]);
                }
            }

            // Crisp bright spray droplets bursting slightly ahead/outside the V-crest!
            if back > -2.0 && back < 18.0 && ay > arm_y + 1.5 && ay < arm_y + 5.5 && n > 0.91 {
                blend_px(&mut c, x, y, [242, 252, 255, 195]);
            }
        }
    }
    c
}

/// 32x32 Lacy dithered pixel-art ocean foam web patch (for dissolving ship wakes — ZERO round blobs!).
fn draw_wake_foam(seed: u32) -> PixelCanvas {
    let mut c = PixelCanvas::new(32);
    let cx = 16.0f32;
    let cy = 16.0f32;
    for y in 0..32i32 {
        for x in 0..32i32 {
            // Elongated horizontal streak silhouette (facing +X along ship wake)
            let dx = (x as f32 - cx) / 14.0;
            let dy = (y as f32 - cy) / 9.5;
            let ang = dy.atan2(dx);
            let wobble = 0.80 + 0.20 * (ang * 3.0 + seed as f32).sin() + 0.14 * (ang * 6.0 - seed as f32).cos();
            let r = (dx * dx + dy * dy).sqrt() / wobble;
            if r > 1.0 {
                continue;
            }
            // Cellular foam-lace holes so it reads like real bubbling seawater foam!
            let cell = hash_f(x / 2, y / 2, seed ^ 19);
            let fine = hash_f(x, y, seed ^ 73);
            let density = (1.0 - r) * 0.85 + cell * 0.45;
            if density < 0.48 || (r > 0.55 && fine > density) {
                continue;
            }
            let col = if density > 0.92 && fine > 0.35 {
                [245, 253, 255, 215]
            } else if density > 0.68 {
                [198, 240, 252, 160]
            } else {
                [136, 218, 244, 105]
            };
            blend_px(&mut c, x, y, col);
        }
    }
    c
}

/// 32x32 3-frame expanding segmented pixel-art water wave ripple (broken natural wavelets, NOT a geometric ring!).
fn draw_water_ripple(frame: usize) -> PixelCanvas {
    let mut c = PixelCanvas::new(32);
    let cx = 15.5f32;
    let cy = 15.5f32;
    let target_r = match frame {
        0 => 5.5f32,
        1 => 9.8,
        _ => 13.5,
    };
    let thickness = match frame {
        0 => 1.8f32,
        1 => 1.6,
        _ => 1.3,
    };
    let alpha_scale = match frame {
        0 => 1.0f32,
        1 => 0.78,
        _ => 0.46,
    };

    for y in 0..32i32 {
        for x in 0..32i32 {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let r = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);
            // Organic wave distortion + 4 natural breaks around the circumference so it never looks like a UI circle!
            let wave_r = target_r + (ang * 3.0 + frame as f32 * 1.4).sin() * 0.85;
            let gap = (ang * 4.0 + frame as f32 * 0.9).sin();
            if gap < -0.52 {
                continue;
            }
            let d = (r - wave_r).abs();
            if d > thickness {
                continue;
            }
            let n = hash_f(x, y, 900 + frame as u32 * 31);
            if d > thickness * 0.6 && n > 0.55 {
                continue;
            }
            // NW sunlit crest highlight vs SE softer aqua wave
            let lit = (-dx - dy) / target_r.max(1.0);
            let col = if lit > 0.15 {
                [238, 251, 255, (210.0 * alpha_scale) as u8]
            } else {
                [148, 224, 248, (155.0 * alpha_scale) as u8]
            };
            blend_px(&mut c, x, y, col);
        }
    }
    c
}

/// 24x24 Rising underwater bubble cluster with crisp specular pixels (for submarines & torpedoes!).
fn draw_bubble_cluster() -> PixelCanvas {
    let mut c = PixelCanvas::new(24);
    let bubbles = [
        (12.0f32, 11.0f32, 3.2f32),
        (7.5, 15.5, 2.3),
        (16.5, 14.5, 2.5),
        (11.0, 6.0, 1.8),
        (15.5, 8.0, 1.5),
    ];
    for (bx, by, br) in bubbles {
        let min_x = (bx - br - 1.0).floor() as i32;
        let max_x = (bx + br + 1.0).ceil() as i32;
        let min_y = (by - br - 1.0).floor() as i32;
        let max_y = (by + br + 1.0).ceil() as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = x as f32 - bx;
                let dy = y as f32 - by;
                let d = (dx * dx + dy * dy).sqrt();
                if d > br {
                    continue;
                }
                if d > br - 1.15 {
                    blend_px(&mut c, x, y, [188, 242, 255, 200]);
                } else if dx < -0.1 && dy < -0.1 && d < br * 0.55 {
                    blend_px(&mut c, x, y, [250, 254, 255, 235]);
                } else {
                    blend_px(&mut c, x, y, [120, 212, 245, 72]);
                }
            }
        }
    }
    c
}

/// 48x48 3-arm pixel-art spiral rotor/hover downwash vortex (rotates smoothly under VTOL aircraft!).
fn draw_rotor_wash() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let cx = 23.5f32;
    let cy = 23.5f32;
    for y in 0..48i32 {
        for x in 0..48i32 {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let r = (dx * dx + dy * dy).sqrt();
            if r < 6.0 || r > 22.0 {
                continue;
            }
            let ang = dy.atan2(dx);
            // 3 logarithmic spiral arms with dithered wispy dust streaks
            let spiral = ((ang * 3.0 + r * 0.34).sin() + 1.0) * 0.5;
            let radial_env = ((r - 6.0) / 6.0).clamp(0.0, 1.0) * ((22.0 - r) / 8.0).clamp(0.0, 1.0);
            let n = hash_f(x, y, 777);
            if spiral < 0.62 || n > spiral * radial_env * 1.45 {
                continue;
            }
            let a = ((spiral - 0.55) * 2.2 * radial_env * 210.0).clamp(0.0, 220.0) as u8;
            blend_px(&mut c, x, y, [242, 245, 248, a]);
        }
    }
    c
}

/// 32x32 Sleek continuous tapered wingtip vapor contrail segment (facing +X).
fn draw_contrail_seg() -> PixelCanvas {
    let mut c = PixelCanvas::new(32);
    for y in 8..24i32 {
        for x in 0..32i32 {
            let nx = (x as f32 - 15.5) / 15.5;
            let ny = (y as f32 - 15.5) / 6.0;
            let env = (1.0 - nx * nx).clamp(0.0, 1.0) * (1.0 - ny * ny).clamp(0.0, 1.0);
            if env <= 0.08 {
                continue;
            }
            let n = hash_f(x, y, 313);
            if env < 0.35 && n > env * 2.4 {
                continue;
            }
            let a = (env * env * 215.0).clamp(0.0, 220.0) as u8;
            blend_px(&mut c, x, y, [244, 249, 255, a]);
        }
    }
    c
}

/// 48x48 4-frame hexagonal plasma shield impact burst + crackling electric arcs (NO flat circles!).
fn draw_shield_hit(frame: u32) -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let cx = 23.5f32;
    let cy = 23.5f32;
    let f = frame as f32;
    // Expanding hex-cell ripple radius & fade per frame
    let target_r = 7.0 + f * 5.0;
    let band_w = 5.5 - f * 0.6;
    let frame_alpha = match frame {
        0 => 1.0f32,
        1 => 0.90,
        2 => 0.68,
        _ => 0.42,
    };
    let s3 = 1.7320508f32;

    for y in 0..48i32 {
        for x in 0..48i32 {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let r = (dx * dx + dy * dy).sqrt();
            if r > 22.5 {
                continue;
            }
            // Exact hexagonal lattice distance in pixel space (cell size ~7px)
            let px = dx / 6.5;
            let py = dy / 6.5;
            let gx = (px + 0.5).rem_euclid(1.0) - 0.5;
            let gy = (py + 0.5 * s3).rem_euclid(s3) - 0.5 * s3;
            let hx = (px).rem_euclid(1.0) - 0.5;
            let hy = (py).rem_euclid(s3) - 0.5 * s3;
            let da = (gx * gx + gy * gy).sqrt();
            let db = (hx * hx + hy * hy).sqrt();
            let (lx, ly) = if da < db { (gx.abs(), gy.abs()) } else { (hx.abs(), hy.abs()) };
            let hex_d = lx.max(lx * 0.5 + ly * 0.8660254);
            let on_hex_edge = hex_d > 0.39 && hex_d < 0.52;

            // Core impact flash on frames 0..1
            let core = if frame <= 1 && r < (8.5 - f * 3.0) {
                (1.0 - r / (8.5 - f * 3.0)).clamp(0.0, 1.0)
            } else {
                0.0
            };

            // Expanding jagged hex-lattice deflection wave
            let wave = (1.0 - (r - target_r).abs() / band_w).clamp(0.0, 1.0);
            let ang = dy.atan2(dx);
            // 6 directional electric arc spokes crackling across the shield surface
            let spoke = ((ang * 6.0 + f * 0.65 + (r * 0.35).sin() * 0.9).cos()).abs();
            let is_arc = spoke > 0.92 && r > 3.0 && r < target_r + 6.5;
            let n = hash_f(x, y, 911 + frame * 37);

            if core > 0.15 {
                let a = (core * 245.0 * frame_alpha) as u8;
                blend_px(&mut c, x, y, [235, 252, 255, a]);
            }
            if wave > 0.08 && on_hex_edge {
                let intensity = (wave * (0.72 + n * 0.28) * frame_alpha).clamp(0.0, 1.0);
                let col = if intensity > 0.65 {
                    [205, 250, 255, (intensity * 240.0) as u8]
                } else {
                    [72, 224, 255, (intensity * 215.0) as u8]
                };
                blend_px(&mut c, x, y, col);
            } else if wave > 0.35 && n > 0.72 {
                // Faint crystalline cell shimmer inside illuminated hexes
                let a = ((wave - 0.25) * 95.0 * frame_alpha).clamp(0.0, 110.0) as u8;
                blend_px(&mut c, x, y, [88, 226, 255, a]);
            }
            if is_arc && n > 0.28 {
                let a = ((1.0 - (r / 23.0)) * 225.0 * frame_alpha).clamp(0.0, 235.0) as u8;
                blend_px(&mut c, x, y, [215, 252, 255, a]);
            }
        }
    }
    c
}

/// 32x32 Supersonic jet afterburner plume with blue-white plasma throat & flickering Mach shock diamonds!
/// Oriented along +X: nozzle starts at x=28 (right) and supersonic exhaust trails left toward x=1.
fn draw_jet_flame(frame: u32) -> PixelCanvas {
    let mut c = PixelCanvas::new(32);
    let cy = 15.5f32;
    let phase = frame as f32 * 2.1;
    let tip_jitter = match frame % 3 {
        0 => 0.0f32,
        1 => 2.0,
        _ => -1.5,
    };
    for x in 1..30i32 {
        // u = 0 at nozzle (x=29), u = 1 at far tail tip (x=1)
        let u = ((29.0 - x as f32) / (28.0 + tip_jitter)).clamp(0.0, 1.0);
        if u >= 1.0 {
            continue;
        }
        // Tapered supersonic plume envelope with Mach shock-diamond pinching
        let diamond_wave = ((u * 3.14159 * 3.6 + phase * 0.4).sin()).abs();
        let half_w = (5.8 * (1.0 - u).powf(0.72) * (0.78 + 0.22 * diamond_wave)).max(0.6);
        for y in 4..28i32 {
            let dy = (y as f32 - cy).abs();
            if dy > half_w + 1.4 {
                continue;
            }
            let radial = (1.0 - dy / (half_w + 0.8)).clamp(0.0, 1.0);
            let n = hash_f(x, y, 541 + frame * 53);
            let tail_fade = (1.0 - u).powf(0.85);

            // 1) Outer soft heat-halo glow (warm amber-violet -> soft cyan edge)
            if dy <= half_w + 1.2 {
                let outer_a = (radial * tail_fade * 145.0 * (0.8 + n * 0.2)).clamp(0.0, 170.0) as u8;
                let outer_col = if u < 0.35 {
                    [110, 185, 255, outer_a]
                } else {
                    [255, 138, 42, outer_a]
                };
                blend_px(&mut c, x, y, outer_col);
            }

            // 2) Inner bright flame body
            if dy <= half_w * 0.72 {
                let core_r = (1.0 - dy / (half_w * 0.72).max(0.5)).clamp(0.0, 1.0);
                // Shock diamond hotspots at u ≈ 0.22, 0.50, 0.74
                let d1 = (1.0 - ((u - 0.20).abs() / 0.11)).clamp(0.0, 1.0);
                let d2 = (1.0 - ((u - 0.48).abs() / 0.11)).clamp(0.0, 1.0);
                let d3 = (1.0 - ((u - 0.72).abs() / 0.09)).clamp(0.0, 1.0);
                let diamond = d1.max(d2 * 0.85).max(d3 * 0.65);

                let col = if u < 0.18 && core_r > 0.25 {
                    // White-blue superheated turbine throat
                    [235, 250, 255, (245.0 * core_r) as u8]
                } else if diamond > 0.35 && core_r > 0.30 {
                    // Crisp glowing Mach shock diamond!
                    [255, 246, 205, (235.0 * diamond * core_r * tail_fade.max(0.4)) as u8]
                } else if u < 0.42 {
                    // Blue-cyan inner jet core transitioning to gold
                    [155, 224, 255, (215.0 * core_r * tail_fade) as u8]
                } else {
                    // Golden-amber afterburner tail
                    [255, 186, 72, (200.0 * core_r * tail_fade * (0.78 + n * 0.22)) as u8]
                };
                blend_px(&mut c, x, y, col);
            }
        }
    }
    c
}
