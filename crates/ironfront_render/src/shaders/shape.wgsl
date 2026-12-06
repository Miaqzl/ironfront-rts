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
        // ULTRA-THIN SCI-FI ENERGY SHIELD (razor-thin glowing rim + whisper-faint interior!)
        let d = length(in.local);
        if d > 1.0 {
            discard;
        }
        let rim = smoothstep(0.935, 0.985, d) * (1.0 - smoothstep(0.985, 1.0, d));
        let inner = smoothstep(0.70, 0.96, d) * 0.09 + 0.025;
        let pulse = 0.88 + 0.12 * sin(cam.time * 4.5 + in.local.x * 6.0);
        let alpha = clamp((rim * 1.15 + inner) * in.color.a * pulse, 0.0, 0.92);
        return vec4<f32>(in.color.rgb + vec3<f32>(rim * 0.25), alpha);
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
