struct CameraUniform {
    cam_pos: vec2<f32>,
    viewport: vec2<f32>,
    zoom: f32,
    time: f32,
    world_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
// Texture A (Linear): R = h2 (Tier-2+ plateau), G = h3 (Tier-3 summit), B = ramp_w, A = shore_h
@group(1) @binding(0) var terrain_field_a: texture_2d<f32>;
@group(1) @binding(1) var terrain_samp_a: sampler;
// Texture B (Linear): R = snow_w, G = dirt_w, B = moist, A = urban_w
@group(1) @binding(2) var terrain_field_b: texture_2d<f32>;
@group(1) @binding(3) var terrain_samp_b: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let wp = corners[vi] * cam.world_size;
    let screen = (wp - cam.cam_pos) * cam.zoom;
    let ndc = vec2<f32>(
        screen.x / (cam.viewport.x * 0.5),
        -screen.y / (cam.viewport.y * 0.5),
    );
    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.world_pos = wp;
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm2(p: vec2<f32>) -> f32 {
    return value_noise(p) * 0.64 + value_noise(p * 2.13 + vec2<f32>(17.4, 9.2)) * 0.36;
}

fn sample_a(uv: vec2<f32>) -> vec4<f32> {
    let c = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    return textureSample(terrain_field_a, terrain_samp_a, c);
}

fn sample_b(uv: vec2<f32>) -> vec4<f32> {
    let c = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    return textureSample(terrain_field_b, terrain_samp_b, c);
}

// Helper: crisp Rusted-Warfare sunlit plateau surface color (Grass / Snow / Urban)
fn eval_plateau_surface(
    px: vec2<f32>,
    is_peak: bool,
    snow_w: f32,
    urban_w: f32,
    moist: f32,
    macro_n: f32,
    mid_n: f32,
    tuft_h: f32,
) -> vec3<f32> {
    // Vibrant elevated sunlit emerald (Tier 2 noticeably brighter than Tier 1; Tier 3 brightest!)
    let g_lo = select(vec3<f32>(0.36, 0.64, 0.22), vec3<f32>(0.45, 0.74, 0.29), is_peak);
    let g_hi = select(vec3<f32>(0.46, 0.75, 0.28), vec3<f32>(0.56, 0.84, 0.37), is_peak);
    var grass = mix(g_lo, g_hi, smoothstep(0.22, 0.80, macro_n * 0.65 + moist * 0.35));
    if tuft_h > 0.90 {
        grass *= 1.07;
    } else if tuft_h < 0.08 {
        grass *= 0.93;
    }
    if urban_w > 0.2 {
        let slab = mix(vec3<f32>(0.52, 0.57, 0.61), vec3<f32>(0.62, 0.67, 0.72), mid_n);
        let grid = max(step(0.92, fract(px.x * 0.125)), step(0.92, fract(px.y * 0.125)));
        grass = mix(grass, slab * (1.0 - grid * 0.12), smoothstep(0.2, 0.6, urban_w));
    }
    // Gleaming alpine snowcap
    let s_lo = select(vec3<f32>(0.82, 0.90, 0.97), vec3<f32>(0.90, 0.95, 0.99), is_peak);
    let s_hi = select(vec3<f32>(0.92, 0.96, 1.0), vec3<f32>(0.97, 0.99, 1.0), is_peak);
    let snow = mix(s_lo, s_hi, smoothstep(0.24, 0.78, macro_n));
    return mix(grass, snow, smoothstep(0.35, 0.65, snow_w));
}

// Helper: chunky 2.5D vertical rock cliff face with overhanging turf lip, rock strata & fissures!
fn eval_cliff_wall(
    px: vec2<f32>,
    wall_v: f32,
    is_peak: bool,
    snow_w: f32,
    grad_x: f32,
    mid_n: f32,
) -> vec3<f32> {
    // Tier 2 = warm sunlit ochre-brown sandstone cliff; Tier 3 = bold cool alpine granite cliff!
    let r_lit = select(vec3<f32>(0.64, 0.51, 0.34), vec3<f32>(0.58, 0.62, 0.69), is_peak);
    let r_mid = select(vec3<f32>(0.47, 0.35, 0.23), vec3<f32>(0.42, 0.46, 0.54), is_peak);
    let r_dark = select(vec3<f32>(0.27, 0.19, 0.13), vec3<f32>(0.23, 0.26, 0.33), is_peak);

    // Overhanging grass/snow turf lip draping naturally over top 18% of cliff!
    let turf_g = select(vec3<f32>(0.44, 0.72, 0.27), vec3<f32>(0.54, 0.81, 0.35), is_peak);
    let turf_s = select(vec3<f32>(0.90, 0.95, 0.99), vec3<f32>(0.96, 0.99, 1.0), is_peak);
    let lip_col = mix(turf_g, turf_s, smoothstep(0.35, 0.65, snow_w));

    // Irregular overhanging lip wobble + bold vertical rock fissures + horizontal geological ledges
    let lip_edge = 0.16 + (mid_n - 0.5) * 0.08;
    if wall_v < lip_edge {
        let bevel = smoothstep(lip_edge - 0.07, lip_edge, wall_v);
        return mix(lip_col * 1.08, lip_col * 0.76, bevel);
    }

    // Rock face shading down [lip_edge .. 1.0]
    let rv = clamp((wall_v - lip_edge) / max(1.0 - lip_edge, 0.1), 0.0, 1.0);
    let vert_col = value_noise(vec2<f32>(px.x * 0.52, px.y * 0.12));
    let crack = smoothstep(0.72, 0.88, value_noise(vec2<f32>(px.x * 0.80, px.y * 0.24)));
    let strata = sin(rv * 11.0 + vert_col * 3.5) * 0.5 + 0.5;

    var rock = mix(r_mid, r_lit, smoothstep(0.30, 0.75, strata * 0.6 + vert_col * 0.4));
    rock = mix(rock, r_dark, crack * 0.62);

    // Sunlit upper stone rim right under the grass overhang
    let upper_rim = 1.0 - smoothstep(0.0, 0.18, rv);
    rock = mix(rock, r_lit * 1.24, upper_rim * 0.55);

    // NW directional sunlight across east/west curved cliff walls (left/west sunlit, right/east shadowed!)
    let side_sun = clamp(1.0 - grad_x * 1.8, 0.68, 1.22);
    // Vertical depth darkening toward cliff foot
    let foot_dark = mix(1.04, 0.54, rv * rv);
    rock *= side_sun * foot_dark;

    // Crisp grounded shadow crease right where cliff meets lower ground
    if rv > 0.88 {
        rock *= 0.72;
    }
    return rock;
}

// Helper: clean bright compacted gravel military ramp cleanly parting cliff walls!
fn eval_ramp_surface(px: vec2<f32>, is_peak: bool, grad: vec2<f32>, mid_n: f32) -> vec3<f32> {
    let base_a = select(vec3<f32>(0.76, 0.69, 0.53), vec3<f32>(0.78, 0.80, 0.83), is_peak);
    let base_b = select(vec3<f32>(0.62, 0.54, 0.40), vec3<f32>(0.63, 0.66, 0.71), is_peak);
    // Transverse traction ribs perpendicular to slope direction!
    let dir = select(vec2<f32>(0.0, 1.0), normalize(grad), length(grad) > 0.01);
    let along = dot(px, dir);
    let rib = step(0.66, fract(along * 0.34));
    var col = mix(base_a, base_b, rib * 0.42 + (1.0 - mid_n) * 0.22);
    if hash21(px) > 0.84 {
        col += vec3<f32>(0.04, 0.035, 0.025);
    }
    return col;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Dynamic dimensions (supports ANY map width/height!)
    let dims = vec2<f32>(textureDimensions(terrain_field_a));
    let tile_uv_step = vec2<f32>(1.0) / dims;

    // Crisp 4px pixel-art world grid (eliminates blurry mush AND eliminates giant 32px Lego blocks!)
    let px = floor(in.world_pos * 0.25);
    let p_world = (px + 0.5) * 4.0;
    let uv = clamp(p_world / cam.world_size, vec2<f32>(0.001), vec2<f32>(0.999));

    let fa = sample_a(uv);
    let fb = sample_b(uv);

    let h2 = fa.r;
    let h3 = fa.g;
    let ramp_w = fa.b;
    let shore_h = fa.a;

    let snow_w = fb.r;
    let dirt_w = fb.g;
    let moist = fb.b;
    let urban_w = fb.a;

    // Multi-scale painterly variation (ZERO noisy TV-static grain!)
    let macro_n = fbm2(px * 0.030);
    let mid_n = fbm2(px * 0.135);
    let wobble = (mid_n - 0.5) * 0.075;
    let tuft_h = hash21(floor(px * 0.5));

    // ── BASE LAYER: TIER 0 OCEAN / TIER 1 SHALLOWS, BEACHES & PLAINS ──
    let eff_shore = shore_h + wobble * 0.7;
    var col = vec3<f32>(0.29, 0.54, 0.21);

    if eff_shore < 0.24 {
        // Vibrant deep ocean with smooth bathymetry & calm wave ribbons
        let wave_a = fbm2(in.world_pos * 0.014 + vec2<f32>(cam.time * 0.20, cam.time * 0.09));
        let wave_b = fbm2(in.world_pos * 0.026 - vec2<f32>(cam.time * 0.15, -cam.time * 0.11));
        let w = wave_a * 0.6 + wave_b * 0.4;
        let depth_t = smoothstep(0.08, 0.24, eff_shore);
        col = mix(vec3<f32>(0.05, 0.24, 0.50), vec3<f32>(0.10, 0.37, 0.66), depth_t);
        col = mix(col * 0.94, col + vec3<f32>(0.05, 0.10, 0.13), smoothstep(0.56, 0.72, w));
    } else if eff_shore < 0.47 {
        // Sunlit turquoise shallow coastal water + animated white coastal surf foam!
        let wave = fbm2(in.world_pos * 0.022 + vec2<f32>(cam.time * 0.26, -cam.time * 0.13));
        let coast_t = smoothstep(0.24, 0.47, eff_shore);
        col = mix(vec3<f32>(0.10, 0.39, 0.67), vec3<f32>(0.21, 0.63, 0.78), coast_t);
        col = mix(col * 0.95, col * 1.07, smoothstep(0.45, 0.72, wave));
        let foam_band = smoothstep(0.425, 0.470, eff_shore);
        let surf_pulse = 0.5 + 0.5 * sin(cam.time * 2.5 + wave * 6.0 - eff_shore * 36.0);
        col = mix(col, vec3<f32>(0.88, 0.96, 1.0), foam_band * (0.42 + surf_pulse * 0.42));
    } else if eff_shore < 0.68 {
        // Warm golden curved sandy beach + darker wet shoreline strip!
        let dune = fbm2(px * 0.075 + vec2<f32>(macro_n * 1.5, 0.0));
        let dry_sand = mix(vec3<f32>(0.84, 0.75, 0.47), vec3<f32>(0.91, 0.82, 0.56), dune);
        let wet_sand = vec3<f32>(0.62, 0.51, 0.32);
        let wet_t = 1.0 - smoothstep(0.47, 0.54, eff_shore);
        col = mix(dry_sand, wet_sand, wet_t * 0.78);
        // Smooth organic blend into inland grass/snow at top of beach
        let inland_t = smoothstep(0.62, 0.68, eff_shore);
        if inland_t > 0.0 {
            let grass_base = mix(vec3<f32>(0.28, 0.51, 0.19), vec3<f32>(0.35, 0.60, 0.23), macro_n);
            let snow_base = mix(vec3<f32>(0.76, 0.85, 0.93), vec3<f32>(0.86, 0.92, 0.98), macro_n);
            let inland_col = mix(grass_base, snow_base, smoothstep(0.35, 0.65, snow_w));
            col = mix(col, inland_col, inland_t);
        }
    } else {
        // Vibrant Rusted-Warfare Tier-1 Plains (Grass / Dirt / Urban Avenues / Snow)
        let meadow_lo = vec3<f32>(0.26, 0.49, 0.18);
        let meadow_hi = vec3<f32>(0.35, 0.60, 0.23);
        let meadow_warm = vec3<f32>(0.40, 0.64, 0.25);
        var grass = mix(meadow_lo, meadow_hi, smoothstep(0.22, 0.76, macro_n));
        grass = mix(grass, meadow_warm, smoothstep(0.52, 0.88, moist * 0.5 + mid_n * 0.5) * 0.42);
        if tuft_h > 0.91 {
            grass *= 1.07;
        } else if tuft_h < 0.07 {
            grass *= 0.93;
        }

        // Warm military earth / dirt roads (or crisp concrete avenues in UrbanCitadel!)
        var dirt_col = mix(vec3<f32>(0.58, 0.47, 0.32), vec3<f32>(0.67, 0.55, 0.38), macro_n);
        if urban_w > 0.25 {
            let slab = mix(vec3<f32>(0.49, 0.52, 0.56), vec3<f32>(0.56, 0.60, 0.64), mid_n);
            let grid = max(step(0.92, fract(px.x * 0.125)), step(0.92, fract(px.y * 0.125)));
            dirt_col = slab * (1.0 - grid * 0.14);
        }

        let snow_col = mix(vec3<f32>(0.75, 0.84, 0.93), vec3<f32>(0.86, 0.92, 0.98), smoothstep(0.24, 0.78, macro_n));

        col = mix(grass, dirt_col, smoothstep(0.32, 0.66, dirt_w + wobble * 0.5));
        if urban_w > 0.20 && dirt_w < 0.45 {
            let pgrid = max(step(0.94, fract(px.x * 0.125)), step(0.94, fract(px.y * 0.125)));
            col = mix(col, vec3<f32>(0.44, 0.54, 0.40), 0.30) * (1.0 - pgrid * 0.07);
        }
        col = mix(col, snow_col, smoothstep(0.35, 0.65, snow_w + wobble * 0.6));
    }

    // ── LAYER 2: TRUE 2.5D ASYMMETRIC TIER-2 HIGHLAND PLATEAU + TALL SOUTH ROCK CLIFF + DROP SHADOW! ──
    let cliff_h_uv = tile_uv_step.y * 1.05; // ~33px tall vertical south-facing 2.5D cliff wall!
    let h2_grad = vec2<f32>(
        sample_a(uv + vec2<f32>(tile_uv_step.x * 0.6, 0.0)).r - sample_a(uv - vec2<f32>(tile_uv_step.x * 0.6, 0.0)).r,
        sample_a(uv + vec2<f32>(0.0, tile_uv_step.y * 0.6)).r - sample_a(uv - vec2<f32>(0.0, tile_uv_step.y * 0.6)).r,
    );

    // Sample northward up the 2.5D cliff column to detect south-facing rock wall & cast shadow!
    let t2_thresh = 0.56 + wobble * 0.5;
    let on_t2_top = h2 >= t2_thresh;
    let h2_n1 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 0.25)).r;
    let h2_n2 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 0.50)).r;
    let h2_n3 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 0.75)).r;
    let h2_n4 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 1.00)).r;
    let h2_shadow = sample_a(uv - vec2<f32>(tile_uv_step.x * 0.55, cliff_h_uv * 1.50)).r;
    let ramp_t2 = max(ramp_w, sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 0.45)).b);

    // 2a) Soft 2.5D directional drop-shadow cast onto lower ground south-southeast of Tier-2 cliffs!
    if !on_t2_top && h2_n4 < t2_thresh && h2_shadow >= 0.48 && ramp_t2 < 0.42 {
        let sh = smoothstep(0.46, 0.78, h2_shadow);
        col *= mix(vec3<f32>(1.0), vec3<f32>(0.62, 0.67, 0.76), sh * 0.78);
    }

    // 2b) Wide sunlit military Ramp cleanly cutting through the Tier-2 cliff wall!
    let is_t2_cliff_zone = !on_t2_top && (h2_n4 >= t2_thresh || h2 >= 0.24);
    if is_t2_cliff_zone && ramp_t2 >= 0.34 {
        let ramp_col = eval_ramp_surface(px, false, h2_grad, mid_n);
        let blend = smoothstep(0.30, 0.52, ramp_t2);
        col = mix(col, ramp_col, blend);
    }
    // 2c) Tall 2.5D vertical rock cliff face (South/East/West)!
    else if !on_t2_top && h2_n4 >= t2_thresh {
        // Compute accurate vertical wall_v [0=top lip .. 1=cliff foot] along the 33px south wall!
        var wall_v = 0.88;
        if h2_n1 >= t2_thresh {
            wall_v = mix(0.0, 0.25, clamp((t2_thresh - h2) / max(h2_n1 - h2, 0.05), 0.0, 1.0));
        } else if h2_n2 >= t2_thresh {
            wall_v = mix(0.25, 0.50, clamp((t2_thresh - h2_n1) / max(h2_n2 - h2_n1, 0.05), 0.0, 1.0));
        } else if h2_n3 >= t2_thresh {
            wall_v = mix(0.50, 0.75, clamp((t2_thresh - h2_n2) / max(h2_n3 - h2_n2, 0.05), 0.0, 1.0));
        } else {
            wall_v = mix(0.75, 1.00, clamp((t2_thresh - h2_n3) / max(h2_n4 - h2_n3, 0.05), 0.0, 1.0));
        }
        let snow_top = sample_b(uv - vec2<f32>(0.0, cliff_h_uv * 0.85)).r;
        col = eval_cliff_wall(px, wall_v, false, snow_top, h2_grad.x, mid_n);
    }
    // 2d) North/West/East rim rocky bevel slope where `0.24 <= h2 < t2_thresh` (keeps all cliff borders crisp & sunlit!)
    else if !on_t2_top && h2 >= 0.24 {
        let rim_v = clamp((t2_thresh - h2) / (t2_thresh - 0.24), 0.0, 1.0);
        // Rear north slope catches crisp bright warm stone highlight instead of dark shadow
        let rear_rock = eval_cliff_wall(px, 0.22 + rim_v * 0.55, false, snow_w, h2_grad.x, mid_n);
        col = mix(rear_rock * 1.12, col, smoothstep(0.68, 1.0, rim_v));
    }
    // 2e) Elevated bright Tier-2 Plateau Top Surface!
    else if on_t2_top {
        col = eval_plateau_surface(px, false, snow_w, urban_w, moist, macro_n, mid_n, tuft_h);
        // Bright sunlit southern crest highlight right above the cliff drop!
        let h2_s = sample_a(uv + vec2<f32>(0.0, tile_uv_step.y * 0.35)).r;
        if h2_s < t2_thresh && ramp_w < 0.35 {
            col = col * 1.14 + vec3<f32>(0.03, 0.03, 0.01);
        }
        // Subtle crisp dark outline along northern back crest so plateau edge reads sharply!
        let h2_nb = sample_a(uv - vec2<f32>(0.0, tile_uv_step.y * 0.25)).r;
        if h2_nb < t2_thresh && ramp_w < 0.35 {
            col *= 0.88;
        }
    }

    // ── LAYER 3: TRUE 2.5D ASYMMETRIC TIER-3 PEAK SUMMIT + COOL GRANITE CLIFF + SHADOW ONTO TIER 2! ──
    let t3_thresh = 0.56 + wobble * 0.5;
    let on_t3_top = h3 >= t3_thresh;
    let h3_n1 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 0.25)).g;
    let h3_n2 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 0.50)).g;
    let h3_n3 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 0.75)).g;
    let h3_n4 = sample_a(uv - vec2<f32>(0.0, cliff_h_uv * 1.00)).g;
    let h3_shadow = sample_a(uv - vec2<f32>(tile_uv_step.x * 0.55, cliff_h_uv * 1.50)).g;
    let h3_grad = vec2<f32>(
        sample_a(uv + vec2<f32>(tile_uv_step.x * 0.6, 0.0)).g - sample_a(uv - vec2<f32>(tile_uv_step.x * 0.6, 0.0)).g,
        sample_a(uv + vec2<f32>(0.0, tile_uv_step.y * 0.6)).g - sample_a(uv - vec2<f32>(0.0, tile_uv_step.y * 0.6)).g,
    );

    if !on_t3_top && h3_n4 < t3_thresh && h3_shadow >= 0.48 && ramp_t2 < 0.42 {
        let sh = smoothstep(0.46, 0.78, h3_shadow);
        col *= mix(vec3<f32>(1.0), vec3<f32>(0.60, 0.65, 0.76), sh * 0.80);
    }

    let is_t3_cliff_zone = !on_t3_top && (h3_n4 >= t3_thresh || h3 >= 0.24);
    if is_t3_cliff_zone && ramp_t2 >= 0.34 {
        let ramp_col = eval_ramp_surface(px, true, h3_grad, mid_n);
        col = mix(col, ramp_col, smoothstep(0.30, 0.52, ramp_t2));
    } else if !on_t3_top && h3_n4 >= t3_thresh {
        var wall_v = 0.88;
        if h3_n1 >= t3_thresh {
            wall_v = mix(0.0, 0.25, clamp((t3_thresh - h3) / max(h3_n1 - h3, 0.05), 0.0, 1.0));
        } else if h3_n2 >= t3_thresh {
            wall_v = mix(0.25, 0.50, clamp((t3_thresh - h3_n1) / max(h3_n2 - h3_n1, 0.05), 0.0, 1.0));
        } else if h3_n3 >= t3_thresh {
            wall_v = mix(0.50, 0.75, clamp((t3_thresh - h3_n2) / max(h3_n3 - h3_n2, 0.05), 0.0, 1.0));
        } else {
            wall_v = mix(0.75, 1.00, clamp((t3_thresh - h3_n3) / max(h3_n4 - h3_n3, 0.05), 0.0, 1.0));
        }
        let snow_top = sample_b(uv - vec2<f32>(0.0, cliff_h_uv * 0.85)).r;
        col = eval_cliff_wall(px, wall_v, true, snow_top, h3_grad.x, mid_n);
    } else if !on_t3_top && h3 >= 0.24 {
        let rim_v = clamp((t3_thresh - h3) / (t3_thresh - 0.24), 0.0, 1.0);
        let rear_rock = eval_cliff_wall(px, 0.22 + rim_v * 0.55, true, snow_w, h3_grad.x, mid_n);
        col = mix(rear_rock * 1.12, col, smoothstep(0.68, 1.0, rim_v));
    } else if on_t3_top {
        col = eval_plateau_surface(px, true, snow_w, urban_w, moist, macro_n, mid_n, tuft_h);
        let h3_s = sample_a(uv + vec2<f32>(0.0, tile_uv_step.y * 0.35)).g;
        if h3_s < t3_thresh && ramp_w < 0.35 {
            col = col * 1.14 + vec3<f32>(0.04, 0.04, 0.02);
        }
        let h3_nb = sample_a(uv - vec2<f32>(0.0, tile_uv_step.y * 0.25)).g;
        if h3_nb < t3_thresh && ramp_w < 0.35 {
            col *= 0.88;
        }
    }

    return vec4<f32>(col, 1.0);
}
