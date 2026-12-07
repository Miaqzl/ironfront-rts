use crate::canvas::PixelCanvas;

/// Deterministic integer hash -> 0.0..1.0 for crisp pixel-art organic shapes (no blurry smooth gradients!).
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
        ((s as f32 * sa + d as f32 * da * (1.0 - sa)) / out_a)
            .clamp(0.0, 255.0) as u8
    };
    c.pixels[idx] = [
        mix(col[0], dst[0]),
        mix(col[1], dst[1]),
        mix(col[2], dst[2]),
        (out_a * 255.0).clamp(0.0, 255.0) as u8,
    ];
}

/// Draw a pixel-art shaded puff lobe (stepped pixel-art lighting: top-left bright, bottom-right dark + dithered rim).
#[allow(clippy::too_many_arguments)]
fn draw_puff_lobe(
    c: &mut PixelCanvas,
    cx: f32,
    cy: f32,
    r: f32,
    hi: [u8; 4],
    mid: [u8; 4],
    dark: [u8; 4],
    seed: u32,
) {
    let min_x = (cx - r - 1.0).floor() as i32;
    let max_x = (cx + r + 1.0).ceil() as i32;
    let min_y = (cy - r - 1.0).floor() as i32;
    let max_y = (cy + r + 1.0).ceil() as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let ang = dy.atan2(dx);
            // Jagged organic pixel-art silhouette perturbation
            let wobble = 0.86
                + 0.14 * (ang * 5.0 + seed as f32).sin()
                + 0.10 * (ang * 9.0 - seed as f32 * 0.7).cos();
            let dist = (dx * dx + dy * dy).sqrt() / (r * wobble).max(0.5);
            if dist > 1.0 {
                continue;
            }
            let n = hash_f(x, y, seed);
            // Crisp Bayer-like dither on outer edge
            if dist > 0.84 && n > (1.0 - dist) * 6.2 {
                continue;
            }
            let light = (-dx - dy) / (r * 1.35).max(1.0);
            let col = if light > 0.25 && dist < 0.72 {
                hi
            } else if light < -0.18 || dist > 0.76 {
                dark
            } else {
                mid
            };
            blend_px(c, x, y, col);
        }
    }
}

/// Draw a crisp pixel-art line segment with optional width.
fn draw_line(c: &mut PixelCanvas, x0: f32, y0: f32, x1: f32, y1: f32, w: i32, col: [u8; 4]) {
    let steps = (x1 - x0).abs().max((y1 - y0).abs()).ceil().max(1.0) as i32;
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let px = (x0 + (x1 - x0) * t).round() as i32;
        let py = (y0 + (y1 - y0) * t).round() as i32;
        if w <= 1 {
            blend_px(c, px, py, col);
        } else {
            let r = w / 2;
            for oy in -r..=r {
                for ox in -r..=r {
                    blend_px(c, px + ox, py + oy, col);
                }
            }
        }
    }
}

/// Returns all 35 built-in pixel-art ordnance, explosion, impact, smoke, crater & resource vein sprites.
/// Each returns `(key, width, height, rgba_bytes)` and can be overridden by `assets/sprites/custom/<key>.png`.
pub fn generate_vfx_sprites() -> Vec<(&'static str, usize, usize, Vec<u8>)> {
    let mut out = Vec::with_capacity(36);
    let mut push = |key: &'static str, c: PixelCanvas| {
        let mut rgba = Vec::with_capacity(c.pixels.len() * 4);
        for p in &c.pixels {
            rgba.extend_from_slice(p);
        }
        out.push((key, c.width, c.height, rgba));
    };

    // 1. 11 Detailed Pixel-Art Projectiles (48x48, facing +X — distinct Light / Medium / Heavy / Special silhouettes!)
    push("proj_bullet", draw_proj_bullet());
    push("proj_light_bullet", draw_proj_light_bullet());
    push("proj_shell", draw_proj_shell());
    push("proj_medium_shell", draw_proj_shell());
    push("proj_heavy_shell", draw_proj_heavy_shell());
    push("proj_missile", draw_proj_missile());
    push("proj_torpedo", draw_proj_torpedo());
    push("proj_bomb", draw_proj_bomb());
    push("proj_railgun", draw_proj_railgun());
    push("proj_plasma", draw_proj_plasma());
    push("proj_laser", draw_proj_laser());

    // 2. 6-Frame Pixel-Art High-Explosive Fireball (64x64)
    for f in 0..6 {
        let key = match f {
            0 => "fx_exp_he_0",
            1 => "fx_exp_he_1",
            2 => "fx_exp_he_2",
            3 => "fx_exp_he_3",
            4 => "fx_exp_he_4",
            _ => "fx_exp_he_5",
        };
        push(key, draw_exp_he_frame(f));
    }

    // 3. 5-Frame Pixel-Art Naval Water Geyser Splash (64x64)
    for f in 0..5 {
        let key = match f {
            0 => "fx_exp_water_0",
            1 => "fx_exp_water_1",
            2 => "fx_exp_water_2",
            3 => "fx_exp_water_3",
            _ => "fx_exp_water_4",
        };
        push(key, draw_exp_water_frame(f));
    }

    // 4. 4-Frame Pixel-Art Bullet/Metal Ricochet Sparks (48x48)
    for f in 0..4 {
        let key = match f {
            0 => "fx_hit_spark_0",
            1 => "fx_hit_spark_1",
            2 => "fx_hit_spark_2",
            _ => "fx_hit_spark_3",
        };
        push(key, draw_hit_spark_frame(f));
    }

    // 5. 4-Frame Pixel-Art Railgun/Plasma/Shield Electric Impact (48x48)
    for f in 0..4 {
        let key = match f {
            0 => "fx_hit_energy_0",
            1 => "fx_hit_energy_1",
            2 => "fx_hit_energy_2",
            _ => "fx_hit_energy_3",
        };
        push(key, draw_hit_energy_frame(f));
    }

    // 5b. 4-Frame Pixel-Art Jagged Shockwave Pressure Ring (64x64 — replaces flat geometric rings!)
    for f in 0..4 {
        let key = match f {
            0 => "fx_shockwave_0",
            1 => "fx_shockwave_1",
            2 => "fx_shockwave_2",
            _ => "fx_shockwave_3",
        };
        push(key, draw_shockwave_frame(f));
    }

    // 5c. 3-Frame Pixel-Art Bullet/Shell Earthen Dust Impact Puff (48x48)
    for f in 0..3 {
        let key = match f {
            0 => "fx_dust_hit_0",
            1 => "fx_dust_hit_1",
            _ => "fx_dust_hit_2",
        };
        push(key, draw_dust_hit_frame(f));
    }

    // 5d. Hypervelocity Railgun Mach Condensation Ring (48x48)
    push("fx_mach_ring", draw_mach_ring());

    // 6. 2-Variant Pixel-Art Cannon Muzzle Blast (48x48, facing +X)
    push("fx_muzzle_0", draw_muzzle_frame(0));
    push("fx_muzzle_1", draw_muzzle_frame(1));

    // 7. 3-Variant Volumetric Pixel-Art Smoke Puffs (32x32)
    push("fx_smoke_0", draw_smoke_puff(101));
    push("fx_smoke_1", draw_smoke_puff(202));
    push("fx_smoke_2", draw_smoke_puff(303));

    // 8. 2-Variant Pixel-Art Ground Scorch Craters (48x48)
    push("fx_crater_0", draw_crater(17));
    push("fx_crater_1", draw_crater(73));

    // 9. Strategic Resource Vein Ore Deposit (64x64)
    push("fx_resource_vein", draw_resource_vein());

    // 10. 14 Pixel-Art Movement Treads, Footprints, Naval Bow-Waves, Sea Foam, Water Ripples & Air Wash
    crate::vfx_sprites_env::append_env_vfx_sprites(&mut out);

    out
}

