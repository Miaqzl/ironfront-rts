/// High-resolution pixel-art drawing canvas (default 128x128) with realistic military
/// weathering, rivets, panel seams, directional metallic shading, and magenta team-color masking.
pub struct PixelCanvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

// Gritty realistic military palette (Rusted Warfare / Command & Conquer inspired)
pub const OUTLINE: [u8; 4] = [14, 17, 22, 255];
pub const SHADOW_DEEP: [u8; 4] = [26, 30, 36, 255];
pub const ARMOR_DARK: [u8; 4] = [48, 54, 60, 255];
pub const ARMOR_MID: [u8; 4] = [78, 86, 94, 255];
pub const ARMOR_LIGHT: [u8; 4] = [116, 126, 136, 255];
pub const ARMOR_SPEC: [u8; 4] = [164, 176, 188, 255];
pub const OLIVE_DARK: [u8; 4] = [46, 56, 42, 255];
pub const OLIVE_MID: [u8; 4] = [72, 86, 62, 255];
pub const OLIVE_LIGHT: [u8; 4] = [104, 120, 88, 255];
pub const GUNMETAL: [u8; 4] = [34, 38, 44, 255];
pub const BARREL_STEEL: [u8; 4] = [62, 68, 76, 255];
pub const TREAD_DARK: [u8; 4] = [24, 26, 30, 255];
pub const TREAD_LUG: [u8; 4] = [54, 58, 64, 255];
pub const CONCRETE_DARK: [u8; 4] = [68, 70, 72, 255];
pub const CONCRETE_MID: [u8; 4] = [102, 104, 106, 255];
pub const CONCRETE_LIGHT: [u8; 4] = [138, 140, 142, 255];
pub const GLASS_DARK: [u8; 4] = [34, 96, 124, 255];
pub const GLASS_CYAN: [u8; 4] = [72, 174, 206, 255];
pub const GLASS_SPEC: [u8; 4] = [184, 236, 248, 255];
pub const ENERGY_CYAN: [u8; 4] = [52, 214, 240, 255];
pub const HAZARD_YELLOW: [u8; 4] = [206, 162, 46, 255];
pub const WARHEAD_RED: [u8; 4] = [184, 52, 44, 255];
pub const DECK_NAVAL_DARK: [u8; 4] = [48, 56, 68, 255];
pub const DECK_NAVAL: [u8; 4] = [68, 78, 92, 255];
pub const DECK_LINE: [u8; 4] = [152, 158, 166, 255];

/// Magenta-keyed team color shades (replaced by faction color * luminance in GPU shader).
pub const TEAM_DARK: [u8; 4] = [125, 0, 125, 255];
pub const TEAM_MID: [u8; 4] = [185, 0, 185, 255];
pub const TEAM_BRIGHT: [u8; 4] = [235, 0, 235, 255];

impl PixelCanvas {
    pub fn new(size: usize) -> Self {
        Self {
            width: size,
            height: size,
            pixels: vec![[0, 0, 0, 0]; size * size],
        }
    }

