use glam::Vec2;
use ironfront_core::{
    CustomMapArchetype, MapGenConfig, MapPreset, MovementDomain, TerrainType, MAX_FACTIONS,
};

use super::validator::{compute_spawn_reachability, finalize_and_validate_topology};
use super::{GameMap, TILE_SIZE};

pub(super) fn generate_with_config(cfg: MapGenConfig) -> GameMap {
    let width = cfg.width.max(80);
    let height = cfg.height.max(80);
    let preset = cfg.preset;
    let seed = if preset.is_custom_seed() {
        cfg.seed
    } else {
        preset.canonical_seed()
    };
    let total = width * height;
    let mut tiles = vec![TerrainType::Grass; total];
    let mut tier = vec![1u8; total];
    let mut elevation = vec![0.5; total];
    let mut moisture = vec![0.5; total];
    let mut ramp_mask = vec![0.0; total];

    let wf = width as f32;
    let hf = height as f32;
    let h_scale = if preset.is_custom_seed() {
        cfg.highland_scale.clamp(0.0, 1.8)
    } else {
        1.0
    };
    let w_bias = if preset.is_custom_seed() {
        cfg.water_bias.clamp(-0.18, 0.18)
    } else {
        0.0
    };

    // Resolve spawn tile coordinates FIRST so highland heightfields naturally curve around spawn bases
    // instead of getting circular crater holes punched through their centers!
    let norm_spawns = if cfg.use_custom_spawns {
        cfg.custom_spawns
    } else {
        preset.official_spawns()
    };
    let mut spawn_points = [Vec2::ZERO; MAX_FACTIONS];
    let mut spawn_tiles = Vec::with_capacity(MAX_FACTIONS);
    let mut spawn_norm_clamped = Vec::with_capacity(MAX_FACTIONS);
    for (i, &[su, sv]) in norm_spawns.iter().enumerate() {
        let cu = su.clamp(0.08, 0.92);
        let cv = sv.clamp(0.08, 0.92);
        let stx = ((cu * wf) as usize).clamp(7, width.saturating_sub(8));
        let sty = ((cv * hf) as usize).clamp(7, height.saturating_sub(8));
        spawn_tiles.push((stx, sty));
        spawn_norm_clamped.push((stx as f32 / wf, sty as f32 / hf));
        spawn_points[i] = Vec2::new(
            stx as f32 * TILE_SIZE + TILE_SIZE * 0.5,
            sty as f32 * TILE_SIZE + TILE_SIZE * 0.5,
        );
    }

    // Whether this map archetype features dramatic 3-tier mountain summits (`0/1/2/3`) or classic 2-tier plateaus (`0/1/2`)
    let allow_peak_tier = match preset {
        MapPreset::HighlandValleys | MapPreset::FrozenFrontier | MapPreset::UrbanCitadel => true,
        MapPreset::CustomSeed => matches!(
            cfg.custom_archetype,
            CustomMapArchetype::HighlandPlateau | CustomMapArchetype::Continents
        ) && h_scale >= 0.85,
        _ => false,
    };

    for y in 0..height {
        for x in 0..width {
            let u = x as f32 / wf;
            let v = y as f32 / hf;

            let warp_x =
                (fbm(u * 2.5 + 11.3, v * 2.5 + 4.7, seed.wrapping_add(101)) - 0.5) * 0.09;
            let warp_y =
                (fbm(u * 2.5 + 23.1, v * 2.5 + 19.4, seed.wrapping_add(202)) - 0.5) * 0.09;
            let wu = u + warp_x;
            let wv = v + warp_y;

            let n1 = fbm(wu * 3.4, wv * 3.4, seed);
            let n2 = fbm(wu * 7.5 + 31.7, wv * 7.5 + 17.3, seed.wrapping_add(1337));

            let edge_ring = ((u - 0.5).hypot(v - 0.5) - 0.36).abs();
            let ring_boost = (0.14 - edge_ring).max(0.0) * 1.4;

            let (mut h, mut m, ramp) = match preset {
                MapPreset::ArchipelagoStrait => {
                    let diag_dist = ((wu + wv) - 1.0).abs();
                    let strait = (0.23 - diag_dist).max(0.0) * 1.95;
                    // Twin tactical bluffs overlooking the strait (positioned cleanly away from P5/P6 spawns!)
                    let north_p = smooth_bump((wu - 0.34).hypot((wv - 0.28) * 1.1), 0.13)
                        * 0.36
                        * h_scale;
                    let south_p = smooth_bump((wu - 0.66).hypot((wv - 0.72) * 1.1), 0.13)
                        * 0.36
                        * h_scale;
                    let center = smooth_bump((wu - 0.50).hypot(wv - 0.50), 0.13) * 0.52;
                    let h = 0.49 + (n1 - 0.5) * 0.24 + (n2 - 0.5) * 0.07 - strait
                        + ring_boost
                        + north_p
                        + south_p
                        + center;
                    let r = ramp_corridor(u, v, 0.24, 0.24, 0.38, 0.30, 0.048)
                        .max(ramp_corridor(u, v, 0.76, 0.76, 0.62, 0.70, 0.048))
                        .max(ramp_corridor(u, v, 0.41, 0.45, 0.50, 0.50, 0.042))
                        .max(ramp_corridor(u, v, 0.59, 0.55, 0.50, 0.50, 0.042));
                    (
                        h,
                        fbm(wu * 3.0 + 5.1, wv * 3.0 + 9.4, seed.wrapping_add(9001)),
                        r,
                    )
                }
                MapPreset::CustomSeed => {
                    let m_rand = fbm(wu * 3.0 + 5.1, wv * 3.0 + 9.4, seed.wrapping_add(9001));
                    match cfg.custom_archetype {
                        CustomMapArchetype::Continents => {
                            let c1 = fbm(wu * 2.1 + 7.3, wv * 2.1 + 3.9, seed.wrapping_add(303));
                            let ridge = (1.0 - (n1 * 2.0 - 1.0).abs()) * 0.34 * h_scale;
                            let h = 0.37 + (c1 - 0.42) * 0.68 + (n2 - 0.5) * 0.09
                                + ridge
                                + ring_boost * 1.15;
                            (h, m_rand, 0.0)
                        }
                        CustomMapArchetype::Archipelago => {
                            let isl = fbm(wu * 4.8 + 13.0, wv * 4.8 + 8.0, seed.wrapping_add(404));
                            let h = 0.19 + (isl - 0.36) * 0.72 + (n2 - 0.5) * 0.09
                                + ring_boost * 1.85;
                            (h, (m_rand + 0.15).min(1.0), 0.0)
                        }
                        CustomMapArchetype::RiverValley => {
                            let r1 = (wu - 0.5 + (wv * 4.2 + (seed % 7) as f32).sin() * 0.11).abs();
                            let r2 = (wv - 0.5 + (wu * 3.8 + (seed % 5) as f32).cos() * 0.10).abs();
                            let river = (0.062 - r1).max(0.0) * 4.2 + (0.052 - r2).max(0.0) * 3.8;
                            let ford1 = smooth_bump((u - 0.5).hypot(v - 0.25), 0.06) * 0.38;
                            let ford2 = smooth_bump((u - 0.5).hypot(v - 0.75), 0.06) * 0.38;
                            let ford3 = smooth_bump((u - 0.25).hypot(v - 0.5), 0.06) * 0.38;
                            let ford4 = smooth_bump((u - 0.75).hypot(v - 0.5), 0.06) * 0.38;
                            let hills = (n1 - 0.50).max(0.0) * 0.62 * h_scale;
                            let h = 0.52 + (n2 - 0.5) * 0.08 - river
                                + ford1
                                + ford2
                                + ford3
                                + ford4
                                + hills;
                            (h, m_rand, 0.0)
                        }
                        CustomMapArchetype::HighlandPlateau => {
                            let plat =
                                fbm(wu * 2.8 + 2.2, wv * 2.8 + 19.8, seed.wrapping_add(505));
                            let canyon = (0.075 - ((wu - wv).abs())).max(0.0) * 2.2;
                            let h = 0.50 + (plat - 0.40) * 0.78 * h_scale.max(0.6)
                                + (n2 - 0.5) * 0.08
                                - canyon
                                + ring_boost * 0.55;
                            let r = ramp_corridor(u, v, 0.20, 0.50, 0.80, 0.50, 0.055)
                                .max(ramp_corridor(u, v, 0.50, 0.20, 0.50, 0.80, 0.055));
                            (h, m_rand, r)
                        }
                        CustomMapArchetype::PangeaLand => {
                            let hills = (n1 - 0.52).max(0.0) * 0.58 * h_scale;
                            let lakes = (0.10 - n1).max(0.0) * 1.4;
                            let h = 0.52 + (n1 - 0.5) * 0.20 + (n2 - 0.5) * 0.07 + hills - lakes;
                            (h, m_rand, 0.0)
                        }
                        CustomMapArchetype::RingAtoll => {
                            let dist = (wu - 0.5).hypot(wv - 0.5);
                            let lagoon = (0.12 - (dist - 0.23).abs()).max(0.0) * 3.4;
                            let center = smooth_bump(dist, 0.14) * 0.62;
                            let outer = smooth_bump((dist - 0.40).abs(), 0.12) * 0.42;
                            let h = 0.42 + (n1 - 0.5) * 0.18 - lagoon + center + outer
                                + (n2 - 0.5) * 0.11 * h_scale;
                            let r = ramp_corridor(u, v, 0.5, 0.08, 0.5, 0.92, 0.045)
                                .max(ramp_corridor(u, v, 0.08, 0.5, 0.92, 0.5, 0.045));
                            (h, m_rand, r)
                        }
                    }
                }
                MapPreset::TwinShores => {
                    let channel = (0.16 - (u - 0.5).abs()).max(0.0) * 2.8;
                    let bridge_n = smooth_bump((v - 0.28).abs(), 0.058) * 0.44;
                    let bridge_s = smooth_bump((v - 0.72).abs(), 0.058) * 0.44;
                    let bluff_l = smooth_bump((u - 0.27).hypot((v - 0.5) * 0.95), 0.13)
                        * 0.36
                        * h_scale;
                    let bluff_r = smooth_bump((u - 0.73).hypot((v - 0.5) * 0.95), 0.13)
                        * 0.36
                        * h_scale;
                    let h = 0.54 + (n1 - 0.5) * 0.14 - channel
                        + bridge_n
                        + bridge_s
                        + bluff_l
                        + bluff_r;
                    let r = ramp_corridor(u, v, 0.15, 0.50, 0.35, 0.50, 0.050)
                        .max(ramp_corridor(u, v, 0.65, 0.50, 0.85, 0.50, 0.050));
                    (h, 0.56, r)
                }
                MapPreset::UrbanCitadel => {
                    let ave_x = ((u * 6.0).fract() - 0.5).abs();
                    let ave_y = ((v * 6.0).fract() - 0.5).abs();
                    let is_road = ave_x < 0.13 || ave_y < 0.13;
                    let moat_r = (u - 0.5).hypot(v - 0.5);
                    let moat = (0.042 - (moat_r - 0.26).abs()).max(0.0) * 7.8;
                    let bridge = smooth_bump((u - 0.5).abs(), 0.038)
                        .max(smooth_bump((v - 0.5).abs(), 0.038))
                        * 0.38;
                    let tier2_ring = smooth_bump(moat_r, 0.21) * 0.32 * h_scale.max(0.7);
                    let tier3_core = smooth_bump(moat_r, 0.115) * 0.28 * h_scale.max(0.7);
                    let h_base = if is_road { 0.51 } else { 0.55 };
                    let h = h_base + (n2 - 0.5) * 0.04 - (moat - bridge).max(0.0)
                        + tier2_ring
                        + tier3_core;
                    let r = ramp_corridor(u, v, 0.50, 0.22, 0.50, 0.78, 0.048)
                        .max(ramp_corridor(u, v, 0.22, 0.50, 0.78, 0.50, 0.048));
                    (h, if is_road { 0.28 } else { 0.45 }, r)
                }
                MapPreset::HighlandValleys => {
                    let river = (0.062 - ((wu + wv) - 1.0).abs()).max(0.0) * 3.3;
                    let p1 = smooth_bump((wu - 0.34).hypot(wv - 0.34), 0.19) * 0.34 * h_scale;
                    let s1 = smooth_bump((wu - 0.34).hypot(wv - 0.34), 0.105) * 0.26 * h_scale;
                    let p2 = smooth_bump((wu - 0.66).hypot(wv - 0.66), 0.19) * 0.34 * h_scale;
                    let s2 = smooth_bump((wu - 0.66).hypot(wv - 0.66), 0.105) * 0.26 * h_scale;
                    let h = 0.52 + (n1 - 0.5) * 0.18 - river + ring_boost * 0.45 + p1 + s1 + p2 + s2;
                    let r = ramp_corridor(u, v, 0.20, 0.26, 0.38, 0.38, 0.050)
                        .max(ramp_corridor(u, v, 0.80, 0.74, 0.62, 0.62, 0.050))
                        .max(ramp_corridor(u, v, 0.44, 0.44, 0.56, 0.56, 0.050));
                    (
                        h,
                        fbm(wu * 2.5 + 3.0, wv * 2.5 + 7.0, seed.wrapping_add(555)),
                        r,
                    )
                }
                MapPreset::OceanicIslands => {
                    let mid_isl = smooth_bump((wu - 0.50).hypot(wv - 0.50), 0.17) * 0.60;
                    let h = 0.22 + (n1 - 0.5) * 0.18 + ring_boost * 2.2 + mid_isl;
                    let r = ramp_corridor(u, v, 0.42, 0.42, 0.58, 0.58, 0.048);
                    (h, 0.62, r)
                }
                MapPreset::FrozenFrontier => {
                    let channel = (0.14 - ((wu - 0.5).abs() * 1.4)).max(0.0) * 2.2;
                    let bridge = smooth_bump((v - 0.5).abs(), 0.11) * 0.38;
                    let ridge_n = smooth_bump((wu - 0.5).hypot(wv - 0.24), 0.17) * 0.35 * h_scale;
                    let peak_n = smooth_bump((wu - 0.5).hypot(wv - 0.24), 0.092) * 0.26 * h_scale;
                    let ridge_s = smooth_bump((wu - 0.5).hypot(wv - 0.76), 0.17) * 0.35 * h_scale;
                    let peak_s = smooth_bump((wu - 0.5).hypot(wv - 0.76), 0.092) * 0.26 * h_scale;
                    let h = 0.51 + (n1 - 0.5) * 0.16 - channel
                        + bridge
                        + ring_boost * 0.45
                        + ridge_n
                        + peak_n
                        + ridge_s
                        + peak_s;
                    let r = ramp_corridor(u, v, 0.34, 0.24, 0.66, 0.24, 0.048)
                        .max(ramp_corridor(u, v, 0.34, 0.76, 0.66, 0.76, 0.048));
                    (h, 0.80, r)
                }
            };

            h -= w_bias;
            if preset == MapPreset::FrozenFrontier {
                m = 0.80;
            }

            // Smoothly pull terrain around spawn bases toward flat Tier-1 ground BEFORE tier thresholding,
            // so plateaus naturally curve AROUND bases instead of getting donut craters punched inside them!
            for &(su, sv) in &spawn_norm_clamped {
                let d = (u - su).hypot(v - sv);
                let pull = smooth_bump(d, 0.085);
                if pull > 0.0 {
                    h = h * (1.0 - pull) + 0.50 * pull;
                }
            }

            let idx = y * width + x;
            let hc = h.clamp(0.0, 1.0);
            elevation[idx] = hc;
            moisture[idx] = m.clamp(0.0, 1.0);
            ramp_mask[idx] = ramp;

            tier[idx] = if hc < 0.27 {
                0
            } else if allow_peak_tier && hc >= 0.805 {
                3
            } else if hc >= 0.640 {
                2
            } else {
                1
            };
        }
    }

    // Run strict Topology Validator: zero donut holes, clean plateaus, 100% sealed cliffs, guaranteed wide ramps!
    finalize_and_validate_topology(
        width,
        height,
        preset,
        &mut tiles,
        &mut tier,
        &mut elevation,
        &moisture,
        &mut ramp_mask,
        &spawn_tiles,
    );

    let mut map = GameMap {
        width,
        height,
        preset,
        tiles,
        tier,
        elevation,
        moisture,
        ramp_mask,
        spawn_points,
        resource_nodes: Vec::new(),
    };

    // Populate strategic resource veins (verified same-tier 2x2 footprint & spawn reachability!)
    let reachable_amphib = compute_spawn_reachability(&map, MovementDomain::Amphibious);
    let ww = map.world_width();
    let wh = map.world_height();
    let min_sep_sq = 112.0 * 112.0;

    let try_add_vein = |nodes: &mut Vec<Vec2>, map: &mut GameMap, raw: Vec2, force_clear: bool| {
        let p = GameMap::snap_resource_node(Vec2::new(
            raw.x.clamp(TILE_SIZE * 4.0, ww - TILE_SIZE * 4.0),
            raw.y.clamp(TILE_SIZE * 4.0, wh - TILE_SIZE * 4.0),
        ));
        if nodes.iter().any(|n| n.distance_squared(p) < min_sep_sq) {
            return;
        }
        if map
            .spawn_points
            .iter()
            .any(|sp| sp.distance_squared(p) < 86.0 * 86.0)
        {
            return;
        }
        let (tx, ty) = map.world_to_tile(p);
        if force_clear {
            let dry_tile = if preset == MapPreset::FrozenFrontier {
                TerrainType::Snow
            } else {
                TerrainType::Grass
            };
            let center_tier = map.tier_at_tile(tx, ty);
            if center_tier <= 1 {
                for oy in -2i32..=2 {
                    for ox in -2i32..=2 {
                        let nx = (tx as i32 + ox).clamp(1, width as i32 - 2) as usize;
                        let ny = (ty as i32 + oy).clamp(1, height as i32 - 2) as usize;
                        let tidx = ny * width + nx;
                        if map.tier[tidx] <= 1
                            && !map.tiles[tidx].is_passable(MovementDomain::Building)
                        {
                            map.tiles[tidx] = dry_tile;
                            map.tier[tidx] = 1;
                            map.elevation[tidx] = 0.50;
                        }
                    }
                }
            }
            if map.is_footprint_valid_and_level(p, MovementDomain::Building, [2, 2]) {
                nodes.push(p);
            }
        } else {
            let tidx = ty * width + tx;
            if reachable_amphib[tidx]
                && map.is_footprint_valid_and_level(p, MovementDomain::Building, [2, 2])
            {
                nodes.push(p);
            }
        }
    };

    let mut nodes = Vec::new();
    if cfg.use_custom_resource_nodes && !cfg.custom_resource_nodes.is_empty() {
        for &[nu, nv] in &cfg.custom_resource_nodes {
            try_add_vein(&mut nodes, &mut map, Vec2::new(nu * ww, nv * wh), true);
        }
    } else {
        let center = Vec2::new(ww * 0.5, wh * 0.5);
        for i in 0..MAX_FACTIONS {
            let sp = map.spawn_points[i];
            let to_c = (center - sp).normalize_or_zero();
            let perp = Vec2::new(-to_c.y, to_c.x);
            let v1 = sp - to_c * 96.0 + perp * 112.0;
            let v2 = sp - to_c * 96.0 - perp * 112.0;
            try_add_vein(&mut nodes, &mut map, v1, true);
            try_add_vein(&mut nodes, &mut map, v2, true);
        }
        let strategic_norm: &[[f32; 2]] = match preset {
            MapPreset::ArchipelagoStrait => &[
                [0.50, 0.50],
                [0.34, 0.28],
                [0.66, 0.72],
                [0.24, 0.34],
                [0.76, 0.66],
                [0.42, 0.22],
                [0.58, 0.78],
                [0.18, 0.66],
                [0.82, 0.34],
            ],
            MapPreset::TwinShores => &[
                [0.32, 0.32],
                [0.68, 0.68],
                [0.32, 0.68],
                [0.68, 0.32],
                [0.27, 0.50],
                [0.73, 0.50],
                [0.42, 0.20],
                [0.58, 0.80],
                [0.42, 0.80],
                [0.58, 0.20],
            ],
            MapPreset::UrbanCitadel => &[
                [0.50, 0.50],
                [0.34, 0.34],
                [0.66, 0.66],
                [0.66, 0.34],
                [0.34, 0.66],
                [0.50, 0.35],
                [0.50, 0.65],
                [0.35, 0.50],
                [0.65, 0.50],
            ],
            MapPreset::HighlandValleys => &[
                [0.50, 0.50],
                [0.34, 0.34],
                [0.66, 0.66],
                [0.34, 0.66],
                [0.66, 0.34],
                [0.50, 0.28],
                [0.50, 0.72],
                [0.28, 0.50],
                [0.72, 0.50],
            ],
            MapPreset::OceanicIslands => &[
                [0.50, 0.50],
                [0.36, 0.34],
                [0.64, 0.66],
                [0.36, 0.66],
                [0.64, 0.34],
                [0.50, 0.28],
                [0.50, 0.72],
            ],
            MapPreset::FrozenFrontier => &[
                [0.50, 0.50],
                [0.50, 0.24],
                [0.50, 0.76],
                [0.34, 0.32],
                [0.66, 0.68],
                [0.34, 0.68],
                [0.66, 0.32],
                [0.30, 0.50],
                [0.70, 0.50],
            ],
            MapPreset::CustomSeed => &[
                [0.50, 0.50],
                [0.34, 0.34],
                [0.66, 0.66],
                [0.34, 0.66],
                [0.66, 0.34],
                [0.50, 0.26],
                [0.50, 0.74],
                [0.26, 0.50],
                [0.74, 0.50],
            ],
        };
        for &[su, sv] in strategic_norm {
            try_add_vein(&mut nodes, &mut map, Vec2::new(su * ww, sv * wh), false);
        }
    }
    map.resource_nodes = nodes;
    map
}