// ============================================================================
// 1. PIXEL-ART PROJECTILES (48x48, facing +X)
// ============================================================================

fn draw_proj_bullet() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    // Tapering fiery tracer tail (x=4..32)
    for x in 4..34 {
        let t = (x - 4) as f32 / 30.0;
        let a = (t * t * 210.0) as u8;
        blend_px(&mut c, x, 22, [255, 130, 32, a / 2]);
        blend_px(&mut c, x, 23, [255, 196, 72, a]);
        blend_px(&mut c, x, 24, [255, 245, 180, (a as u16 * 5 / 4).min(255) as u8]);
        blend_px(&mut c, x, 25, [255, 196, 72, a]);
        blend_px(&mut c, x, 26, [255, 130, 32, a / 2]);
    }
    // Crisp brass/copper jacketed AP slug (x=31..43)
    c.rect(31, 22, 8, 5, [190, 128, 38, 255]);
    c.rect(32, 23, 8, 3, [255, 232, 138, 255]);
    c.rect(38, 23, 5, 3, [255, 252, 225, 255]);
    c.set(43, 24, [255, 255, 255, 255]);
    c
}

/// Razor-thin light rifle / HMG tracer dart (5.56mm–20mm): crisp golden-white needle silhouette.
fn draw_proj_light_bullet() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    for x in 10..37 {
        let t = (x - 10) as f32 / 27.0;
        let a = (t * t * 215.0) as u8;
        blend_px(&mut c, x, 23, [255, 195, 76, a / 2]);
        blend_px(&mut c, x, 24, [255, 244, 185, a]);
        blend_px(&mut c, x, 25, [255, 195, 76, a / 2]);
    }
    c.rect(35, 23, 6, 3, [215, 152, 48, 255]);
    c.rect(37, 23, 5, 2, [255, 242, 168, 255]);
    c.rect(41, 24, 3, 1, [255, 255, 240, 255]);
    c
}

/// Massive heavy battleship / siege artillery shell (155mm–406mm): dark steel ogive, gold bands & roaring tail!
fn draw_proj_heavy_shell() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    // Thick roaring propellant wake (x=1..18)
    draw_puff_lobe(&mut c, 7.0, 24.0, 6.2, [255, 224, 118, 200], [245, 128, 32, 185], [160, 48, 18, 120], 31);
    draw_puff_lobe(&mut c, 13.0, 24.0, 5.2, [255, 252, 220, 245], [255, 190, 60, 225], [230, 88, 20, 175], 32);
    // Chunky armored heavy shell body (x=15..45)
    c.rect(15, 18, 21, 13, [20, 22, 26, 255]);
    c.rect(16, 19, 19, 11, [68, 76, 86, 255]);
    c.rect(16, 19, 19, 3, [146, 158, 172, 255]);
    c.rect(16, 27, 19, 3, [38, 42, 48, 255]);
    // Dual copper/gold driving bands + crimson HE warhead stripe
    c.rect(18, 19, 3, 11, [224, 158, 56, 255]);
    c.rect(23, 19, 2, 11, [224, 158, 56, 255]);
    c.rect(29, 19, 5, 11, [212, 54, 38, 255]);
    c.rect(29, 19, 5, 3, [250, 112, 74, 255]);
    // Heavy tapered AP nose cap
    c.rect(35, 19, 4, 11, [196, 184, 138, 255]);
    c.rect(35, 20, 4, 3, [248, 240, 204, 255]);
    c.rect(39, 20, 4, 9, [226, 214, 166, 255]);
    c.rect(43, 22, 3, 5, [255, 248, 220, 255]);
    c.set(46, 24, [255, 255, 255, 255]);
    c
}

