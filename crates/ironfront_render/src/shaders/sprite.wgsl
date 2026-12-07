struct CameraUniform {
    cam_pos: vec2<f32>,
    viewport: vec2<f32>,
    zoom: f32,
    time: f32,
    world_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(1) @binding(0) var atlas_tex: texture_2d<f32>;
@group(1) @binding(1) var atlas_samp: sampler;

struct SpriteInstance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) angle: f32,
    @location(3) uv_min: vec2<f32>,
    @location(4) uv_max: vec2<f32>,
    @location(5) team_color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) team_color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: SpriteInstance) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );

    let local = quad[vi] * inst.size;
    let c = cos(inst.angle);
    let s = sin(inst.angle);
    let rot = vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    let wp = inst.pos + rot;

    let screen = (wp - cam.cam_pos) * cam.zoom;
    let ndc = vec2<f32>(
        screen.x / (cam.viewport.x * 0.5),
        -screen.y / (cam.viewport.y * 0.5),
    );

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(inst.uv_min, inst.uv_max, uvs[vi]);
    out.team_color = inst.team_color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(atlas_tex, atlas_samp, in.uv);
    if tex.a < 0.05 {
        discard;
    }

    // Shadow pass mode: negative team_color.a encodes shadow opacity
    if in.team_color.a < 0.0 {
        return vec4<f32>(0.03, 0.05, 0.09, tex.a * abs(in.team_color.a));
    }

    // Pure VFX / Ordnance / Decal sprite mode: team_color.a >= 1.5 encodes (2.0 + alpha)
    // with direct RGB tinting and zero faction-color glaze!
    if in.team_color.a >= 1.5 {
        let a = clamp(in.team_color.a - 2.0, 0.0, 1.0);
        return vec4<f32>(tex.rgb * in.team_color.rgb, tex.a * a);
    }

    // Chroma-key team-color shading: magenta pixels (R ~= B >> G) adopt full faction color * luminance.
    // For realistic olive/steel sprites without magenta masks, apply a tasteful 14% mid-tone camo glaze
    // so outlines, shadows, and specular highlights stay crisp while factions read naturally up close.
    var rgb = tex.rgb;
    if abs(tex.r - tex.b) < 0.06 && tex.r > tex.g + 0.25 {
        rgb = in.team_color.rgb * tex.r;
    } else {
        let luma = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
        let mid_mask = smoothstep(0.14, 0.32, luma) * (1.0 - smoothstep(0.74, 0.92, luma));
        let tinted = rgb * (vec3<f32>(0.76) + in.team_color.rgb * 0.48);
        rgb = mix(rgb, tinted, 0.26 * mid_mask);
    }

    return vec4<f32>(rgb, tex.a * in.team_color.a);
}
