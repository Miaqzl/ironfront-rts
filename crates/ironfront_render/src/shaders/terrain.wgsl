struct CameraUniform {
    cam_pos: vec2<f32>,
    viewport: vec2<f32>,
    zoom: f32,
    time: f32,
    world_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
// R = continuous elevation, G = moisture, B = ramp_mask, A = latitude
@group(1) @binding(0) var terrain_tex: texture_2d<f32>;
@group(1) @binding(1) var terrain_samp: sampler;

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

fn smooth_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Crisp 4-unit pixel-art world grid (matching Rusted Warfare pixel scale)
    let px = floor(in.world_pos * 0.25);
    let uv = clamp(in.world_pos / cam.world_size, vec2<f32>(0.002), vec2<f32>(0.998));

    // Clean bilinear heightfield sampling (NO high-freq threshold noise -> zero Swiss-cheese holes!)
    let data = textureSample(terrain_tex, terrain_samp, uv);
    let h = data.r;
    let moist = data.g;
    let ramp = data.b;
    let lat = data.a;

    // Finite-difference elevation gradient for 3D sculpted ridge/cliff lighting
    let eps = vec2<f32>(1.0 / 160.0, 1.0 / 160.0);
    let h_l = textureSample(terrain_tex, terrain_samp, uv - vec2<f32>(eps.x, 0.0)).r;
    let h_r = textureSample(terrain_tex, terrain_samp, uv + vec2<f32>(eps.x, 0.0)).r;
    let h_u = textureSample(terrain_tex, terrain_samp, uv - vec2<f32>(0.0, eps.y)).r;
    let h_d = textureSample(terrain_tex, terrain_samp, uv + vec2<f32>(0.0, eps.y)).r;
    let grad = vec2<f32>(h_r - h_l, h_d - h_u);
    let slope = length(grad);
    let sun_dot = dot(
        normalize(vec3<f32>(-grad.x * 16.0, -grad.y * 16.0, 1.0)),
        normalize(vec3<f32>(-0.65, -0.65, 0.85)),
    );

    let n = hash21(px);
    let tile_grain = smooth_noise(px * 0.30);

    var col = vec3<f32>(0.22, 0.38, 0.18);

    if h < 0.27 {
        // LOWER TIER: Smooth calm deep ocean (ZERO white grainy dots!)
        let wave1 = smooth_noise(in.world_pos * 0.018 + vec2<f32>(cam.time * 0.25, cam.time * 0.12));
        let wave2 = smooth_noise(in.world_pos * 0.032 - vec2<f32>(cam.time * 0.18, -cam.time * 0.14));
        let w = wave1 * 0.6 + wave2 * 0.4;
        col = mix(vec3<f32>(0.055, 0.185, 0.39), vec3<f32>(0.085, 0.255, 0.48), w);
    } else if h < 0.36 {
        // Shallow coastal water (smooth depth transition + soft shore foam, ZERO dots!)
        let depth_t = (h - 0.27) / 0.09;
        let wave = smooth_noise(in.world_pos * 0.025 + vec2<f32>(cam.time * 0.30, -cam.time * 0.15));
        let base_shallow = mix(vec3<f32>(0.08, 0.25, 0.48), vec3<f32>(0.15, 0.42, 0.61), depth_t);
        col = mix(base_shallow * 0.94, base_shallow * 1.07, wave);
        if h > 0.346 {
            let shore_t = smoothstep(0.346, 0.360, h);
            let foam = 0.5 + 0.5 * sin(cam.time * 2.2 + wave * 5.0);
            col = mix(col, vec3<f32>(0.68, 0.84, 0.92), shore_t * (0.30 + foam * 0.25));
        }
    } else if h < 0.382 {
        // Sculpted shoreline bank
        let bank = mix(vec3<f32>(0.34, 0.27, 0.19), vec3<f32>(0.58, 0.50, 0.36), (h - 0.36) / 0.022);
        col = bank * (0.76 + sun_dot * 0.38);
    } else if h < 0.42 {
        // Curved Sandy Beach
        col = vec3<f32>(0.66, 0.58, 0.41);
        if n > 0.82 {
            col += vec3<f32>(0.05, 0.04, 0.02);
        } else if n < 0.18 {
            col -= vec3<f32>(0.05, 0.04, 0.03);
        }
    } else if h >= 0.640 && h < 0.702 {
        if ramp > 0.35 {
            // Crisp military gravel/dirt Ramp clearly distinct from cliff walls (no flat gray oval!)
            let road_base = vec3<f32>(0.46, 0.39, 0.28);
            let stripe = sin((px.x + px.y) * 0.55) * 0.5 + 0.5;
            col = mix(road_base * 0.90, road_base * 1.08, step(0.65, stripe));
            if n > 0.80 {
                col += vec3<f32>(0.04, 0.03, 0.02);
            }
            col *= (0.88 + sun_dot * 0.22);
        } else {
            // High-contrast 3D Terraced Cliff Wall (bright top lip + vertical rock striations + dark foot!)
            let ridge_band = (h - 0.640) / 0.062;
            let strata = sin(px.x * 0.75 + tile_grain * 4.0) * 0.5 + 0.5;
            var rock = mix(vec3<f32>(0.20, 0.16, 0.13), vec3<f32>(0.38, 0.31, 0.24), strata);
            // Crisp sunlit top cliff edge & dark cliff base outline so elevation tier pops immediately
            let top_rim = smoothstep(0.82, 0.98, ridge_band);
            let foot_outline = smoothstep(0.0, 0.18, ridge_band);
            col = rock * (0.42 + sun_dot * 0.75) * (0.45 + foot_outline * 0.55);
            col = mix(col, vec3<f32>(0.58, 0.50, 0.38), top_rim * 0.55);
        }
    } else if h >= 0.702 {
        // UPPER TIER: Elevated Highland Plateau (brighter crisp tone + subtle inner rim highlight)
        let edge_hi = 1.0 + (1.0 - smoothstep(0.702, 0.725, h)) * 0.12;
        if lat < 0.38 {
            col = vec3<f32>(0.82, 0.88, 0.94);
            if n > 0.84 {
                col = vec3<f32>(0.92, 0.96, 1.0);
            } else if n < 0.16 {
                col = vec3<f32>(0.72, 0.79, 0.86);
            }
        } else {
            col = vec3<f32>(0.30, 0.46, 0.22) * edge_hi;
            if n > 0.78 {
                col = vec3<f32>(0.36, 0.53, 0.27) * edge_hi;
            } else if n < 0.20 {
                col = vec3<f32>(0.24, 0.38, 0.18) * edge_hi;
            }
        }
    } else {
        // GROUND TIER: Clean continuous multi-biome plains
        if lat < 0.32 && moist > 0.42 {
            // Clean continuous Arctic snowfield (no brown holes!)
            col = vec3<f32>(0.78, 0.84, 0.90);
            if n > 0.84 {
                col = vec3<f32>(0.88, 0.93, 0.97);
            } else if n < 0.16 {
                col = vec3<f32>(0.68, 0.75, 0.83);
            }
        } else if lat > 0.68 && moist < 0.52 {
            // Arid desert sand
            col = vec3<f32>(0.66, 0.57, 0.39);
            if n > 0.82 {
                col += vec3<f32>(0.04, 0.03, 0.02);
            } else if n < 0.18 {
                col -= vec3<f32>(0.04, 0.03, 0.02);
            }
        } else if moist < 0.42 {
            // Gritty military dirt
            col = vec3<f32>(0.38, 0.30, 0.22);
            if n > 0.80 {
                col = vec3<f32>(0.44, 0.35, 0.26);
            } else if n < 0.18 {
                col = vec3<f32>(0.31, 0.24, 0.17);
            }
        } else {
            // Rich tactical pixel grassland (matching Screenshot 4's crisp pixel variation!)
            col = vec3<f32>(0.20, 0.37, 0.15);
            if n > 0.78 {
                col = vec3<f32>(0.26, 0.44, 0.19);
            } else if n < 0.20 {
                col = vec3<f32>(0.15, 0.29, 0.11);
            }
        }
    }

    // Subtle ground ambient shadow at the foot of cliffs
    if h >= 0.42 && h < 0.645 && slope > 0.028 {
        col *= (1.0 - clamp(slope * 4.0, 0.0, 0.26));
    }

    return vec4<f32>(col, 1.0);
}