    #[inline]
    pub fn set(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            self.pixels[y as usize * self.width + x as usize] = color;
        }
    }

    #[inline]
    pub fn set_sym_y(&mut self, x: i32, y: i32, color: [u8; 4]) {
        self.set(x, y, color);
        let my = (self.height as i32 - 1) - y;
        self.set(x, my, color);
    }

    pub fn rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, color: [u8; 4]) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                self.set(x, y, color);
            }
        }
    }

    pub fn rect_sym_y(&mut self, x0: i32, y0: i32, w: i32, h: i32, color: [u8; 4]) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                self.set_sym_y(x, y, color);
            }
        }
    }

    /// Beveled armor plate with 2px highlight/shadow edges and recessed corner rivets.
    pub fn armor_plate(
        &mut self,
        x0: i32,
        y0: i32,
        w: i32,
        h: i32,
        base: [u8; 4],
        light: [u8; 4],
        dark: [u8; 4],
        rivets: bool,
    ) {
        self.rect(x0, y0, w, h, base);
        for x in x0..(x0 + w) {
            self.set(x, y0, light);
            self.set(x, y0 + 1, light);
            self.set(x, y0 + h - 1, dark);
            self.set(x, y0 + h - 2, dark);
        }
        for y in y0..(y0 + h) {
            self.set(x0, y, light);
            self.set(x0 + 1, y, light);
            self.set(x0 + w - 1, y, dark);
            self.set(x0 + w - 2, y, dark);
        }
        if rivets && w >= 12 && h >= 12 {
            for (rx, ry) in [
                (x0 + 3, y0 + 3),
                (x0 + w - 5, y0 + 3),
                (x0 + 3, y0 + h - 5),
                (x0 + w - 5, y0 + h - 5),
            ] {
                self.rect(rx, ry, 2, 2, dark);
                self.set(rx, ry, light);
            }
        }
    }

    /// Draw a realistic cylindrical gun barrel with top highlight, underside shadow, and muzzle brake.
    pub fn barrel(&mut self, x0: i32, cy: i32, len: i32, half_w: i32, muzzle_brake: bool) {
        let h = half_w * 2 + 1;
        self.rect(x0, cy - half_w, len, h, BARREL_STEEL);
        self.rect(x0, cy - half_w, len, 1.max(half_w / 2), ARMOR_LIGHT);
        self.rect(x0, cy + half_w, len, 1, SHADOW_DEEP);
        // Barrel reinforcement ring
        self.rect(x0 + len / 3, cy - half_w - 1, 3, h + 2, GUNMETAL);
        if muzzle_brake {
            self.rect(x0 + len - 6, cy - half_w - 1, 6, h + 2, GUNMETAL);
            self.rect(x0 + len - 5, cy - half_w, 4, 1, ARMOR_LIGHT);
            self.rect(x0 + len - 2, cy - half_w + 1, 2, (h - 2).max(1), OUTLINE);
        }
    }

    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, color: [u8; 4]) {
        let r2 = r * r;
        for y in (cy - r)..=(cy + r) {
            for x in (cx - r)..=(cx + r) {
                let dx = x - cx;
                let dy = y - cy;
                if dx * dx + dy * dy <= r2 {
                    self.set(x, y, color);
                }
            }
        }
    }

    /// Shaded metallic dome/turret ring with top-left specular crescent.
    pub fn shaded_circle(&mut self, cx: i32, cy: i32, r: i32, base: [u8; 4], light: [u8; 4], dark: [u8; 4]) {
        let r2 = (r * r) as f32;
        for y in (cy - r)..=(cy + r) {
            for x in (cx - r)..=(cx + r) {
                let dx = (x - cx) as f32;
                let dy = (y - cy) as f32;
                let d2 = dx * dx + dy * dy;
                if d2 <= r2 {
                    let nd = (d2 / r2).sqrt();
                    let dot = (-dx - dy) / (r as f32 * 1.414);
                    let col = if nd > 0.80 && dot < -0.1 {
                        dark
                    } else if dot > 0.35 && nd > 0.35 {
                        light
                    } else {
                        base
                    };
                    self.set(x, y, col);
                }
            }
        }
    }

    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: [u8; 4]) {
        let min_x = (cx - rx).floor() as i32;
        let max_x = (cx + rx).ceil() as i32;
        let min_y = (cy - ry).floor() as i32;
        let max_y = (cy + ry).ceil() as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let nx = (x as f32 - cx) / rx.max(0.5);
                let ny = (y as f32 - cy) / ry.max(0.5);
                if nx * nx + ny * ny <= 1.0 {
                    self.set(x, y, color);
                }
            }
        }
    }

    pub fn triangle(&mut self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), color: [u8; 4]) {
        let min_x = p0.0.min(p1.0).min(p2.0).floor() as i32;
        let max_x = p0.0.max(p1.0).max(p2.0).ceil() as i32;
        let min_y = p0.1.min(p1.1).min(p2.1).floor() as i32;
        let max_y = p0.1.max(p1.1).max(p2.1).ceil() as i32;
        let edge = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
            (c.0 - a.0) * (b.1 - a.1) - (c.1 - a.1) * (b.0 - a.0)
        };
        let area = edge(p0, p1, p2);
        if area.abs() < 1e-4 {
            return;
        }
        let sign = area.signum();
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let p = (x as f32 + 0.5, y as f32 + 0.5);
                if edge(p1, p2, p) * sign >= 0.0
                    && edge(p2, p0, p) * sign >= 0.0
                    && edge(p0, p1, p) * sign >= 0.0
                {
                    self.set(x, y, color);
                }
            }
        }
    }

    /// Subtle gritty surface weathering (breaks up plastic/toy flatness while preserving team magenta key).
    pub fn apply_weathering(&mut self, seed: u32) {
        for y in 0..self.height {
            for x in 0..self.width {
                let idx = y * self.width + x;
                let px = self.pixels[idx];
                if px[3] == 0 {
                    continue;
                }
                // Preserve magenta team-color key (R == B, G == 0)
                if px[1] == 0 && px[0] == px[2] && px[0] > 80 {
                    continue;
                }
                let h = ((x as u32).wrapping_mul(374_761_393)
                    ^ (y as u32).wrapping_mul(668_265_263)
                    ^ seed)
                    .wrapping_mul(1_274_126_177);
                let delta = ((h >> 24) as i32 % 13) - 6;
                self.pixels[idx] = [
                    (px[0] as i32 + delta).clamp(0, 255) as u8,
                    (px[1] as i32 + delta).clamp(0, 255) as u8,
                    (px[2] as i32 + delta).clamp(0, 255) as u8,
                    px[3],
                ];
            }
        }
    }

    /// Add crisp 1-pixel dark military outline around silhouette.
    pub fn apply_outline(&mut self) {
        let orig = self.pixels.clone();
        let w = self.width as i32;
        let h = self.height as i32;
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) as usize;
                if orig[idx][3] > 0 {
                    continue;
                }
                let mut touches = false;
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && ny >= 0 && nx < w && ny < h {
                        if orig[(ny * w + nx) as usize][3] > 0 {
                            touches = true;
                            break;
                        }
                    }
                }
                if touches {
                    self.pixels[idx] = OUTLINE;
                }
            }
        }
    }
}
