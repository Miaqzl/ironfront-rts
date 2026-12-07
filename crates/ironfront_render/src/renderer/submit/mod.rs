mod ground;
mod units;
mod vfx_and_overlays;

use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_data::DataRegistry;
use ironfront_sim::{SimWorld, FOG_EXPLORED, FOG_VISIBLE};

use crate::camera::Camera2D;
use crate::vfx::VfxSystem;

use super::{CameraUniform, RenderOverlayState, WorldRenderer};

#[inline]
pub(super) fn in_bounds(p: Vec2, min_b: Vec2, max_b: Vec2) -> bool {
    p.x >= min_b.x && p.x <= max_b.x && p.y >= min_b.y && p.y <= max_b.y
}

#[inline]
pub(super) fn is_fog_visible(world: &SimWorld, overlay: &RenderOverlayState<'_>, p: Vec2) -> bool {
    match overlay.fog_perspective {
        Some(vf) => world.fog.is_visible(vf, p),
        None => true,
    }
}

impl WorldRenderer {
    pub fn render(
        &mut self,
        queue: &wgpu::Queue,
        rpass: &mut wgpu::RenderPass<'_>,
        camera: &Camera2D,
        world: &SimWorld,
        registry: &DataRegistry,
        atlas: &SpriteAtlas,
        vfx: &VfxSystem,
        overlay: &RenderOverlayState<'_>,
        dt: f32,
    ) {
        self.elapsed += dt;
        let cam_uni = CameraUniform {
            cam_pos: camera.pos.to_array(),
            viewport: camera.viewport.to_array(),
            zoom: camera.zoom,
            time: self.elapsed,
            world_size: [world.map.world_width(), world.map.world_height()],
        };
        queue.write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&cam_uni));

        let (min_b, max_b) = camera.visible_bounds(90.0);

        self.decal_scratch.clear();
        self.sprite_scratch.clear();
        self.overlay_scratch.clear();

        self.submit_ground_and_selection(camera, world, registry, atlas, vfx, overlay, min_b, max_b);
        self.submit_units(camera, world, registry, atlas, overlay, min_b, max_b, dt);
        self.submit_projectiles_vfx_and_overlays(camera, world, registry, atlas, vfx, overlay, min_b, max_b);
        // Upload buffers & record draw calls
        if !self.decal_scratch.is_empty() {
            queue.write_buffer(&self.decal_buf, 0, bytemuck::cast_slice(&self.decal_scratch));
        }
        if !self.sprite_scratch.is_empty() {
            queue.write_buffer(&self.sprite_buf, 0, bytemuck::cast_slice(&self.sprite_scratch));
        }
        if !self.overlay_scratch.is_empty() {
            queue.write_buffer(&self.overlay_buf, 0, bytemuck::cast_slice(&self.overlay_scratch));
        }

        // Draw Call 1: Multi-biome animated pixel-art terrain
        rpass.set_pipeline(&self.terrain_pipeline);
        rpass.set_bind_group(0, &self.camera_bg, &[]);
        rpass.set_bind_group(1, &self.terrain_bg, &[]);
        rpass.draw(0..6, 0..1);

        // Draw Call 2: Ground decals
        if !self.decal_scratch.is_empty() {
            rpass.set_pipeline(&self.shape_pipeline);
            rpass.set_bind_group(0, &self.camera_bg, &[]);
            rpass.set_vertex_buffer(0, self.decal_buf.slice(..));
            rpass.draw(0..6, 0..self.decal_scratch.len() as u32);
        }

        // Draw Call 3: All unit shadows, hulls, buildings, and rotating turrets
        if !self.sprite_scratch.is_empty() {
            rpass.set_pipeline(&self.sprite_pipeline);
            rpass.set_bind_group(0, &self.camera_bg, &[]);
            rpass.set_bind_group(1, &self.sprite_bg, &[]);
            rpass.set_vertex_buffer(0, self.sprite_buf.slice(..));
            rpass.draw(0..6, 0..self.sprite_scratch.len() as u32);
        }

        // Draw Call 4: Smooth bilinear GPU Fog of War (zero grid lines!)
        if let Some(view_fac) = overlay.fog_perspective {
            let fidx = view_fac.0 as usize;
            if fidx < world.fog.grids.len() {
                let grid = &world.fog.grids[fidx];
                for (i, &st) in grid.iter().enumerate() {
                    let v = if st == FOG_VISIBLE {
                        255
                    } else if st == FOG_EXPLORED {
                        128
                    } else {
                        0
                    };
                    self.fog_rgba_scratch[i * 4] = v;
                }
                queue.write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &self.fog_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &self.fog_rgba_scratch,
                    wgpu::ImageDataLayout {
                        offset: 0,
                        bytes_per_row: Some(world.fog.width as u32 * 4),
                        rows_per_image: Some(world.fog.height as u32),
                    },
                    wgpu::Extent3d {
                        width: world.fog.width as u32,
                        height: world.fog.height as u32,
                        depth_or_array_layers: 1,
                    },
                );
                rpass.set_pipeline(&self.fog_pipeline);
                rpass.set_bind_group(0, &self.camera_bg, &[]);
                rpass.set_bind_group(1, &self.fog_bg, &[]);
                rpass.draw(0..6, 0..1);
            }
        }

        // Draw Call 5: Projectiles, PD lasers, shield domes, hairline ranges, nav lines, particles
        if !self.overlay_scratch.is_empty() {
            rpass.set_pipeline(&self.shape_pipeline);
            rpass.set_bind_group(0, &self.camera_bg, &[]);
            rpass.set_vertex_buffer(0, self.overlay_buf.slice(..));
            rpass.draw(0..6, 0..self.overlay_scratch.len() as u32);
        }
    }
}