fn smooth_bump(dist: f32, radius: f32) -> f32 {
    let t = (1.0 - dist / radius).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ramp_corridor(u: f32, v: f32, x0: f32, y0: f32, x1: f32, y1: f32, half_w: f32) -> f32 {
    let p = Vec2::new(u, v);
    let a = Vec2::new(x0, y0);
    let b = Vec2::new(x1, y1);
    let ab = b - a;
    let len_sq = ab.length_squared().max(1e-6);
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = a + ab * t;
    let d = p.distance(proj);
    (1.0 - d / half_w).clamp(0.0, 1.0)
}

fn hash2(x: i32, y: i32, seed: u64) -> f32 {
    let mut h = (x as u64).wrapping_mul(374_761_393)
        ^ (y as u64).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(1_442_695_041);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let xf = x - xi as f32;
    let yf = y - yi as f32;
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = yf * yf * (3.0 - 2.0 * yf);

    let a = hash2(xi, yi, seed);
    let b = hash2(xi + 1, yi, seed);
    let c = hash2(xi, yi + 1, seed);
    let d = hash2(xi + 1, yi + 1, seed);

    let ab = a + (b - a) * u;
    let cd = c + (d - c) * u;
    ab + (cd - ab) * v
}

fn fbm(x: f32, y: f32, seed: u64) -> f32 {
    let mut total = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for i in 0..4 {
        total += value_noise(x * freq, y * freq, seed.wrapping_add(i * 97)) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.02;
    }
    total / norm
}