fn draw_proj_shell() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    // Hot burning propellant tracer wake (x=2..22)
    for x in 2..22 {
        let t = (x - 2) as f32 / 20.0;
        let a = (t * 195.0) as u8;
        blend_px(&mut c, x, 21, [235, 95, 24, a / 2]);
        blend_px(&mut c, x, 22, [255, 155, 42, a]);
        blend_px(&mut c, x, 23, [255, 225, 110, a]);
        blend_px(&mut c, x, 24, [255, 250, 210, a]);
        blend_px(&mut c, x, 25, [255, 225, 110, a]);
        blend_px(&mut c, x, 26, [255, 155, 42, a]);
        blend_px(&mut c, x, 27, [235, 95, 24, a / 2]);
    }
    // Heavy steel artillery shell casing & ogive (x=20..44)
    c.rect(20, 20, 16, 9, [26, 28, 32, 255]); // dark outline
    c.rect(21, 21, 15, 7, [76, 84, 92, 255]); // gunmetal body
    c.rect(21, 21, 15, 2, [142, 152, 162, 255]); // top specular highlight
    c.rect(21, 26, 15, 2, [44, 48, 54, 255]); // underside shadow
    // Copper driving band + crimson HE warhead stripe
    c.rect(23, 21, 3, 7, [208, 134, 54, 255]);
    c.rect(31, 21, 4, 7, [205, 58, 42, 255]);
    c.rect(31, 21, 4, 2, [245, 108, 72, 255]);
    // Tapered armor-piercing ogive tip
    c.rect(36, 21, 4, 7, [188, 174, 128, 255]);
    c.rect(36, 22, 4, 2, [246, 236, 198, 255]);
    c.rect(40, 22, 3, 5, [224, 212, 166, 255]);
    c.rect(43, 23, 2, 3, [255, 248, 225, 255]);
    c
}

fn draw_proj_missile() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    // Blazing rocket motor exhaust plume (x=1..18)
    draw_puff_lobe(&mut c, 7.0, 24.0, 5.5, [255, 210, 90, 215], [245, 110, 28, 190], [180, 48, 18, 120], 11);
    draw_puff_lobe(&mut c, 13.0, 24.0, 4.5, [255, 252, 215, 245], [255, 186, 56, 230], [230, 88, 22, 180], 22);
    // Rear cruciform stabilizer fins (top & bottom)
    c.rect(17, 15, 7, 4, [42, 48, 40, 255]);
    c.rect(18, 16, 5, 2, [88, 98, 82, 255]);
    c.rect(17, 29, 7, 4, [42, 48, 40, 255]);
    c.rect(18, 30, 5, 2, [68, 76, 62, 255]);
    // Missile cylindrical fuselage (white/light-olive military body)
    c.rect(16, 20, 22, 9, [24, 28, 26, 255]);
    c.rect(17, 21, 20, 7, [168, 174, 162, 255]);
    c.rect(17, 21, 20, 2, [222, 228, 218, 255]);
    c.rect(17, 26, 20, 2, [96, 102, 94, 255]);
    // Tactical yellow & red warhead bands
    c.rect(25, 21, 3, 7, [218, 172, 42, 255]);
    c.rect(33, 21, 3, 7, [196, 54, 42, 255]);
    // Pointed seeker nose cone
    c.rect(37, 21, 4, 7, [52, 58, 64, 255]);
    c.rect(37, 22, 4, 2, [118, 126, 136, 255]);
    c.rect(41, 22, 3, 5, [62, 68, 74, 255]);
    c.rect(44, 23, 2, 3, [196, 54, 42, 255]);
    c
}

fn draw_proj_torpedo() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    // Frothy aerated water bubble trail (x=2..16)
    for x in 2..16 {
        let t = (x - 2) as f32 / 14.0;
        let a = (t * 175.0) as u8;
        blend_px(&mut c, x, 22, [160, 236, 250, a / 2]);
        blend_px(&mut c, x, 23, [215, 250, 255, a]);
        blend_px(&mut c, x, 24, [245, 255, 255, a]);
        blend_px(&mut c, x, 25, [215, 250, 255, a]);
        blend_px(&mut c, x, 26, [160, 236, 250, a / 2]);
    }
    // Bronze stern propeller & shroud
    c.rect(14, 19, 3, 11, [176, 132, 58, 255]);
    c.rect(15, 20, 2, 9, [224, 180, 88, 255]);
    // Steel naval torpedo hull
    c.rect(17, 20, 23, 9, [22, 28, 34, 255]);
    c.rect(18, 21, 21, 7, [74, 88, 98, 255]);
    c.rect(18, 21, 21, 2, [134, 152, 166, 255]);
    c.rect(18, 26, 21, 2, [42, 52, 60, 255]);
    // Red warhead nose
    c.rect(36, 21, 5, 7, [192, 48, 42, 255]);
    c.rect(36, 21, 5, 2, [238, 96, 82, 255]);
    c.rect(41, 22, 3, 5, [192, 48, 42, 255]);
    c.rect(44, 23, 1, 3, [238, 120, 98, 255]);
    c
}

