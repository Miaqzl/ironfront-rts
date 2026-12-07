struct CameraUniform {
    cam_pos: vec2<f32>,
    viewport: vec2<f32>,
    zoom: f32,
    time: f32,
    world_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;

struct ShapeInstance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) angle: f32,
    @location(3) kind: u32,
    @location(4) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: ShapeInstance) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
    );

    let l = quad[vi];
    let scaled = l * inst.size;
    let c = cos(inst.angle);
    let s = sin(inst.angle);
    let rot = vec2<f32>(scaled.x * c - scaled.y * s, scaled.x * s + scaled.y * c);
    let wp = inst.pos + rot;

    let screen = (wp - cam.cam_pos) * cam.zoom;
    let ndc = vec2<f32>(
        screen.x / (cam.viewport.x * 0.5),
        -screen.y / (cam.viewport.y * 0.5),
    );

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local = l * 2.0; // [-1, 1]
    out.color = inst.color;
    out.kind = inst.kind;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if in.kind == 0u {
        // Soft feathered wispy particle (gentle quadratic radial falloff -> realistic dust/smoke, NOT hard round balls!)
        let d = length(in.local);
        if d > 1.0 {
            discard;
        }
        let soft = pow(1.0 - d, 1.85);
        return vec4<f32>(in.color.rgb, in.color.a * soft);
    } else if in.kind == 1u {
        // Crisp thin tactical ring (selection circle, shockwaves, water ripples)
        let d = length(in.local);
        if d > 1.0 || d < 0.89 {
            discard;
        }
        return in.color;
    } else if in.kind == 3u {
        // SCI-FI HEXAGONAL ENERGY BARRIER DOME (crisp hex lattice + Fresnel rim + subtle scan wave, NEVER a flat circle!)
        let d = length(in.local);
        if d > 1.0 {
            discard;
        }
        // Procedural hexagonal grid in normalized dome coordinates
        let p = in.local * 5.6;
        let r_hex = vec2<f32>(1.0, 1.7320508);
        let h_hex = r_hex * 0.5;
        let a = p - r_hex * floor(p / r_hex + vec2<f32>(0.5, 0.5));
        let b = (p - h_hex) - r_hex * floor((p - h_hex) / r_hex + vec2<f32>(0.5, 0.5));
        let gv = select(b, a, dot(a, a) < dot(b, b));
        let ag = abs(gv);
        let hex_edge = max(ag.x, ag.x * 0.5 + ag.y * 0.8660254);
        let hex_line = smoothstep(0.41, 0.485, hex_edge);

        // Crisp segmented Fresnel boundary + faint hex lattice concentrated near rim
        let rim = smoothstep(0.945, 0.985, d) * (1.0 - smoothstep(0.988, 1.0, d));
        let edge_mask = smoothstep(0.52, 0.96, d);
        let scan = 0.72 + 0.28 * sin(cam.time * 3.8 + in.local.y * 5.0 - d * 6.0);
        let hex_glow = hex_line * edge_mask * 0.52 * scan;
        let body = smoothstep(0.76, 0.97, d) * 0.065;

        let alpha = clamp((rim * 0.92 + hex_glow + body) * in.color.a, 0.0, 0.88);
        let rgb = in.color.rgb + vec3<f32>((rim + hex_glow) * 0.26);
        return vec4<f32>(rgb, alpha);
    } else if in.kind == 4u {
        // DIRECTIONAL MUZZLE FLASH CONE (bright white core + tapered flame forward along +X)
        let x = in.local.x; // [-1, 1], barrel starts at -1, flame shoots toward +1
        let y = abs(in.local.y);
        let taper = clamp(1.0 - (x + 1.0) * 0.48, 0.0, 1.0);
        if y > taper {
            discard;
        }
        let core = 1.0 - smoothstep(0.0, taper * 0.55, y);
        let tip_fade = 1.0 - smoothstep(0.35, 1.0, x);
        let rgb = mix(in.color.rgb, vec3<f32>(1.0, 0.98, 0.92), core * 0.75);
        return vec4<f32>(rgb, in.color.a * tip_fade * (0.45 + core * 0.55));
    } else if in.kind == 5u {
        // RAZOR-THIN SCREEN-SPACE HAIRLINE RING (constant ~1.6px width at any range or zoom!)
        let d = length(in.local);
        let fw = max(fwidth(d), 0.0015);
        let half_w = fw * 1.15;
        let dist_edge = abs(d - (1.0 - half_w));
        let alpha = 1.0 - smoothstep(half_w * 0.55, half_w * 1.35, dist_edge);
        if alpha < 0.02 {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * alpha);
    } else {
        // Oriented rectangle (treads, footprints, wakes, laser beams, projectiles, HP bars)
        return in.color;
    }
}
