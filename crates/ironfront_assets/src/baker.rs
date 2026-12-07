use std::fs;
use std::path::{Path, PathBuf};

use image::{ImageBuffer, Rgba};
use rustc_hash::FxHashMap;

use crate::canvas::*;

/// Default built-in procedural sprite resolution (128x128 gritty realistic military detail!).
/// External modder PNGs in `assets/sprites/custom/` can be ANY resolution (64, 256, 512...)!
pub const DEFAULT_SPRITE_PX: usize = 128;

#[derive(Debug, Clone, Copy)]
pub struct SpriteUv {
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

struct RawSprite {
    key: String,
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

pub struct SpriteAtlas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub lookup: FxHashMap<String, SpriteUv>,
}

impl SpriteAtlas {
    /// Dynamically packs all sprites (arbitrary resolution!) into a power-of-two GPU texture atlas.
    /// Any PNG placed in `assets/sprites/custom/<sprite_key>.png` overrides the built-in sprite
    /// at its full native resolution without downscaling!
    pub fn build_or_load(assets_dir: &Path) -> Result<Self, String> {
        Self::build_or_load_with_mods(assets_dir, &[])
    }

    /// Layered multi-mod atlas builder: loads base sprites + `assets/sprites/custom/` + every enabled mod's
    /// `sprites/` & `sprites/custom/` directories in load order (later mods cleanly override earlier sprites!).
    pub fn build_or_load_with_mods(assets_dir: &Path, mod_roots: &[PathBuf]) -> Result<Self, String> {
        let sprites_dir = assets_dir.join("sprites");
        let custom_dir = sprites_dir.join("custom");
        fs::create_dir_all(&custom_dir).map_err(|e| format!("Failed creating sprites dir: {e}"))?;

        let specs: Vec<(&str, fn(&mut PixelCanvas))> = vec![
            // Builders
            ("combat_engineer", draw_combat_engineer),
            ("engineer_crane", draw_engineer_crane),
            ("naval_engineer", draw_naval_engineer),
            // Land (+ 2nd animation frames for walking & rolling treads!)
            ("shock_trooper", draw_shock_trooper_f0),
            ("shock_trooper_m", draw_shock_trooper_f1),
            ("scout_buggy", draw_scout_buggy),
            ("main_battle_tank", draw_main_battle_tank_f0),
            ("main_battle_tank_m", draw_main_battle_tank_f1),
            ("rocket_artillery", draw_rocket_artillery_f0),
            ("rocket_artillery_m", draw_rocket_artillery_f1),
            ("aegis_mech", draw_aegis_mech),
            // Sea
            ("patrol_gunboat", draw_patrol_gunboat),
            ("missile_destroyer", draw_missile_destroyer),
            ("heavy_battleship", draw_heavy_battleship),
            ("attack_submarine", draw_attack_submarine),
            ("aegis_cruiser", draw_aegis_cruiser),
            // Air
            ("interceptor", draw_interceptor),
            ("assault_gunship", draw_assault_gunship),
            ("heavy_bomber", draw_heavy_bomber),
            ("shield_frigate", draw_shield_frigate),
            ("flying_fortress", draw_flying_fortress),
            // Buildings & Turret Bases
            ("command_center", draw_command_center),
            ("resource_extractor", draw_resource_extractor),
            ("land_factory", draw_land_factory),
            ("naval_shipyard", draw_naval_shipyard),
            ("airfield", draw_airfield),
            ("turret_base", draw_turret_base),
            ("turret_pd_base", draw_turret_pd_base),
            ("turret_heavy_base", draw_turret_heavy_base),
            ("shield_generator", draw_shield_generator),
            // Rotating Turrets & Rotors
            ("turret_mg", draw_turret_mg),
            ("turret_tank", draw_turret_tank),
            ("turret_mlrs", draw_turret_mlrs),
            ("turret_mech", draw_turret_mech),
            ("turret_battleship", draw_turret_battleship),
            ("turret_railgun", draw_turret_railgun),
            ("turret_pd_emitter", draw_turret_pd_emitter),
            ("rotor_blades", draw_rotor_blades),
        ];

        // 1. Collect built-in sprites (or custom PNG overrides of ANY resolution!)
        let mut raw_sprites: Vec<RawSprite> = Vec::with_capacity(specs.len() + 16);
        let mut seen = FxHashMap::default();

        for (i, (key, draw_fn)) in specs.iter().enumerate() {
            seen.insert((*key).to_string(), true);
            let custom_path = custom_dir.join(format!("{key}.png"));
            if custom_path.exists() {
                if let Ok(img) = image::open(&custom_path) {
                    let rgba_img = img.to_rgba8();
                    let (w, h) = rgba_img.dimensions();
                    log::info!("Loaded custom high-res sprite '{key}' ({w}x{h})");
                    raw_sprites.push(RawSprite {
                        key: (*key).to_string(),
                        width: w as usize,
                        height: h as usize,
                        rgba: rgba_img.into_raw(),
                    });
                    continue;
                }
            }

            let mut canvas = PixelCanvas::new(DEFAULT_SPRITE_PX);
            draw_fn(&mut canvas);
            canvas.apply_weathering((i as u32 + 1) * 7919);
            canvas.apply_outline();
            let mut rgba = Vec::with_capacity(canvas.pixels.len() * 4);
            for p in &canvas.pixels {
                rgba.extend_from_slice(p);
            }
            raw_sprites.push(RawSprite {
                key: (*key).to_string(),
                width: canvas.width,
                height: canvas.height,
                rgba,
            });
        }

        // 1b. Built-in pixel-art ordnance, multi-frame explosions, impacts, craters & resource vein
        //     (also overridable by any modder PNG in `assets/sprites/custom/<key>.png`!)
        for (key, w, h, rgba) in crate::vfx_sprites::generate_vfx_sprites() {
            seen.insert(key.to_string(), true);
            let custom_path = custom_dir.join(format!("{key}.png"));
            if custom_path.exists() {
                if let Ok(img) = image::open(&custom_path) {
                    let rgba_img = img.to_rgba8();
                    let (cw, ch) = rgba_img.dimensions();
                    raw_sprites.push(RawSprite {
                        key: key.to_string(),
                        width: cw as usize,
                        height: ch as usize,
                        rgba: rgba_img.into_raw(),
                    });
                    continue;
                }
            }
            raw_sprites.push(RawSprite {
                key: key.to_string(),
                width: w,
                height: h,
                rgba,
            });
        }

        // Also ingest any extra PNGs in `assets/sprites/custom/*.png` and enabled mod `sprites/` folders (last wins!)
        let mut sprite_dirs: Vec<PathBuf> = vec![custom_dir.clone()];
        for mroot in mod_roots {
            let ms = mroot.join("sprites");
            if ms.exists() {
                sprite_dirs.push(ms.clone());
                let mc = ms.join("custom");
                if mc.exists() {
                    sprite_dirs.push(mc);
                }
            }
        }
        for (dir_idx, sdir) in sprite_dirs.iter().enumerate() {
            let is_mod_layer = dir_idx > 0;
            if let Ok(entries) = fs::read_dir(sdir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|s| s.to_str()) == Some("png") {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            if is_mod_layer || !seen.contains_key(stem) {
                                if let Ok(img) = image::open(&path) {
                                    let rgba_img = img.to_rgba8();
                                    let (w, h) = rgba_img.dimensions();
                                    let raw = RawSprite {
                                        key: stem.to_string(),
                                        width: w as usize,
                                        height: h as usize,
                                        rgba: rgba_img.into_raw(),
                                    };
                                    if let Some(existing) =
                                        raw_sprites.iter_mut().find(|s| s.key == stem)
                                    {
                                        *existing = raw;
                                    } else {
                                        seen.insert(stem.to_string(), true);
                                        raw_sprites.push(raw);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Dynamic Shelf Packer (handles arbitrary mixed resolutions!)
        raw_sprites.sort_by(|a, b| b.height.cmp(&a.height).then(b.width.cmp(&a.width)));
        let atlas_w: usize = 4096;
        let pad: usize = 2;
        let mut cursor_x = pad;
        let mut cursor_y = pad;
        let mut row_h = 0usize;
        let mut placements: Vec<(usize, usize)> = Vec::with_capacity(raw_sprites.len());

        for s in &raw_sprites {
            if cursor_x + s.width + pad > atlas_w {
                cursor_x = pad;
                cursor_y += row_h + pad;
                row_h = 0;
            }
            placements.push((cursor_x, cursor_y));
            cursor_x += s.width + pad;
            row_h = row_h.max(s.height);
        }
        let atlas_h = (cursor_y + row_h + pad).next_power_of_two().max(512);

        let mut atlas_buf = vec![0u8; atlas_w * atlas_h * 4];
        let mut lookup = FxHashMap::default();
        let inv_w = 1.0 / atlas_w as f32;
        let inv_h = 1.0 / atlas_h as f32;

        for (s, (ox, oy)) in raw_sprites.iter().zip(placements.iter()) {
            for y in 0..s.height {
                let src_row = y * s.width * 4;
                let dst_row = ((oy + y) * atlas_w + ox) * 4;
                atlas_buf[dst_row..dst_row + s.width * 4]
                    .copy_from_slice(&s.rgba[src_row..src_row + s.width * 4]);
            }
            lookup.insert(
                s.key.clone(),
                SpriteUv {
                    uv_min: [(*ox as f32 + 0.25) * inv_w, (*oy as f32 + 0.25) * inv_h],
                    uv_max: [
                        ((*ox + s.width) as f32 - 0.25) * inv_w,
                        ((*oy + s.height) as f32 - 0.25) * inv_h,
                    ],
                },
            );
        }

        // Persist atlas preview PNG
        let atlas_path = sprites_dir.join("unit_atlas.png");
        if let Some(img) =
            ImageBuffer::<Rgba<u8>, _>::from_raw(atlas_w as u32, atlas_h as u32, atlas_buf.clone())
        {
            let _ = img.save(&atlas_path);
        }

        log::info!(
            "Packed {} arbitrary-res sprites into {}x{} GPU atlas.",
            raw_sprites.len(),
            atlas_w,
            atlas_h
        );

        Ok(Self {
            width: atlas_w as u32,
            height: atlas_h as u32,
            rgba: atlas_buf,
            lookup,
        })
    }

    pub fn uv(&self, key: &str) -> SpriteUv {
        self.lookup.get(key).copied().unwrap_or(SpriteUv {
            uv_min: [0.0, 0.0],
            uv_max: [0.0625, 0.0625],
        })
    }
}

// ============================================================================
// 128x128 Gritty Realistic Military Pixel Art (all facing +X / Right)
// ============================================================================

fn draw_shock_trooper_base(c: &mut PixelCanvas, stride: i32) {
    // Combat boots (alternating stride!)
    c.rect(54 + stride, 44, 16, 10, TREAD_DARK);
    c.rect(54 - stride, 74, 16, 10, TREAD_DARK);
    // Tactical torso & backpack
    c.armor_plate(34, 46, 20, 36, OLIVE_DARK, OLIVE_MID, SHADOW_DEEP, false);
    c.armor_plate(48, 40, 26, 48, OLIVE_MID, OLIVE_LIGHT, OLIVE_DARK, false);
    // Team shoulder pads
    c.rect_sym_y(52, 34, 18, 12, TEAM_MID);
    c.rect_sym_y(54, 36, 12, 4, TEAM_BRIGHT);
    // Ballistic helmet & tactical visor
    c.shaded_circle(64, 64, 15, OLIVE_LIGHT, ARMOR_SPEC, OLIVE_DARK);
    c.rect(71, 56, 8, 16, GLASS_DARK);
    c.rect(73, 58, 4, 8, GLASS_CYAN);
    // Assault rifle held on right side (matches muzzle_points = [[9.5, 3.2]])
    c.rect(68, 76, 40, 7, GUNMETAL);
    c.rect(74, 77, 26, 3, BARREL_STEEL);
    c.rect(104, 78, 10, 3, ARMOR_LIGHT);
}

fn draw_shock_trooper_f0(c: &mut PixelCanvas) {
    draw_shock_trooper_base(c, 6);
}
fn draw_shock_trooper_f1(c: &mut PixelCanvas) {
    draw_shock_trooper_base(c, -6);
}

fn draw_combat_engineer(c: &mut PixelCanvas) {
    for wx in [22, 52, 82] {
        c.rect_sym_y(wx, 20, 20, 12, TREAD_DARK);
        c.rect_sym_y(wx + 4, 22, 12, 8, TREAD_LUG);
    }
    c.armor_plate(18, 30, 88, 68, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.armor_plate(26, 38, 48, 52, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, false);
    // Armored cab windshield
    c.rect(80, 40, 14, 48, GLASS_DARK);
    c.rect(83, 43, 6, 26, GLASS_CYAN);
    // Heavy steel dozer blade with hazard stripes
    c.armor_plate(106, 28, 10, 72, HAZARD_YELLOW, ARMOR_SPEC, ARMOR_DARK, false);
    for y in (32..96).step_by(12) {
        c.rect(107, y, 8, 5, GUNMETAL);
    }
}

fn draw_engineer_crane(c: &mut PixelCanvas) {
    c.shaded_circle(54, 64, 14, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK);
    c.armor_plate(58, 56, 46, 16, HAZARD_YELLOW, ARMOR_SPEC, ARMOR_DARK, false);
    c.rect(98, 59, 10, 10, ENERGY_CYAN);
}

fn draw_naval_engineer(c: &mut PixelCanvas) {
    c.armor_plate(16, 28, 76, 72, DECK_NAVAL, ARMOR_LIGHT, DECK_NAVAL_DARK, true);
    c.triangle((92.0, 28.0), (118.0, 64.0), (92.0, 100.0), DECK_NAVAL);
    c.armor_plate(30, 40, 38, 48, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, false);
    c.rect(44, 48, 16, 32, GLASS_CYAN);
    c.rect_sym_y(88, 36, 30, 8, HAZARD_YELLOW);
    c.rect_sym_y(112, 38, 6, 4, ENERGY_CYAN);
}

fn draw_scout_buggy(c: &mut PixelCanvas) {
    for wx in [24, 78] {
        c.rect_sym_y(wx, 22, 24, 12, TREAD_DARK);
        c.rect_sym_y(wx + 4, 24, 16, 8, TREAD_LUG);
    }
    c.armor_plate(20, 34, 82, 60, OLIVE_MID, OLIVE_LIGHT, OLIVE_DARK, true);
    c.triangle((102.0, 36.0), (118.0, 64.0), (102.0, 92.0), OLIVE_LIGHT);
    c.rect(30, 42, 42, 44, TEAM_MID);
    c.rect(34, 44, 34, 6, TEAM_BRIGHT);
    c.rect(76, 44, 16, 40, GLASS_DARK);
    c.rect(80, 47, 6, 20, GLASS_CYAN);
    c.rect_sym_y(110, 44, 4, 6, HAZARD_YELLOW);
}

fn draw_main_battle_tank_frame(c: &mut PixelCanvas, tread_offset: i32) {
    // Heavy articulated tank tracks with animated tread lugs!
    c.rect_sym_y(12, 16, 104, 22, TREAD_DARK);
    for x in (14..112).step_by(8) {
        let tx = x + tread_offset;
        if tx >= 14 && tx <= 110 {
            c.rect_sym_y(tx, 18, 4, 18, TREAD_LUG);
            c.rect_sym_y(tx, 18, 4, 2, ARMOR_LIGHT);
        }
    }
    // Sloped composite armored hull
    c.armor_plate(18, 34, 92, 60, OLIVE_MID, OLIVE_LIGHT, OLIVE_DARK, true);
    // Reactive armor side skirts (team colored)
    c.rect_sym_y(28, 36, 68, 8, TEAM_MID);
    c.rect_sym_y(30, 37, 64, 3, TEAM_BRIGHT);
    // Sloped front glacis plate
    c.armor_plate(96, 38, 16, 52, OLIVE_LIGHT, ARMOR_SPEC, OLIVE_DARK, false);
    // Rear turbine engine radiator grilles
    for y in (44..84).step_by(8) {
        c.rect(24, y, 18, 5, SHADOW_DEEP);
        c.rect(25, y + 1, 16, 2, GUNMETAL);
    }
    // Headlights
    c.rect_sym_y(110, 41, 3, 5, HAZARD_YELLOW);
}

fn draw_main_battle_tank_f0(c: &mut PixelCanvas) {
    draw_main_battle_tank_frame(c, 0);
}
fn draw_main_battle_tank_f1(c: &mut PixelCanvas) {
    draw_main_battle_tank_frame(c, 4);
}

fn draw_rocket_artillery_frame(c: &mut PixelCanvas, tread_offset: i32) {
    c.rect_sym_y(14, 18, 98, 20, TREAD_DARK);
    for x in (16..108).step_by(8) {
        let tx = x + tread_offset;
        if tx >= 16 && tx <= 106 {
            c.rect_sym_y(tx, 20, 4, 16, TREAD_LUG);
        }
    }
    c.armor_plate(18, 36, 92, 56, OLIVE_DARK, OLIVE_MID, SHADOW_DEEP, true);
    // Forward armored cab
    c.armor_plate(76, 40, 32, 48, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    c.rect(92, 46, 12, 36, GLASS_DARK);
    c.rect(95, 48, 5, 18, GLASS_CYAN);
}

fn draw_rocket_artillery_f0(c: &mut PixelCanvas) {
    draw_rocket_artillery_frame(c, 0);
}
fn draw_rocket_artillery_f1(c: &mut PixelCanvas) {
    draw_rocket_artillery_frame(c, 4);
}

fn draw_aegis_mech(c: &mut PixelCanvas) {
    // Heavy articulated bipedal armored feet
    c.armor_plate(42, 12, 42, 24, ARMOR_DARK, ARMOR_MID, SHADOW_DEEP, true);
    c.armor_plate(42, 92, 42, 24, ARMOR_DARK, ARMOR_MID, SHADOW_DEEP, true);
    // Armored upper torso & shoulder shield pylons
    c.armor_plate(28, 34, 72, 60, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.armor_plate(34, 24, 52, 16, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    c.armor_plate(34, 88, 52, 16, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    // Reactor core
    c.shaded_circle(64, 64, 14, ENERGY_CYAN, GLASS_SPEC, GLASS_DARK);
}

fn draw_patrol_gunboat(c: &mut PixelCanvas) {
    c.triangle((20.0, 32.0), (120.0, 64.0), (20.0, 96.0), DECK_NAVAL);
    c.armor_plate(16, 40, 68, 48, ARMOR_MID, ARMOR_LIGHT, DECK_NAVAL_DARK, true);
    c.rect(26, 46, 36, 36, TEAM_MID);
    c.rect(48, 50, 16, 28, GLASS_DARK);
    c.rect(52, 53, 6, 14, GLASS_CYAN);
    c.rect_sym_y(10, 44, 10, 12, GUNMETAL);
}

fn draw_missile_destroyer(c: &mut PixelCanvas) {
    c.armor_plate(10, 34, 78, 60, DECK_NAVAL, ARMOR_LIGHT, DECK_NAVAL_DARK, true);
    c.triangle((88.0, 34.0), (124.0, 64.0), (88.0, 94.0), DECK_NAVAL);
    c.armor_plate(32, 42, 46, 44, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, true);
    c.rect(40, 48, 22, 32, TEAM_MID);
    for x in [82, 90] {
        c.rect_sym_y(x, 52, 6, 6, WARHEAD_RED);
    }
    // Stern helipad with H marking
    c.rect(14, 44, 16, 40, SHADOW_DEEP);
    c.rect(20, 52, 4, 24, DECK_LINE);
}

fn draw_heavy_battleship(c: &mut PixelCanvas) {
    // Massive realistic dreadnought hull with deck planking & citadel
    c.armor_plate(6, 22, 86, 84, DECK_NAVAL, ARMOR_LIGHT, DECK_NAVAL_DARK, true);
    c.triangle((92.0, 22.0), (125.0, 64.0), (92.0, 106.0), DECK_NAVAL);
    c.armor_plate(22, 34, 66, 60, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.rect_sym_y(26, 36, 58, 8, TEAM_MID);
    c.rect_sym_y(28, 37, 54, 3, TEAM_BRIGHT);
    // Superstructure bridge tower
    c.armor_plate(38, 46, 26, 36, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, true);
    c.rect(54, 50, 8, 28, GLASS_CYAN);
    // Secondary casemate guns along sides
    c.rect_sym_y(50, 28, 16, 5, GUNMETAL);
    c.rect_sym_y(72, 30, 14, 5, GUNMETAL);
}

fn draw_attack_submarine(c: &mut PixelCanvas) {
    c.ellipse(64.0, 64.0, 54.0, 20.0, GUNMETAL);
    c.ellipse(68.0, 64.0, 46.0, 14.0, ARMOR_DARK);
    c.armor_plate(50, 54, 28, 20, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, false);
    c.rect(68, 58, 6, 12, ENERGY_CYAN);
    c.rect_sym_y(58, 38, 12, 14, ARMOR_MID);
    c.rect_sym_y(12, 46, 10, 12, ARMOR_MID);
}

fn draw_aegis_cruiser(c: &mut PixelCanvas) {
    c.armor_plate(10, 28, 82, 72, DECK_NAVAL, ARMOR_LIGHT, DECK_NAVAL_DARK, true);
    c.triangle((92.0, 28.0), (124.0, 64.0), (92.0, 100.0), ARMOR_MID);
    c.armor_plate(30, 40, 50, 48, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    c.shaded_circle(56, 64, 15, ENERGY_CYAN, GLASS_SPEC, GLASS_DARK);
    c.rect(84, 56, 16, 16, GLASS_CYAN);
}

fn draw_interceptor(c: &mut PixelCanvas) {
    // Swept supersonic military fighter with panel lines & intake
    c.triangle((36.0, 10.0), (94.0, 64.0), (26.0, 64.0), ARMOR_MID);
    c.triangle((36.0, 118.0), (94.0, 64.0), (26.0, 64.0), ARMOR_MID);
    c.triangle((42.0, 24.0), (74.0, 56.0), (34.0, 56.0), TEAM_MID);
    c.triangle((42.0, 104.0), (74.0, 72.0), (34.0, 72.0), TEAM_MID);
    c.armor_plate(22, 56, 86, 16, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, false);
    c.triangle((108.0, 56.0), (124.0, 64.0), (108.0, 72.0), TEAM_BRIGHT);
    c.rect(72, 58, 24, 12, GLASS_DARK);
    c.rect(78, 60, 12, 5, GLASS_CYAN);
    c.rect(14, 58, 8, 12, HAZARD_YELLOW);
}

fn draw_assault_gunship(c: &mut PixelCanvas) {
    c.armor_plate(10, 58, 50, 12, OLIVE_MID, OLIVE_LIGHT, OLIVE_DARK, false);
    c.rect(10, 40, 8, 48, TEAM_MID);
    c.ellipse(76.0, 64.0, 36.0, 20.0, OLIVE_MID);
    c.armor_plate(54, 48, 36, 32, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    c.rect_sym_y(60, 26, 22, 20, ARMOR_DARK);
    c.rect_sym_y(74, 28, 12, 8, WARHEAD_RED);
    c.rect(86, 54, 22, 20, GLASS_DARK);
    c.rect(92, 56, 10, 10, GLASS_CYAN);
}

fn draw_heavy_bomber(c: &mut PixelCanvas) {
    c.triangle((36.0, 6.0), (114.0, 64.0), (24.0, 64.0), ARMOR_DARK);
    c.triangle((36.0, 122.0), (114.0, 64.0), (24.0, 64.0), ARMOR_DARK);
    c.triangle((44.0, 18.0), (102.0, 64.0), (34.0, 64.0), ARMOR_MID);
    c.triangle((44.0, 110.0), (102.0, 64.0), (34.0, 64.0), ARMOR_MID);
    c.rect_sym_y(48, 30, 24, 10, TEAM_MID);
    c.rect_sym_y(24, 40, 10, 8, HAZARD_YELLOW);
    c.rect_sym_y(24, 54, 10, 8, HAZARD_YELLOW);
    c.rect(84, 56, 16, 16, GLASS_CYAN);
}

fn draw_shield_frigate(c: &mut PixelCanvas) {
    c.armor_plate(22, 22, 78, 24, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, true);
    c.armor_plate(22, 82, 78, 24, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, true);
    c.armor_plate(34, 44, 54, 40, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    c.shaded_circle(62, 64, 20, ENERGY_CYAN, GLASS_SPEC, GLASS_DARK);
    c.rect_sym_y(14, 28, 8, 12, ENERGY_CYAN);
}

fn draw_flying_fortress(c: &mut PixelCanvas) {
    c.armor_plate(26, 10, 46, 108, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.armor_plate(14, 26, 94, 76, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, true);
    c.triangle((108.0, 30.0), (124.0, 64.0), (108.0, 98.0), TEAM_MID);
    c.rect_sym_y(26, 30, 74, 10, TEAM_MID);
    c.rect_sym_y(42, 14, 28, 12, GUNMETAL);
    c.rect_sym_y(34, 16, 8, 8, HAZARD_YELLOW);
    c.rect(84, 52, 20, 24, GLASS_CYAN);
}

// --- Realistic Concrete & Steel Buildings ---

fn draw_command_center(c: &mut PixelCanvas) {
    // Concrete reinforced foundation apron
    c.armor_plate(6, 6, 116, 116, CONCRETE_DARK, CONCRETE_MID, SHADOW_DEEP, true);
    c.armor_plate(16, 16, 96, 96, ARMOR_DARK, ARMOR_MID, SHADOW_DEEP, true);
    c.armor_plate(28, 28, 72, 72, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.armor_plate(40, 40, 48, 48, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, false);
    c.shaded_circle(64, 64, 18, ENERGY_CYAN, GLASS_SPEC, GLASS_DARK);
    for (x, y) in [(12, 12), (96, 12), (12, 96), (96, 96)] {
        c.armor_plate(x, y, 20, 20, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, true);
    }
}

fn draw_resource_extractor(c: &mut PixelCanvas) {
    c.armor_plate(14, 14, 100, 100, CONCRETE_DARK, CONCRETE_MID, SHADOW_DEEP, true);
    c.shaded_circle(64, 64, 34, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK);
    c.shaded_circle(64, 64, 22, HAZARD_YELLOW, ARMOR_SPEC, ARMOR_DARK);
    c.circle(64, 64, 10, GUNMETAL);
    c.rect(20, 56, 18, 16, TEAM_MID);
    c.rect(90, 56, 18, 16, TEAM_MID);
}

fn draw_land_factory(c: &mut PixelCanvas) {
    c.armor_plate(8, 12, 112, 104, CONCRETE_DARK, CONCRETE_MID, SHADOW_DEEP, true);
    // Vehicle assembly bay exit tarmac
    c.rect(68, 34, 50, 60, TREAD_DARK);
    for y in (40..88).step_by(12) {
        c.rect(74, y, 38, 4, HAZARD_YELLOW);
    }
    // Industrial roof with skylight vents
    c.armor_plate(14, 18, 56, 92, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.armor_plate(24, 30, 34, 68, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, false);
    for y in (36..86).step_by(14) {
        c.rect(28, y, 24, 6, SHADOW_DEEP);
    }
}

fn draw_naval_shipyard(c: &mut PixelCanvas) {
    c.armor_plate(8, 8, 112, 30, DECK_NAVAL, ARMOR_LIGHT, DECK_NAVAL_DARK, true);
    c.armor_plate(8, 90, 112, 30, DECK_NAVAL, ARMOR_LIGHT, DECK_NAVAL_DARK, true);
    c.armor_plate(8, 34, 34, 60, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    // Overhead yellow shipyard cranes
    c.armor_plate(54, 14, 12, 100, HAZARD_YELLOW, ARMOR_SPEC, ARMOR_DARK, false);
    c.armor_plate(88, 14, 12, 100, HAZARD_YELLOW, ARMOR_SPEC, ARMOR_DARK, false);
}

fn draw_airfield(c: &mut PixelCanvas) {
    c.armor_plate(8, 12, 112, 104, GUNMETAL, ARMOR_DARK, SHADOW_DEEP, false);
    // Runway dashes & threshold markings
    for x in (20..108).step_by(20) {
        c.rect(x, 61, 12, 6, DECK_LINE);
    }
    for y in (32..96).step_by(10) {
        c.rect(108, y, 8, 5, DECK_LINE);
    }
    // Control tower & hangar
    c.armor_plate(14, 16, 38, 28, TEAM_MID, TEAM_BRIGHT, TEAM_DARK, true);
    c.rect(26, 22, 18, 14, GLASS_CYAN);
}

fn draw_turret_base(c: &mut PixelCanvas) {
    // Concrete octagonal bunker foundation
    c.armor_plate(20, 20, 88, 88, CONCRETE_DARK, CONCRETE_MID, SHADOW_DEEP, true);
    c.shaded_circle(64, 64, 38, ARMOR_DARK, ARMOR_MID, SHADOW_DEEP);
    c.shaded_circle(64, 64, 28, TEAM_MID, TEAM_BRIGHT, TEAM_DARK);
    c.shaded_circle(64, 64, 18, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK);
}

fn draw_turret_pd_base(c: &mut PixelCanvas) {
    c.armor_plate(20, 20, 88, 88, CONCRETE_DARK, CONCRETE_MID, SHADOW_DEEP, true);
    c.shaded_circle(64, 64, 36, ARMOR_DARK, ARMOR_MID, SHADOW_DEEP);
    c.shaded_circle(64, 64, 26, TEAM_MID, TEAM_BRIGHT, TEAM_DARK);
    c.shaded_circle(64, 64, 16, ENERGY_CYAN, GLASS_SPEC, GLASS_DARK);
}

fn draw_turret_heavy_base(c: &mut PixelCanvas) {
    c.armor_plate(14, 14, 100, 100, CONCRETE_MID, CONCRETE_LIGHT, CONCRETE_DARK, true);
    c.shaded_circle(64, 64, 40, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK);
    c.shaded_circle(64, 64, 26, TEAM_MID, TEAM_BRIGHT, TEAM_DARK);
}

fn draw_shield_generator(c: &mut PixelCanvas) {
    c.armor_plate(14, 14, 100, 100, CONCRETE_DARK, CONCRETE_MID, SHADOW_DEEP, true);
    c.shaded_circle(64, 64, 38, TEAM_MID, TEAM_BRIGHT, TEAM_DARK);
    c.shaded_circle(64, 64, 26, ENERGY_CYAN, GLASS_SPEC, GLASS_DARK);
    c.circle(64, 64, 12, GLASS_SPEC);
}

// --- Detailed Multi-Barrel Rotating Turrets (aligned to TOML muzzle_points!) ---

fn draw_turret_mg(c: &mut PixelCanvas) {
    c.shaded_circle(56, 64, 18, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK);
    c.circle(56, 64, 10, TEAM_MID);
    // Twin barrels matching lateral offset +/- 2.5
    c.barrel(68, 56, 44, 3, false);
    c.barrel(68, 72, 44, 3, false);
}

fn draw_turret_tank(c: &mut PixelCanvas) {
    c.armor_plate(34, 42, 46, 44, OLIVE_LIGHT, ARMOR_SPEC, OLIVE_DARK, true);
    c.rect(42, 50, 24, 28, TEAM_MID);
    c.shaded_circle(52, 58, 7, OLIVE_DARK, OLIVE_MID, SHADOW_DEEP); // Commander hatch
    // Heavy 120mm cannon with mantlet & muzzle brake
    c.armor_plate(76, 52, 10, 24, ARMOR_DARK, ARMOR_MID, SHADOW_DEEP, false);
    c.barrel(82, 64, 44, 4, true);
}

fn draw_turret_mlrs(c: &mut PixelCanvas) {
    c.armor_plate(30, 38, 54, 52, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    for y in [44, 56, 68, 80] {
        c.rect(36, y, 42, 7, GUNMETAL);
        c.rect(76, y + 1, 8, 5, WARHEAD_RED);
    }
}

fn draw_turret_mech(c: &mut PixelCanvas) {
    c.armor_plate(40, 44, 40, 40, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK, true);
    c.rect(48, 52, 20, 24, TEAM_BRIGHT);
    // Wide twin plasma arm cannons matching muzzle_points [[20.0, -9.5], [20.0, 9.5]]
    c.barrel(58, 36, 58, 5, true);
    c.barrel(58, 92, 58, 5, true);
    c.rect(92, 34, 18, 4, ENERGY_CYAN);
    c.rect(92, 90, 18, 4, ENERGY_CYAN);
}

fn draw_turret_battleship(c: &mut PixelCanvas) {
    c.armor_plate(26, 36, 50, 56, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.rect(34, 44, 28, 40, TEAM_MID);
    // Triple 406mm heavy barrels matching muzzle_points [[26.0, -5.5], [26.0, 0.0], [26.0, 5.5]]
    for y in [48, 64, 80] {
        c.barrel(72, y, 52, 4, true);
    }
}

fn draw_turret_railgun(c: &mut PixelCanvas) {
    c.armor_plate(26, 38, 46, 52, ARMOR_MID, ARMOR_LIGHT, ARMOR_DARK, true);
    c.rect(34, 46, 26, 36, TEAM_BRIGHT);
    c.rect(68, 48, 56, 8, ARMOR_SPEC);
    c.rect(68, 72, 56, 8, ARMOR_SPEC);
    c.rect(68, 58, 52, 12, ENERGY_CYAN);
}

fn draw_turret_pd_emitter(c: &mut PixelCanvas) {
    c.shaded_circle(64, 64, 20, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK);
    c.shaded_circle(64, 64, 11, ENERGY_CYAN, GLASS_SPEC, GLASS_DARK);
    c.rect(72, 60, 32, 8, ENERGY_CYAN);
}

fn draw_rotor_blades(c: &mut PixelCanvas) {
    c.rect(10, 60, 108, 8, GUNMETAL);
    c.rect(60, 10, 8, 108, GUNMETAL);
    c.shaded_circle(64, 64, 10, ARMOR_LIGHT, ARMOR_SPEC, ARMOR_DARK);
}