fn draw_proj_bomb() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    // Tail box fin assembly
    c.rect(10, 17, 8, 15, [28, 32, 28, 255]);
    c.rect(11, 18, 6, 13, [68, 76, 62, 255]);
    c.rect(11, 20, 6, 9, [44, 50, 40, 255]);
    // Heavy olive-steel bomb casing
    c.rect(17, 18, 18, 13, [22, 26, 22, 255]);
    c.rect(18, 19, 16, 11, [74, 86, 66, 255]);
    c.rect(18, 19, 16, 3, [118, 134, 102, 255]);
    c.rect(18, 27, 16, 3, [44, 52, 38, 255]);
    // Yellow HE warhead band + rounded nose
    c.rect(29, 19, 4, 11, [224, 180, 42, 255]);
    c.rect(35, 20, 4, 9, [74, 86, 66, 255]);
    c.rect(39, 22, 2, 5, [140, 148, 154, 255]);
    c
}

fn draw_proj_railgun() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    // Ionized electric shock wake + Mach cones
    for x in 2..44 {
        let t = (x - 2) as f32 / 42.0;
        let a = (t * 215.0) as u8;
        blend_px(&mut c, x, 20, [48, 196, 255, a / 3]);
        blend_px(&mut c, x, 21, [72, 224, 255, a * 2 / 3]);
        blend_px(&mut c, x, 22, [155, 246, 255, a]);
        blend_px(&mut c, x, 23, [235, 254, 255, 255]);
        blend_px(&mut c, x, 24, [255, 255, 255, 255]);
        blend_px(&mut c, x, 25, [235, 254, 255, 255]);
        blend_px(&mut c, x, 26, [155, 246, 255, a]);
        blend_px(&mut c, x, 27, [72, 224, 255, a * 2 / 3]);
        blend_px(&mut c, x, 28, [48, 196, 255, a / 3]);
    }
    // Swept electric Mach-cone chevrons
    draw_line(&mut c, 41.0, 24.0, 26.0, 15.0, 1, [96, 236, 255, 200]);
    draw_line(&mut c, 41.0, 24.0, 26.0, 33.0, 1, [96, 236, 255, 200]);
    draw_line(&mut c, 32.0, 24.0, 18.0, 17.0, 1, [64, 205, 255, 130]);
    draw_line(&mut c, 32.0, 24.0, 18.0, 31.0, 1, [64, 205, 255, 130]);
    // Tungsten dart tip
    c.rect(42, 23, 4, 3, [255, 255, 255, 255]);
    c
}

fn draw_proj_plasma() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    draw_puff_lobe(&mut c, 24.0, 24.0, 11.5, [130, 244, 255, 170], [45, 188, 255, 145], [24, 112, 220, 85], 41);
    draw_puff_lobe(&mut c, 28.0, 24.0, 7.2, [255, 255, 255, 255], [168, 248, 255, 245], [58, 206, 255, 220], 42);
    for x in 6..24 {
        let t = (x - 6) as f32 / 18.0;
        let a = (t * 175.0) as u8;
        blend_px(&mut c, x, 23, [90, 225, 255, a]);
        blend_px(&mut c, x, 24, [205, 250, 255, a]);
        blend_px(&mut c, x, 25, [90, 225, 255, a]);
    }
    c
}

fn draw_proj_laser() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    for x in 3..45 {
        let edge_fade = (1.0 - ((x as f32 - 24.0).abs() / 22.0).powi(3)).clamp(0.2, 1.0);
        let a = (edge_fade * 255.0) as u8;
        blend_px(&mut c, x, 21, [40, 210, 255, a / 3]);
        blend_px(&mut c, x, 22, [85, 238, 255, a * 3 / 4]);
        blend_px(&mut c, x, 23, [215, 254, 255, a]);
        blend_px(&mut c, x, 24, [255, 255, 255, a]);
        blend_px(&mut c, x, 25, [215, 254, 255, a]);
        blend_px(&mut c, x, 26, [85, 238, 255, a * 3 / 4]);
        blend_px(&mut c, x, 27, [40, 210, 255, a / 3]);
    }
    c
}

// ============================================================================
// 2. 6-FRAME PIXEL-ART HIGH-EXPLOSIVE FIREBALL (64x64)
// ============================================================================

