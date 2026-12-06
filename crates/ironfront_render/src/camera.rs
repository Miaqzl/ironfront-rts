use glam::Vec2;

/// Smooth 2D RTS camera with world-space pan, cursor-centered zoom, and frustum culling.
#[derive(Debug, Clone)]
pub struct Camera2D {
    pub pos: Vec2,
    pub zoom: f32,
    pub viewport: Vec2,
}

impl Camera2D {
    pub fn new(pos: Vec2, zoom: f32, width: f32, height: f32) -> Self {
        Self {
            pos,
            zoom,
            viewport: Vec2::new(width.max(1.0), height.max(1.0)),
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.viewport = Vec2::new(width.max(1.0), height.max(1.0));
    }

    pub fn screen_to_world(&self, screen: Vec2) -> Vec2 {
        let centered = screen - self.viewport * 0.5;
        self.pos + centered / self.zoom
    }

    pub fn world_to_screen(&self, world: Vec2) -> Vec2 {
        (world - self.pos) * self.zoom + self.viewport * 0.5
    }

    pub fn zoom_at(&mut self, factor: f32, screen_cursor: Vec2) {
        let before = self.screen_to_world(screen_cursor);
        self.zoom = (self.zoom * factor).clamp(0.18, 4.5);
        let after = self.screen_to_world(screen_cursor);
        self.pos += before - after;
    }

    pub fn clamp_to_world(&mut self, world_w: f32, world_h: f32) {
        self.pos.x = self.pos.x.clamp(0.0, world_w);
        self.pos.y = self.pos.y.clamp(0.0, world_h);
    }

    /// World-space AABB visible on screen (with margin for large units/auras).
    pub fn visible_bounds(&self, margin: f32) -> (Vec2, Vec2) {
        let half = (self.viewport * 0.5) / self.zoom + Vec2::splat(margin);
        (self.pos - half, self.pos + half)
    }
}
