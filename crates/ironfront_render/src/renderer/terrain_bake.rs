use ironfront_core::{MapPreset, TerrainType};
use ironfront_sim::GameMap;

/// Baked dual-texture GPU payload for smooth 4px-contoured 2.5D pixel-art terrain rendering.
/// Both textures use `FilterMode::Linear` so coastlines, beaches, biomes, plateaus, and ramps
/// curve organically at crisp 4px pixel-art resolution with ZERO 32x32 blocky Lego stairs!
pub(super) struct BakedTerrainTextures {
    pub width: u32,
    pub height: u32,
    /// Texture A (`terrain_meta_tex`, Linear):
    /// - R: smooth Tier-2+ highland plateau field (`h2`: 0=lowland, 0.55=cliff rim, 1=plateau)
    /// - G: smooth Tier-3 peak summit field (`h3`: 0=tier<=2, 0.55=peak cliff rim, 1=summit)
    /// - B: smooth Ramp corridor mask (`ramp_w`: 1=ramp, 0=non-ramp)
    /// - A: smooth Water/Beach/Land coastline field (`shore_h`: 0.08=deep sea, 0.34=shallow, 0.50=waterline, 0.64=beach, 0.92=inland)
    pub meta_rgba: Vec<u8>,
    /// Texture B (`terrain_smooth_tex`, Linear):
    /// - R: smooth Snow biome weight (`1.0` on Snow / HighlandSnow)
    /// - G: smooth Dirt / Earth biome weight (`1.0` on Dirt)
    /// - B: smooth macro moisture / meadow richness (`0..1`)
    /// - A: Urban concrete / avenue mask (`1.0` on UrbanCitadel roads, `0.45` plazas, `0.0` natural)
    pub smooth_rgba: Vec<u8>,
}

pub(super) fn bake_terrain_textures(map: &GameMap) -> BakedTerrainTextures {
    let w = map.width;
    let h = map.height;
    let total = w * h;
    let is_urban = map.preset == MapPreset::UrbanCitadel;

    let mut raw_h2 = vec![0.0f32; total];
    let mut raw_h3 = vec![0.0f32; total];
    let mut raw_ramp = vec![0.0f32; total];
    let mut raw_shore = vec![0.0f32; total];

    let mut raw_snow = vec![0.0f32; total];
    let mut raw_dirt = vec![0.0f32; total];
    let mut raw_moist = vec![0.0f32; total];
    let mut raw_urban = vec![0.0f32; total];

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let tile = map.terrain_at_tile(x, y);
            let tr = map.tier_at_tile(x, y);

            // Plateau height masks (1.0 on flat highland interior, 0.48 on Cliff/Ramp rim, 0.0 below)
            raw_h2[idx] = if tr >= 3 {
                1.0
            } else if tr == 2 {
                if tile.is_highland() {
                    1.0
                } else {
                    0.46
                }
            } else {
                0.0
            };

            raw_h3[idx] = if tr >= 3 {
                if tile.is_highland() {
                    1.0
                } else {
                    0.46
                }
            } else {
                0.0
            };

            raw_ramp[idx] = if tile == TerrainType::Ramp { 1.0 } else { 0.0 };

            // Water / Beach / Inland continuous coastline field
            raw_shore[idx] = match tile {
                TerrainType::DeepWater => 0.12,
                TerrainType::ShallowWater => 0.36,
                TerrainType::Sand => 0.62,
                _ => 0.94,
            };

            // Biome weights 100% synchronized with authoritative `map.tiles`!
            raw_snow[idx] = match tile {
                TerrainType::Snow | TerrainType::HighlandSnow => 1.0,
                TerrainType::Cliff | TerrainType::Ramp if map.preset == MapPreset::FrozenFrontier => {
                    1.0
                }
                TerrainType::Cliff | TerrainType::Ramp => {
                    // Inherit snow cap smoothly if any adjacent highland tile is snowy
                    let mut snowy = 0.0f32;
                    for (dx, dy) in [(0i32, -1), (0, 1), (-1, 0), (1, 0)] {
                        let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                        if matches!(
                            map.terrain_at_tile(nx, ny),
                            TerrainType::Snow | TerrainType::HighlandSnow
                        ) {
                            snowy = 1.0;
                            break;
                        }
                    }
                    snowy
                }
                _ => 0.0,
            };

            raw_dirt[idx] = if tile == TerrainType::Dirt { 1.0 } else { 0.0 };
            raw_moist[idx] = map.moisture[idx].clamp(0.0, 1.0);
            raw_urban[idx] = if is_urban {
                match tile {
                    TerrainType::Dirt => 1.0,
                    TerrainType::Grass | TerrainType::HighlandGrass => 0.42,
                    _ => 0.0,
                }
            } else {
                0.0
            };
        }
    }

    // Light Gaussian-like 3x3 smoothing so coastlines, beaches, snowlines, and mesa curves flow organically!
    let sm_h2 = blur_3x3(&raw_h2, w, h, 0.55);
    let sm_h3 = blur_3x3(&raw_h3, w, h, 0.55);
    let sm_ramp = blur_3x3(&raw_ramp, w, h, 0.65);
    let sm_shore = blur_3x3(&blur_3x3(&raw_shore, w, h, 0.45), w, h, 0.50);
    let sm_snow = blur_3x3(&raw_snow, w, h, 0.45);
    let sm_dirt = blur_3x3(&raw_dirt, w, h, 0.50);
    let sm_moist = blur_3x3(&raw_moist, w, h, 0.35);
    let sm_urban = blur_3x3(&raw_urban, w, h, 0.65);

    let mut meta_rgba = vec![0u8; total * 4];
    let mut smooth_rgba = vec![0u8; total * 4];

    for i in 0..total {
        meta_rgba[i * 4] = (sm_h2[i].clamp(0.0, 1.0) * 255.0) as u8;
        meta_rgba[i * 4 + 1] = (sm_h3[i].clamp(0.0, 1.0) * 255.0) as u8;
        meta_rgba[i * 4 + 2] = (sm_ramp[i].clamp(0.0, 1.0) * 255.0) as u8;
        meta_rgba[i * 4 + 3] = (sm_shore[i].clamp(0.0, 1.0) * 255.0) as u8;

        smooth_rgba[i * 4] = (sm_snow[i].clamp(0.0, 1.0) * 255.0) as u8;
        smooth_rgba[i * 4 + 1] = (sm_dirt[i].clamp(0.0, 1.0) * 255.0) as u8;
        smooth_rgba[i * 4 + 2] = (sm_moist[i].clamp(0.0, 1.0) * 255.0) as u8;
        smooth_rgba[i * 4 + 3] = (sm_urban[i].clamp(0.0, 1.0) * 255.0) as u8;
    }

    BakedTerrainTextures {
        width: w as u32,
        height: h as u32,
        meta_rgba,
        smooth_rgba,
    }
}

fn blur_3x3(src: &[f32], w: usize, h: usize, center_weight: f32) -> Vec<f32> {
    let mut dst = vec![0.0f32; src.len()];
    let side_w = (1.0 - center_weight) / 8.0;
    for y in 0..h {
        for x in 0..w {
            let mut acc = src[y * w + x] * center_weight;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    acc += src[ny * w + nx] * side_w;
                }
            }
            dst[y * w + x] = acc;
        }
    }
    dst
}