fn draw_exp_he_frame(frame: usize) -> PixelCanvas {
    let mut c = PixelCanvas::new(64);
    let cx = 32.0f32;
    let cy = 32.0f32;

    match frame {
        0 => {
            // Frame 0: Blinding initial detonation flash + sharp blast spikes + shock rim
            for i in 0..10 {
                let a = i as f32 * (std::f32::consts::TAU / 10.0) + 0.18;
                let len = if i % 2 == 0 { 22.0 } else { 15.0 };
                draw_line(&mut c, cx, cy, cx + a.cos() * len, cy + a.sin() * len, 2, [255, 195, 65, 225]);
                draw_line(&mut c, cx, cy, cx + a.cos() * (len * 0.72), cy + a.sin() * (len * 0.72), 1, [255, 252, 220, 255]);
            }
            draw_puff_lobe(&mut c, cx, cy, 13.5, [255, 255, 235, 255], [255, 228, 115, 255], [248, 140, 32, 245], 10);
            draw_puff_lobe(&mut c, cx, cy, 8.5, [255, 255, 255, 255], [255, 252, 220, 255], [255, 234, 145, 255], 11);
        }
        1 => {
            // Frame 1: Roaring multi-lobe orange-gold fireball + flying molten shrapnel sparks
            let lobes = [
                (cx - 8.0, cy - 6.0, 11.0, 21u32),
                (cx + 9.0, cy - 5.0, 10.5, 22),
                (cx - 7.0, cy + 8.0, 10.5, 23),
                (cx + 8.0, cy + 7.0, 11.5, 24),
                (cx, cy - 10.0, 9.5, 25),
                (cx, cy + 10.0, 9.5, 26),
            ];
            for (lx, ly, r, sd) in lobes {
                draw_puff_lobe(&mut c, lx, ly, r, [255, 215, 76, 255], [242, 116, 24, 255], [168, 44, 18, 245], sd);
            }
            draw_puff_lobe(&mut c, cx, cy, 13.0, [255, 255, 235, 255], [255, 232, 120, 255], [252, 152, 36, 255], 27);
            // Hot shrapnel streaks shooting outward
            for i in 0..8 {
                let a = i as f32 * 0.785 + 0.31;
                let r0 = 15.0;
                let r1 = 26.0 + (i % 3) as f32 * 2.0;
                draw_line(
                    &mut c,
                    cx + a.cos() * r0,
                    cy + a.sin() * r0,
                    cx + a.cos() * r1,
                    cy + a.sin() * r1,
                    1,
                    [255, 210, 82, 235],
                );
            }
        }
        2 => {
            // Frame 2: Peak billowing fireball framed by dark-charcoal billowing soot clouds!
            let soot = [
                (cx - 14.0, cy - 10.0, 10.0, 31u32),
                (cx + 14.0, cy - 11.0, 10.5, 32),
                (cx - 13.0, cy + 12.0, 11.0, 33),
                (cx + 15.0, cy + 10.0, 10.0, 34),
                (cx, cy - 16.0, 10.0, 35),
                (cx, cy + 16.0, 10.0, 36),
            ];
            for (lx, ly, r, sd) in soot {
                draw_puff_lobe(&mut c, lx, ly, r, [96, 86, 82, 235], [56, 52, 50, 240], [30, 28, 28, 230], sd);
            }
            let fire = [
                (cx - 7.0, cy - 5.0, 11.5, 37u32),
                (cx + 8.0, cy - 4.0, 10.5, 38),
                (cx - 5.0, cy + 7.0, 11.0, 39),
                (cx + 7.0, cy + 6.0, 10.0, 40),
            ];
            for (lx, ly, r, sd) in fire {
                draw_puff_lobe(&mut c, lx, ly, r, [255, 206, 68, 255], [228, 96, 22, 255], [142, 34, 16, 245], sd);
            }
            draw_puff_lobe(&mut c, cx, cy, 9.0, [255, 250, 200, 255], [255, 204, 72, 255], [238, 118, 24, 245], 41);
            // Scattering ember dots
            for i in 0..12 {
                let a = i as f32 * 0.52 + 0.14;
                let r = 21.0 + (i % 4) as f32 * 2.5;
                c.rect((cx + a.cos() * r) as i32, (cy + a.sin() * r) as i32, 2, 2, [255, 176, 52, 240]);
            }
        }
        3 => {
            // Frame 3: Turbulent charcoal smoke ring breaking open with glowing inner fire pockets
            let puffs = [
                (cx - 14.0, cy - 11.0, 11.5, 51u32),
                (cx + 15.0, cy - 9.0, 11.0, 52),
                (cx - 12.0, cy + 13.0, 12.0, 53),
                (cx + 13.0, cy + 12.0, 11.5, 54),
                (cx + 1.0, cy - 16.0, 10.5, 55),
                (cx - 2.0, cy + 16.0, 10.5, 56),
            ];
            for (lx, ly, r, sd) in puffs {
                draw_puff_lobe(&mut c, lx, ly, r, [104, 98, 94, 220], [64, 60, 58, 225], [34, 32, 32, 210], sd);
            }
            // Inner dying ember pockets
            draw_puff_lobe(&mut c, cx - 5.0, cy - 3.0, 7.5, [255, 162, 42, 235], [198, 66, 18, 225], [108, 26, 14, 195], 57);
            draw_puff_lobe(&mut c, cx + 6.0, cy + 4.0, 6.5, [255, 152, 38, 230], [186, 56, 16, 220], [98, 24, 14, 185], 58);
            // Dark flying debris chunks
            for i in 0..8 {
                let a = i as f32 * 0.785 + 0.5;
                let r = 24.0 + (i % 3) as f32 * 2.5;
                c.rect((cx + a.cos() * r) as i32, (cy + a.sin() * r) as i32, 2, 2, [42, 38, 36, 220]);
            }
        }
        4 => {
            // Frame 4: Billowing dark grey/black smoke clouds expanding outward, faint red embers
            let puffs = [
                (cx - 15.0, cy - 12.0, 11.0, 61u32),
                (cx + 16.0, cy - 10.0, 10.5, 62),
                (cx - 14.0, cy + 14.0, 11.0, 63),
                (cx + 15.0, cy + 13.0, 10.5, 64),
                (cx, cy - 17.0, 9.5, 65),
                (cx, cy + 17.0, 9.5, 66),
            ];
            for (lx, ly, r, sd) in puffs {
                draw_puff_lobe(&mut c, lx, ly, r, [112, 110, 106, 165], [74, 72, 70, 170], [42, 40, 40, 150], sd);
            }
            draw_puff_lobe(&mut c, cx + 2.0, cy - 2.0, 5.0, [224, 88, 24, 140], [156, 44, 18, 120], [72, 30, 22, 90], 67);
        }
        _ => {
            // Frame 5: Dispersing soft pixel soot wisps
            let wisps = [
                (cx - 17.0, cy - 13.0, 8.5, 71u32),
                (cx + 18.0, cy - 11.0, 8.0, 72),
                (cx - 15.0, cy + 16.0, 8.5, 73),
                (cx + 16.0, cy + 15.0, 8.0, 74),
                (cx, cy - 19.0, 7.0, 75),
            ];
            for (lx, ly, r, sd) in wisps {
                draw_puff_lobe(&mut c, lx, ly, r, [116, 116, 114, 95], [82, 82, 80, 90], [54, 54, 54, 70], sd);
            }
        }
    }

    c
}

