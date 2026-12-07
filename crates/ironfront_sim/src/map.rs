use glam::Vec2;
use ironfront_core::{
    CustomMapArchetype, MapGenConfig, MapPreset, MovementDomain, TerrainType, MAX_FACTIONS,
};
use serde::{Deserialize, Serialize};

pub const TILE_SIZE: f32 = 32.0;

/// Multi-biome, 3-tier vertical RTS map (Lower Deep Sea / Ground Plains / Upper Highlands & Ramps).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameMap {
    pub width: usize,
    pub height: usize,
    pub preset: MapPreset,
    pub tiles: Vec<TerrainType>,
    pub elevation: Vec<f32>,
    pub moisture: Vec<f32>,
    pub ramp_mask: Vec<f32>,
    /// Guaranteed buildable, open spawn world coordinates for up to 10 factions.
    pub spawn_points: [Vec2; MAX_FACTIONS],
    /// Strategic resource mineral vein coordinates (snapped to 32px grid for 2x2 extractors).
    #[serde(default)]
    pub resource_nodes: Vec<Vec2>,
}

impl GameMap {
    pub fn generate_skirmish(width: usize, height: usize, seed: u64) -> Self {
        Self::generate_with_config(MapGenConfig {
            width,
            height,
            seed,
            ..Default::default()
        })
    }

    pub fn generate(width: usize, height: usize, seed: u64, preset: MapPreset) -> Self {
        Self::generate_with_config(MapGenConfig {
            width,
            height,
            seed,
            preset,
            ..Default::default()
        })
    }

