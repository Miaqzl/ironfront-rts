struct CameraUniform {
    cam_pos: vec2<f32>,
    viewport: vec2<f32>,
    zoom: f32,
    time: f32,
    world_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
// Bilinearly sampled Fog-of-War texture: R = 0.0 (unexplored), 0.5 (explored), 1.0 (visible)
@group(1) @binding(0) var fog_tex: texture_2d<f32>;
@group(1) @binding(1) var fog_samp: sampler;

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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = clamp(in.world_pos / cam.world_size, vec2<f32>(0.002), vec2<f32>(0.998));
    let v = textureSample(fog_tex, fog_samp, uv).r;

    // Smooth Rusted-Warfare style two-step fog (black unexplored -> soft dark explored -> clear visible)
    // ZERO grid seams!
    let explored_t = smoothstep(0.18, 0.42, v);
    let visible_t = smoothstep(0.58, 0.88, v);

    let alpha_unexplored = 0.94;
    let alpha_explored = 0.44;
    let alpha = mix(alpha_unexplored, mix(alpha_explored, 0.0, visible_t), explored_t);

    if alpha < 0.01 {
        discard;
    }
    return vec4<f32>(0.015, 0.022, 0.04, alpha);
}