// ============================================================================
// 3. 5-FRAME PIXEL-ART NAVAL WATER SPLASH / GEYSER (64x64)
// ============================================================================

fn draw_exp_water_frame(frame: usize) -> PixelCanvas {
    let mut c = PixelCanvas::new(64);
    let cx = 32.0f32;
    let cy = 32.0f32;

    let ring_r = 9.0 + frame as f32 * 5.2;
    let ring_a = (210i32 - frame as i32 * 36).max(40) as u8;
    // Pixel-art concentric foam ripple ring
    for i in 0..72 {
        let a = i as f32 * (std::f32::consts::TAU / 72.0);
        let px = (cx + a.cos() * ring_r).round() as i32;
        let py = (cy + a.sin() * ring_r).round() as i32;
        blend_px(&mut c, px, py, [215, 248, 255, ring_a]);
        if frame < 3 {
            let px2 = (cx + a.cos() * (ring_r - 1.5)).round() as i32;
            let py2 = (cy + a.sin() * (ring_r - 1.5)).round() as i32;
            blend_px(&mut c, px2, py2, [112, 212, 236, ring_a * 3 / 4]);
        }
    }

    match frame {
        0 => {
            draw_puff_lobe(&mut c, cx, cy, 10.0, [255, 255, 255, 255], [198, 244, 255, 240], [92, 198, 228, 210], 111);
        }
        1 => {
            for (lx, ly, r, sd) in [
                (cx - 6.0, cy - 5.0, 8.5, 112u32),
                (cx + 6.0, cy - 4.0, 8.5, 113),
                (cx, cy + 6.0, 8.0, 114),
                (cx, cy - 8.0, 7.5, 115),
            ] {
                draw_puff_lobe(&mut c, lx, ly, r, [255, 255, 255, 245], [186, 238, 252, 230], [74, 184, 218, 195], sd);
            }
        }
        2 => {
            for (lx, ly, r, sd) in [
                (cx - 10.0, cy - 7.0, 8.0, 116u32),
                (cx + 10.0, cy - 6.0, 8.0, 117),
                (cx - 8.0, cy + 9.0, 8.0, 118),
                (cx + 9.0, cy + 8.0, 7.5, 119),
            ] {
                draw_puff_lobe(&mut c, lx, ly, r, [242, 252, 255, 200], [156, 228, 246, 185], [64, 174, 208, 145], sd);
            }
            for i in 0..10 {
                let a = i as f32 * 0.628 + 0.2;
                let r = 18.0 + (i % 3) as f32 * 3.0;
                c.rect((cx + a.cos() * r) as i32, (cy + a.sin() * r) as i32, 2, 2, [235, 252, 255, 210]);
            }
        }
        3 => {
            for i in 0..14 {
                let a = i as f32 * 0.45 + 0.1;
                let r = 17.0 + (i % 4) as f32 * 3.0;
                draw_puff_lobe(&mut c, cx + a.cos() * r, cy + a.sin() * r, 3.2, [230, 250, 255, 140], [142, 218, 240, 120], [72, 172, 205, 80], 120 + i as u32);
            }
        }
        _ => {
            for i in 0..12 {
                let a = i as f32 * 0.52 + 0.3;
                let r = 22.0 + (i % 3) as f32 * 2.5;
                c.rect((cx + a.cos() * r) as i32, (cy + a.sin() * r) as i32, 2, 2, [210, 245, 255, 95]);
            }
        }
    }

    c
}

// ============================================================================
// 4. 4-FRAME PIXEL-ART METAL RICOCHET / BULLET SPARKS (48x48)
// ============================================================================

fn draw_hit_spark_frame(frame: usize) -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let cx = 24.0f32;
    let cy = 24.0f32;
    let t = frame as f32 / 3.0;

    if frame <= 1 {
        draw_puff_lobe(&mut c, cx, cy, 6.5 - frame as f32 * 1.8, [255, 255, 245, 255], [255, 224, 96, 245], [245, 132, 28, 215], 200 + frame as u32);
    }
    let rays = 7;
    for i in 0..rays {
        let a = i as f32 * (std::f32::consts::TAU / rays as f32) + 0.25;
        let r0 = 3.0 + t * 11.0;
        let r1 = 9.0 + t * 13.0 + (i % 2) as f32 * 3.0;
        let alpha = ((1.0 - t * 0.72) * 255.0) as u8;
        let col = if frame < 2 {
            [255, 244, 156, alpha]
        } else {
            [255, 168, 48, alpha]
        };
        draw_line(&mut c, cx + a.cos() * r0, cy + a.sin() * r0, cx + a.cos() * r1, cy + a.sin() * r1, 1, col);
    }
    c
}

// ============================================================================
// 5. 4-FRAME PIXEL-ART RAILGUN / PLASMA / ENERGY IMPACT (48x48)
// ============================================================================