    pub fn generate_with_config(cfg: MapGenConfig) -> Self {
        let width = cfg.width.max(80);
        let height = cfg.height.max(80);
        let preset = cfg.preset;
        // Official maps always use their canonical deterministic seed & balanced terrain!
        let seed = if preset.is_custom_seed() {
            cfg.seed
        } else {
            preset.canonical_seed()
        };
        let total = width * height;
        let mut tiles = vec![TerrainType::Grass; total];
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

        for y in 0..height {
            for x in 0..width {
                let u = x as f32 / wf;
                let v = y as f32 / hf;

                let warp_x =
                    (fbm(u * 2.8 + 11.3, v * 2.8 + 4.7, seed.wrapping_add(101)) - 0.5) * 0.14;
                let warp_y =
                    (fbm(u * 2.8 + 23.1, v * 2.8 + 19.4, seed.wrapping_add(202)) - 0.5) * 0.14;
                let wu = u + warp_x;
                let wv = v + warp_y;

                let n1 = fbm(wu * 3.8, wv * 3.8, seed);
                let n2 = fbm(wu * 8.5 + 31.7, wv * 8.5 + 17.3, seed.wrapping_add(1337));

                // Perimeter ring boost so up to 10 factions around the map edges always have solid buildable land
                let edge_ring = ((u - 0.5).hypot(v - 0.5) - 0.36).abs();
                let ring_boost = (0.14 - edge_ring).max(0.0) * 1.4;

                let (mut h, mut m, ramp) = match preset {
                    MapPreset::ArchipelagoStrait => {
                        let diag_dist = ((wu + wv) - 1.0).abs();
                        let strait = (0.25 - diag_dist).max(0.0) * 1.95;
                        let north_p = smooth_bump((wu - 0.42).hypot((wv - 0.16) * 1.25), 0.14)
                            * 0.36
                            * h_scale;
                        let south_p = smooth_bump((wu - 0.58).hypot((wv - 0.84) * 1.25), 0.14)
                            * 0.36
                            * h_scale;
                        let center = smooth_bump((wu - 0.50).hypot(wv - 0.50), 0.12) * 0.56;
                        let h = 0.49 + (n1 - 0.5) * 0.32 + (n2 - 0.5) * 0.10 - strait
                            + ring_boost
                            + north_p
                            + south_p
                            + center;
                        let r = ramp_corridor(u, v, 0.33, 0.22, 0.42, 0.18, 0.036)
                            .max(ramp_corridor(u, v, 0.67, 0.78, 0.58, 0.82, 0.036))
                            .max(ramp_corridor(u, v, 0.43, 0.46, 0.50, 0.50, 0.032))
                            .max(ramp_corridor(u, v, 0.57, 0.54, 0.50, 0.50, 0.032));
                        (
                            h,
                            fbm(wu * 3.0 + 5.1, wv * 3.0 + 9.4, seed.wrapping_add(9001)),
                            r,
                        )
                    }
                    MapPreset::CustomSeed => {
                        let m_rand =
                            fbm(wu * 3.0 + 5.1, wv * 3.0 + 9.4, seed.wrapping_add(9001));
                        match cfg.custom_archetype {
                            CustomMapArchetype::Continents => {
                                // Organic multi-continent noise driven heavily by seed
                                let c1 = fbm(wu * 2.1 + 7.3, wv * 2.1 + 3.9, seed.wrapping_add(303));
                                let ridge = (1.0 - (n1 * 2.0 - 1.0).abs()) * 0.28 * h_scale;
                                let h = 0.36 + (c1 - 0.42) * 0.65 + (n2 - 0.5) * 0.14
                                    + ridge
                                    + ring_boost * 1.15;
                                let r = (n2 > 0.62) as u8 as f32 * 0.6;
                                (h, m_rand, r)
                            }
                            CustomMapArchetype::Archipelago => {
                                // Scattered islands + open naval lanes + perimeter spawn islands
                                let isl = fbm(wu * 5.2 + 13.0, wv * 5.2 + 8.0, seed.wrapping_add(404));
                                let h = 0.18 + (isl - 0.36) * 0.72 + (n2 - 0.5) * 0.12
                                    + ring_boost * 1.85;
                                let r = (n2 > 0.60) as u8 as f32 * 0.5;
                                (h, (m_rand + 0.15).min(1.0), r)
                            }
                            CustomMapArchetype::RiverValley => {
                                // Crossing sinusoidal rivers carving through fertile valleys
                                let r1 = (wu - 0.5 + (wv * 4.2 + (seed % 7) as f32).sin() * 0.12).abs();
                                let r2 = (wv - 0.5 + (wu * 3.8 + (seed % 5) as f32).cos() * 0.11).abs();
                                let river = (0.065 - r1).max(0.0) * 4.2 + (0.055 - r2).max(0.0) * 3.8;
                                let ford1 = smooth_bump((u - 0.5).hypot(v - 0.25), 0.055) * 0.36;
                                let ford2 = smooth_bump((u - 0.5).hypot(v - 0.75), 0.055) * 0.36;
                                let ford3 = smooth_bump((u - 0.25).hypot(v - 0.5), 0.055) * 0.36;
                                let ford4 = smooth_bump((u - 0.75).hypot(v - 0.5), 0.055) * 0.36;
                                let hills = (n1 - 0.52).max(0.0) * 0.58 * h_scale;
                                let h = 0.53 + (n2 - 0.5) * 0.10 - river + ford1 + ford2 + ford3 + ford4 + hills;
                                let r = (n2 > 0.56) as u8 as f32 * 0.65;
                                (h, m_rand, r)
                            }
                            CustomMapArchetype::HighlandPlateau => {
                                // Dramatic high plateaus with carved passes
                                let plat = fbm(wu * 3.1 + 2.2, wv * 3.1 + 19.8, seed.wrapping_add(505));
                                let canyon = (0.08 - ((wu - wv).abs())).max(0.0) * 2.2;
                                let h = 0.48 + (plat - 0.42) * 0.68 * h_scale.max(0.5)
                                    + (n2 - 0.5) * 0.10
                                    - canyon
                                    + ring_boost * 0.6;
                                let r = ramp_corridor(u, v, 0.20, 0.50, 0.80, 0.50, 0.05)
                                    .max(ramp_corridor(u, v, 0.50, 0.20, 0.50, 0.80, 0.05));
                                (h, m_rand, r)
                            }
                            CustomMapArchetype::PangeaLand => {
                                // Pure sprawling landmass for massive tank/mech warfare
                                let hills = (n1 - 0.55).max(0.0) * 0.55 * h_scale;
                                let lakes = (0.10 - n1).max(0.0) * 1.4;
                                let h = 0.52 + (n1 - 0.5) * 0.22 + (n2 - 0.5) * 0.08 + hills - lakes;
                                let r = (n2 > 0.52) as u8 as f32 * 0.7;
                                (h, m_rand, r)
                            }
                            CustomMapArchetype::RingAtoll => {
                                // Circular ocean lagoon with central stronghold island and outer land ring
                                let dist = (wu - 0.5).hypot(wv - 0.5);
                                let lagoon = (0.12 - (dist - 0.23).abs()).max(0.0) * 3.4;
                                let center = smooth_bump(dist, 0.13) * 0.62;
                                let outer = smooth_bump((dist - 0.40).abs(), 0.12) * 0.42;
                                let h = 0.42 + (n1 - 0.5) * 0.22 - lagoon + center + outer
                                    + (n2 - 0.5) * 0.14 * h_scale;
                                let r = ramp_corridor(u, v, 0.5, 0.08, 0.5, 0.92, 0.04)
                                    .max(ramp_corridor(u, v, 0.08, 0.5, 0.92, 0.5, 0.04));
                                (h, m_rand, r)
                            }
                        }
                    }
                    MapPreset::TwinShores => {
                        // Official Map: Classic Symmetric Opposite Shores with 2 land-bridge crossings & deep naval channel
                        let channel = (0.16 - (u - 0.5).abs()).max(0.0) * 2.8;
                        let bridge_n = smooth_bump((v - 0.28).abs(), 0.055) * 0.42;
                        let bridge_s = smooth_bump((v - 0.72).abs(), 0.055) * 0.42;
                        let bluff_l = smooth_bump((u - 0.24).hypot((v - 0.5) * 0.8), 0.14)
                            * 0.34
                            * h_scale;
                        let bluff_r = smooth_bump((u - 0.76).hypot((v - 0.5) * 0.8), 0.14)
                            * 0.34
                            * h_scale;
                        let h = 0.54 + (n1 - 0.5) * 0.18 - channel
                            + bridge_n
                            + bridge_s
                            + bluff_l
                            + bluff_r;
                        let r = ramp_corridor(u, v, 0.16, 0.50, 0.32, 0.50, 0.045)
                            .max(ramp_corridor(u, v, 0.68, 0.50, 0.84, 0.50, 0.045));
                        (h, 0.55, r)
                    }
                    MapPreset::UrbanCitadel => {
                        // Official Map: Symmetrical Steel Metropolis — grid avenues, central fortress plateau, canal moat
                        let ave_x = ((u * 6.0).fract() - 0.5).abs();
                        let ave_y = ((v * 6.0).fract() - 0.5).abs();
                        let is_road = ave_x < 0.12 || ave_y < 0.12;
                        let moat_r = (u - 0.5).hypot(v - 0.5);
                        let moat = (0.045 - (moat_r - 0.23).abs()).max(0.0) * 7.5;
                        let citadel = smooth_bump(moat_r, 0.17) * 0.35 * h_scale.max(0.6);
                        let h_base = if is_road { 0.52 } else { 0.56 };
                        let h = h_base + (n2 - 0.5) * 0.06 - moat + citadel;
                        let r = ramp_corridor(u, v, 0.50, 0.25, 0.50, 0.75, 0.045)
                            .max(ramp_corridor(u, v, 0.25, 0.50, 0.75, 0.50, 0.045));
                        (h, if is_road { 0.30 } else { 0.40 }, r)
                    }
                    MapPreset::HighlandValleys => {
                        let river = (0.065 - ((wu + wv) - 1.0).abs()).max(0.0) * 3.2;
                        let p1 = smooth_bump((wu - 0.36).hypot(wv - 0.36), 0.16) * 0.38 * h_scale;
                        let p2 = smooth_bump((wu - 0.64).hypot(wv - 0.64), 0.16) * 0.38 * h_scale;
                        let h = 0.54 + (n1 - 0.5) * 0.24 - river + ring_boost * 0.5 + p1 + p2;
                        let r = ramp_corridor(u, v, 0.24, 0.28, 0.36, 0.36, 0.045)
                            .max(ramp_corridor(u, v, 0.76, 0.72, 0.64, 0.64, 0.045))
                            .max(ramp_corridor(u, v, 0.46, 0.46, 0.54, 0.54, 0.05));
                        (
                            h,
                            fbm(wu * 2.5 + 3.0, wv * 2.5 + 7.0, seed.wrapping_add(555)),
                            r,
                        )
                    }
                    MapPreset::OceanicIslands => {
                        let mid_isl = smooth_bump((wu - 0.50).hypot(wv - 0.50), 0.15) * 0.58;
                        let h = 0.22 + (n1 - 0.5) * 0.22 + ring_boost * 2.2 + mid_isl;
                        let r = ramp_corridor(u, v, 0.44, 0.44, 0.50, 0.50, 0.04);
                        (h, 0.60, r)
                    }
                    MapPreset::FrozenFrontier => {
                        let channel = (0.14 - ((wu - 0.5).abs() * 1.4)).max(0.0) * 2.2;
                        let bridge = smooth_bump((v - 0.5).abs(), 0.11) * 0.38;
                        let ridge_n =
                            smooth_bump((wu - 0.5).hypot(wv - 0.22), 0.15) * 0.40 * h_scale;
                        let ridge_s =
                            smooth_bump((wu - 0.5).hypot(wv - 0.78), 0.15) * 0.40 * h_scale;
                        let h = 0.52 + (n1 - 0.5) * 0.22 - channel
                            + bridge
                            + ring_boost * 0.5
                            + ridge_n
                            + ridge_s;
                        let r = ramp_corridor(u, v, 0.36, 0.22, 0.64, 0.22, 0.04)
                            .max(ramp_corridor(u, v, 0.36, 0.78, 0.64, 0.78, 0.04));
                        (h, 0.78, r)
                    }
                };

                h -= w_bias;
                if preset == MapPreset::FrozenFrontier {
                    m = 0.80;
                }

                let idx = y * width + x;
                elevation[idx] = h.clamp(0.0, 1.0);
                moisture[idx] = m.clamp(0.0, 1.0);
                ramp_mask[idx] = ramp;
            }
        }

        for y in 0..height {
            for x in 0..width {
                let idx = y * width + x;
                let h = elevation[idx];
                let m = moisture[idx];
                let r = ramp_mask[idx];
                let v = y as f32 / hf;

                let tile = if h < 0.27 {
                    TerrainType::DeepWater
                } else if h < 0.36 {
                    TerrainType::ShallowWater
                } else if h < 0.415 {
                    TerrainType::Sand
                } else if h >= 0.702 {
                    if preset == MapPreset::FrozenFrontier || v < 0.38 {
                        TerrainType::HighlandSnow
                    } else {
                        TerrainType::HighlandGrass
                    }
                } else if h >= 0.640 {
                    if r > 0.35 {
                        TerrainType::Ramp
                    } else {
                        TerrainType::Cliff
                    }
                } else if preset == MapPreset::FrozenFrontier || (v < 0.32 && m > 0.42) {
                    TerrainType::Snow
                } else if v > 0.68 && m < 0.52 {
                    TerrainType::Sand
                } else if m < 0.42 {
                    TerrainType::Dirt
                } else {
                    TerrainType::Grass
                };

                tiles[idx] = tile;
            }
        }

        // Resolve spawn points (official hand-crafted spawns OR user custom spawns)
        let norm_spawns = if cfg.use_custom_spawns {
            cfg.custom_spawns
        } else {
            preset.official_spawns()
        };
        let mut spawn_points = [Vec2::ZERO; MAX_FACTIONS];
        let base_tile = if preset == MapPreset::FrozenFrontier {
            TerrainType::Snow
        } else {
            TerrainType::Grass
        };
        for (i, &[su, sv]) in norm_spawns.iter().enumerate() {
            let cu = su.clamp(0.08, 0.92);
            let cv = sv.clamp(0.08, 0.92);
            let stx = ((cu * wf) as usize).clamp(6, width.saturating_sub(7));
            let sty = ((cv * hf) as usize).clamp(6, height.saturating_sub(7));
            // Snap spawn point cleanly to tile center & flatten a guaranteed open 6-tile base plateau
            spawn_points[i] = Vec2::new(
                stx as f32 * TILE_SIZE + TILE_SIZE * 0.5,
                sty as f32 * TILE_SIZE + TILE_SIZE * 0.5,
            );
            for dy in -6i32..=6 {
                for dx in -6i32..=6 {
                    let dist = (dx as f32).hypot(dy as f32);
                    if dist > 6.5 {
                        continue;
                    }
                    let nx = (stx as i32 + dx).clamp(0, width as i32 - 1) as usize;
                    let ny = (sty as i32 + dy).clamp(0, height as i32 - 1) as usize;
                    let idx = ny * width + nx;
                    if dist <= 4.8 {
                        elevation[idx] = 0.52;
                        tiles[idx] = base_tile;
                    } else if matches!(tiles[idx], TerrainType::Cliff) {
                        elevation[idx] = 0.56;
                        tiles[idx] = TerrainType::Ramp;
                    }
                }
            }
            // Carve a guaranteed passable ramp corridor toward map center if blocked by cliffs
            let dir_x = width as f32 * 0.5 - stx as f32;
            let dir_y = height as f32 * 0.5 - sty as f32;
            let len = dir_x.hypot(dir_y).max(1.0);
            for step in 5..=14 {
                let cx = (stx as f32 + dir_x / len * step as f32).round() as i32;
                let cy = (sty as f32 + dir_y / len * step as f32).round() as i32;
                for oy in -1i32..=1 {
                    for ox in -1i32..=1 {
                        let nx = (cx + ox).clamp(0, width as i32 - 1) as usize;
                        let ny = (cy + oy).clamp(0, height as i32 - 1) as usize;
                        let idx = ny * width + nx;
                        if tiles[idx] == TerrainType::Cliff {
                            elevation[idx] = 0.56;
                            tiles[idx] = TerrainType::Ramp;
                        }
                    }
                }
            }
        }

        let mut map = Self {
            width,
            height,
            preset,
            tiles,
            elevation,
            moisture,
            ramp_mask,
            spawn_points,
            resource_nodes: Vec::new(),
        };

        // Populate strategic resource veins (custom map-author veins OR balanced symmetric official veins!)
        let ww = map.world_width();
        let wh = map.world_height();
        let min_sep_sq = 112.0 * 112.0;
        let try_add_vein = |nodes: &mut Vec<Vec2>, map: &mut Self, raw: Vec2, force_clear: bool| {
            let p = Self::snap_resource_node(Vec2::new(
                raw.x.clamp(TILE_SIZE * 4.0, ww - TILE_SIZE * 4.0),
                raw.y.clamp(TILE_SIZE * 4.0, wh - TILE_SIZE * 4.0),
            ));
            if nodes.iter().any(|n| n.distance_squared(p) < min_sep_sq) {
                return;
            }
            if map.spawn_points.iter().any(|sp| sp.distance_squared(p) < 86.0 * 86.0) {
                return;
            }
            let (tx, ty) = map.world_to_tile(p);
            if force_clear {
                // Ensure the 2x2 mineral pit sits cleanly on dry buildable land
                let dry_tile = if preset == MapPreset::FrozenFrontier {
                    TerrainType::Snow
                } else {
                    TerrainType::Grass
                };
                for oy in -2i32..=2 {
                    for ox in -2i32..=2 {
                        let nx = (tx as i32 + ox).clamp(1, width as i32 - 2) as usize;
                        let ny = (ty as i32 + oy).clamp(1, height as i32 - 2) as usize;
                        let tidx = ny * width + nx;
                        if !map.tiles[tidx].is_passable(MovementDomain::Building) {
                            map.tiles[tidx] = dry_tile;
                            map.elevation[tidx] = 0.50;
                        }
                    }
                }
                nodes.push(p);
            } else {
                // Check all 4 tiles of the 2x2 footprint are buildable land
                let mut ok = true;
                for oy in -1i32..=0 {
                    for ox in -1i32..=0 {
                        let nx = (tx as i32 + ox).clamp(0, width as i32 - 1) as usize;
                        let ny = (ty as i32 + oy).clamp(0, height as i32 - 1) as usize;
                        if !map.tiles[ny * width + nx].is_passable(MovementDomain::Building) {
                            ok = false;
                        }
                    }
                }
                if ok {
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
            // 1) Guaranteed 2 starter mineral veins near every spawn point (fair symmetric openings!)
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
            // 2) Official curated & symmetric mid-map expansion + contested center veins!
            let strategic_norm: &[[f32; 2]] = match preset {
                MapPreset::ArchipelagoStrait => &[
                    [0.50, 0.50],
                    [0.42, 0.17],
                    [0.58, 0.83],
                    [0.24, 0.34],
                    [0.76, 0.66],
                    [0.34, 0.24],
                    [0.66, 0.76],
                    [0.18, 0.66],
                    [0.82, 0.34],
                ],
                MapPreset::TwinShores => &[
                    [0.32, 0.32],
                    [0.68, 0.68],
                    [0.32, 0.68],
                    [0.68, 0.32],
                    [0.28, 0.50],
                    [0.72, 0.50],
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
                    [0.50, 0.26],
                    [0.50, 0.74],
                    [0.26, 0.50],
                    [0.74, 0.50],
                ],
                MapPreset::HighlandValleys => &[
                    [0.50, 0.50],
                    [0.32, 0.32],
                    [0.68, 0.68],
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
                    [0.34, 0.32],
                    [0.66, 0.68],
                    [0.34, 0.68],
                    [0.66, 0.32],
                    [0.50, 0.24],
                    [0.50, 0.76],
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

    /// Snaps a world coordinate to the exact 32px grid intersection used by 2x2 Resource Extractors.
    #[inline]
    pub fn snap_resource_node(pos: Vec2) -> Vec2 {
        Vec2::new(
            (pos.x / TILE_SIZE).round() * TILE_SIZE,
            (pos.y / TILE_SIZE).round() * TILE_SIZE,
        )
    }

    /// Finds the nearest strategic resource vein within `max_dist` world units.
    pub fn find_nearest_resource_node(&self, pos: Vec2, max_dist: f32) -> Option<Vec2> {
        let max_d2 = max_dist * max_dist;
        let mut best: Option<(Vec2, f32)> = None;
        for &n in &self.resource_nodes {
            let d2 = n.distance_squared(pos);
            if d2 <= max_d2 && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((n, d2));
            }
        }
        best.map(|(p, _)| p)
    }

    #[inline]
    pub fn world_width(&self) -> f32 {
        self.width as f32 * TILE_SIZE
    }

    #[inline]
    pub fn world_height(&self) -> f32 {
        self.height as f32 * TILE_SIZE
    }

    #[inline]
    pub fn world_to_tile(&self, pos: Vec2) -> (usize, usize) {
        let tx = (pos.x / TILE_SIZE).floor().clamp(0.0, (self.width - 1) as f32) as usize;
        let ty = (pos.y / TILE_SIZE).floor().clamp(0.0, (self.height - 1) as f32) as usize;
        (tx, ty)
    }

    #[inline]
    pub fn tile_to_world_center(&self, tx: usize, ty: usize) -> Vec2 {
        Vec2::new((tx as f32 + 0.5) * TILE_SIZE, (ty as f32 + 0.5) * TILE_SIZE)
    }

    #[inline]
    pub fn terrain_at_tile(&self, tx: usize, ty: usize) -> TerrainType {
        self.tiles[ty * self.width + tx]
    }

    #[inline]
    pub fn terrain_at_world(&self, pos: Vec2) -> TerrainType {
        let (tx, ty) = self.world_to_tile(pos);
        self.terrain_at_tile(tx, ty)
    }

    #[inline]
    pub fn elevation_at_world(&self, pos: Vec2) -> f32 {
        let (tx, ty) = self.world_to_tile(pos);
        self.elevation[ty * self.width + tx]
    }

    #[inline]
    pub fn is_passable_world(&self, pos: Vec2, domain: MovementDomain) -> bool {
        self.terrain_at_world(pos).is_passable(domain)
    }

    pub fn find_nearest_passable(&self, origin: Vec2, domain: MovementDomain) -> Vec2 {
        if self.is_passable_world(origin, domain) {
            return origin;
        }
        let (ox, oy) = self.world_to_tile(origin);
        for r in 1..=28i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let nx = ox as i32 + dx;
                    let ny = oy as i32 + dy;
                    if nx >= 0
                        && ny >= 0
                        && (nx as usize) < self.width
                        && (ny as usize) < self.height
                    {
                        let t = self.terrain_at_tile(nx as usize, ny as usize);
                        if t.is_passable(domain) {
                            return self.tile_to_world_center(nx as usize, ny as usize);
                        }
                    }
                }
            }
        }
        origin
    }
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