fn draw_hit_energy_frame(frame: usize) -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let cx = 24.0f32;
    let cy = 24.0f32;
    let t = frame as f32 / 3.0;

    let ring_r = 6.0 + t * 14.0;
    let ring_a = ((1.0 - t * 0.75) * 245.0) as u8;
    for i in 0..48 {
        let a = i as f32 * (std::f32::consts::TAU / 48.0);
        if frame >= 2 && (i % 5 == 0) {
            continue; // fractured arc segments as it dissipates
        }
        blend_px(&mut c, (cx + a.cos() * ring_r) as i32, (cy + a.sin() * ring_r) as i32, [100, 242, 255, ring_a]);
        blend_px(&mut c, (cx + a.cos() * (ring_r - 1.0)) as i32, (cy + a.sin() * (ring_r - 1.0)) as i32, [230, 254, 255, ring_a]);
    }
    if frame <= 1 {
        draw_puff_lobe(&mut c, cx, cy, 7.5 - frame as f32 * 2.0, [255, 255, 255, 255], [148, 248, 255, 240], [42, 184, 255, 200], 300 + frame as u32);
    }
    // Jagged electric lightning forks
    for i in 0..5 {
        let a = i as f32 * 1.256 + frame as f32 * 0.4;
        let mid_r = 8.0 + t * 7.0;
        let end_r = 14.0 + t * 9.0;
        let mx = cx + (a + 0.18).cos() * mid_r;
        let my = cy + (a + 0.18).sin() * mid_r;
        let ex = cx + (a - 0.10).cos() * end_r;
        let ey = cy + (a - 0.10).sin() * end_r;
        let fa = ((1.0 - t * 0.65) * 235.0) as u8;
        draw_line(&mut c, cx + a.cos() * 3.0, cy + a.sin() * 3.0, mx, my, 1, [205, 252, 255, fa]);
        draw_line(&mut c, mx, my, ex, ey, 1, [72, 224, 255, fa]);
    }
    c
}

// ============================================================================
// 6. PIXEL-ART MULTI-PETAL CANNON MUZZLE FLASH (48x48, facing +X)
// ============================================================================

fn draw_muzzle_frame(variant: u32) -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let ox = 10.0f32;
    let cy = 24.0f32;
    // Main forward blast spear
    let fwd_len = if variant == 0 { 32.0 } else { 27.0 };
    draw_line(&mut c, ox, cy, ox + fwd_len, cy, 5, [255, 160, 34, 220]);
    draw_line(&mut c, ox, cy, ox + fwd_len * 0.88, cy, 3, [255, 232, 118, 245]);
    draw_line(&mut c, ox + 2.0, cy, ox + fwd_len * 0.72, cy, 1, [255, 255, 242, 255]);
    // Side muzzle-brake gas vents (signature tank cannon look!)
    let vent_ang = if variant == 0 { 0.85f32 } else { 1.05f32 };
    for sign in [-1.0f32, 1.0] {
        let vx = ox + 5.0 + vent_ang.cos() * 14.0;
        let vy = cy + sign * vent_ang.sin() * 14.0;
        draw_line(&mut c, ox + 4.0, cy, vx, vy, 3, [255, 152, 32, 210]);
        draw_line(&mut c, ox + 4.0, cy, ox + 4.0 + vent_ang.cos() * 10.0, cy + sign * vent_ang.sin() * 10.0, 1, [255, 248, 200, 255]);
    }
    draw_puff_lobe(&mut c, ox + 6.0, cy, 6.5, [255, 255, 242, 255], [255, 224, 108, 245], [242, 126, 26, 220], 410 + variant);
    c
}

// ============================================================================
// 7. VOLUMETRIC PIXEL-ART SMOKE PUFF (32x32 — white/neutral so tint controls black/grey/tan/steam!)
// ============================================================================

fn draw_smoke_puff(seed: u32) -> PixelCanvas {
    let mut c = PixelCanvas::new(32);
    let lobes = [
        (13.0, 14.0, 8.2, seed),
        (19.0, 13.0, 7.6, seed + 1),
        (15.0, 19.0, 8.0, seed + 2),
        (20.0, 19.0, 6.8, seed + 3),
        (11.0, 18.0, 6.5, seed + 4),
    ];
    for (lx, ly, r, sd) in lobes {
        draw_puff_lobe(
            &mut c,
            lx,
            ly,
            r,
            [242, 242, 242, 230],
            [188, 188, 188, 225],
            [122, 122, 122, 190],
            sd,
        );
    }
    c
}

/// 4-frame jagged pixel-art shockwave pressure ring (64x64) — warm dust/heat rim with dithered alpha!
fn draw_shockwave_frame(frame: usize) -> PixelCanvas {
    let mut c = PixelCanvas::new(64);
    let cx = 32.0f32;
    let cy = 32.0f32;
    let t = frame as f32 / 3.0;
    let outer_r = 12.0 + t * 18.0;
    let thickness = (5.5 - t * 2.8).max(2.0);
    let inner_r = (outer_r - thickness).max(2.0);
    let base_alpha = (235.0 * (1.0 - t * 0.55)) as u8;

    for y in 0..64 {
        for x in 0..64 {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let ang = dy.atan2(dx);
            let jag = 1.0 + 0.08 * (ang * 7.0 + frame as f32).sin() + 0.06 * (ang * 13.0).cos();
            let d = (dx * dx + dy * dy).sqrt() / jag;
            if d >= inner_r && d <= outer_r {
                let band = (d - inner_r) / thickness.max(0.5);
                let n = hash_f(x, y, 700 + frame as u32);
                if band > 0.72 && n < 0.35 {
                    continue;
                }
                let col = if band < 0.38 {
                    [255, 245, 212, base_alpha]
                } else if band < 0.72 {
                    [235, 186, 112, (base_alpha as u16 * 3 / 4) as u8]
                } else {
                    [168, 146, 120, base_alpha / 2]
                };
                blend_px(&mut c, x, y, col);
            }
        }
    }
    c
}

/// 3-frame pixel-art bullet/shell earthen dust & gravel impact puff (48x48).
fn draw_dust_hit_frame(frame: usize) -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let cx = 24.0f32;
    let cy = 24.0f32;
    let spread = 3.0 + frame as f32 * 5.0;
    let r = 6.5 + frame as f32 * 2.2;
    let a = match frame {
        0 => 220u8,
        1 => 175u8,
        _ => 115u8,
    };
    for i in 0..5 {
        let ang = i as f32 * 1.256 + frame as f32 * 0.3;
        let px = cx + ang.cos() * spread;
        let py = cy + ang.sin() * spread;
        draw_puff_lobe(
            &mut c,
            px,
            py,
            r * (0.75 + (i % 2) as f32 * 0.25),
            [188, 174, 146, a],
            [138, 124, 98, a],
            [86, 76, 58, (a as u16 * 3 / 4) as u8],
            920 + frame as u32 * 17 + i as u32,
        );
    }
    if frame == 0 {
        for i in 0..6 {
            let ang = i as f32 * 1.047 + 0.2;
            let px = (cx + ang.cos() * 9.0) as i32;
            let py = (cy + ang.sin() * 9.0) as i32;
            c.rect(px, py, 2, 2, [92, 80, 62, 230]);
        }
    }
    c
}

/// Hypervelocity Railgun Mach condensation cone ring (48x48, facing +X).
fn draw_mach_ring() -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let cx = 24.0f32;
    let cy = 24.0f32;
    for y in 4..44 {
        for x in 14..34 {
            // Vertical foreshortened ellipse perpendicular to +X travel axis!
            let nx = (x as f32 - cx) / 5.5;
            let ny = (y as f32 - cy) / 16.5;
            let d = (nx * nx + ny * ny).sqrt();
            if d >= 0.68 && d <= 1.05 {
                let edge = 1.0 - ((d - 0.86).abs() / 0.20).clamp(0.0, 1.0);
                let a = (edge * 225.0) as u8;
                let col = if edge > 0.6 {
                    [225, 252, 255, a]
                } else {
                    [92, 224, 255, (a as u16 * 3 / 4) as u8]
                };
                blend_px(&mut c, x, y, col);
            }
        }
    }
    c
}
// ============================================================================

fn draw_crater(seed: u32) -> PixelCanvas {
    let mut c = PixelCanvas::new(48);
    let cx = 24.0f32;
    let cy = 24.0f32;
    // Outer jagged scorched dirt rim
    draw_puff_lobe(&mut c, cx, cy, 18.0, [82, 68, 52, 165], [56, 46, 36, 180], [36, 30, 24, 165], seed);
    // Inner charred blast pit
    draw_puff_lobe(&mut c, cx + 1.0, cy + 1.0, 11.5, [42, 36, 32, 215], [26, 22, 20, 225], [14, 12, 12, 230], seed + 9);
    // Radial scorch streaks & scattered dirt clods
    for i in 0..8 {
        let a = i as f32 * 0.785 + (seed as f32 * 0.13);
        let r0 = 13.0;
        let r1 = 21.0 + (i % 3) as f32;
        draw_line(&mut c, cx + a.cos() * r0, cy + a.sin() * r0, cx + a.cos() * r1, cy + a.sin() * r1, 1, [34, 28, 24, 145]);
    }
    c
}

// ============================================================================
// 9. STRATEGIC RESOURCE VEIN ORE PIT (64x64 — Rusted Warfare inspired realistic military ore deposit!)
// ============================================================================

fn draw_resource_vein() -> PixelCanvas {
    let mut c = PixelCanvas::new(64);
    let cx = 32.0f32;
    let cy = 32.0f32;

    // 1. Raised outer rocky earthen rim (realistic olive-brown-grey boulders)
    draw_puff_lobe(&mut c, cx, cy, 26.5, [118, 108, 92, 245], [84, 76, 64, 250], [46, 42, 36, 255], 801);
    // Crisp dark rim shadow around pit lip
    draw_puff_lobe(&mut c, cx, cy, 21.5, [54, 48, 42, 255], [34, 30, 26, 255], [20, 18, 16, 255], 802);
    // 2. Deep recessed mineral pit interior
    draw_puff_lobe(&mut c, cx + 1.0, cy + 1.0, 17.5, [28, 38, 30, 255], [16, 24, 18, 255], [10, 14, 12, 255], 803);

    // 3. Rich emerald-mineral ore clusters & metallic seams inside the crater
    let crystals = [
        (25.0, 28.0, 5.2, 811u32),
        (36.0, 26.0, 4.8, 812),
        (32.0, 35.0, 6.0, 813),
        (24.0, 37.0, 4.0, 814),
        (40.0, 36.0, 4.4, 815),
        (31.0, 24.0, 4.2, 816),
    ];
    for (kx, ky, r, sd) in crystals {
        draw_puff_lobe(
            &mut c,
            kx,
            ky,
            r,
            [116, 246, 152, 255],
            [46, 178, 84, 255],
            [20, 92, 44, 255],
            sd,
        );
        // Specular mineral glint pixel
        c.rect(kx as i32 - 1, ky as i32 - 1, 2, 2, [215, 255, 224, 255]);
    }

    // 4. Rocky gravel highlights around outer crater ring
    for i in 0..14 {
        let a = i as f32 * (std::f32::consts::TAU / 14.0) + 0.15;
        let r = 22.5 + (i % 3) as f32 * 1.4;
        let rx = (cx + a.cos() * r) as i32;
        let ry = (cy + a.sin() * r) as i32;
        c.rect(rx - 1, ry - 1, 3, 2, [138, 128, 110, 235]);
        c.set(rx + 1, ry + 1, [38, 34, 30, 235]);
    }

    c
}
