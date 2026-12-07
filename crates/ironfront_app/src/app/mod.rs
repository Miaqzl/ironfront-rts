mod actions;
mod input;
mod session;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_audio::AudioEngine;
use ironfront_core::{FactionId, SimCommand, UnitDefId, UnitId};
use ironfront_data::{DataRegistry, FrameRateMode, UserSettings};
use ironfront_render::{Camera2D, RenderOverlayState, VfxSystem, WorldRenderer};
use ironfront_sim::{MatchOutcome, ReplayPlayback, SimWorld};
use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::KeyCode;
use winit::window::Window;

use crate::hud::{self, HudState};
use crate::menu::{self, AppScreen, MenuState};
use crate::placement::{
    compute_build_line_positions, is_building_placement_valid, snap_building_for_def,
};

pub(super) const FIXED_DT: f32 = 1.0 / 30.0;

pub(crate) struct GpuState {
    pub(crate) window: Arc<Window>,
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) config: wgpu::SurfaceConfiguration,
    pub(crate) renderer: WorldRenderer,
    pub(crate) egui_ctx: egui::Context,
    pub(crate) egui_state: egui_winit::State,
    pub(crate) egui_renderer: egui_wgpu::Renderer,
}

pub struct IronfrontApp {
    pub(crate) assets_dir: PathBuf,
    pub(crate) settings_path: PathBuf,
    pub(crate) settings: UserSettings,
    pub(crate) registry: DataRegistry,
    pub(crate) atlas: SpriteAtlas,
    pub(crate) world: SimWorld,
    pub(crate) vfx: VfxSystem,
    pub(crate) audio: AudioEngine,
    pub(crate) camera: Camera2D,
    pub(crate) gpu: Option<GpuState>,

    pub(crate) screen: AppScreen,
    pub(crate) menu_state: MenuState,
    pub(crate) replay_playback: Option<ReplayPlayback>,
    pub(crate) hud_state: HudState,
    pub(crate) fog_perspective: Option<FactionId>,

    pub(crate) keys_down: HashSet<KeyCode>,
    pub(crate) mouse_screen: Vec2,
    pub(crate) left_drag_start: Option<Vec2>,
    pub(crate) right_press_screen: Option<Vec2>,
    pub(crate) right_dragged: bool,
    pub(crate) mid_panning: bool,
    pub(crate) last_pan_screen: Vec2,

    pub(crate) selected: Vec<UnitId>,
    pub(crate) control_groups: [Vec<UnitId>; 10],
    pub(crate) placing_building: Option<UnitDefId>,
    pub(crate) attack_move_armed: bool,
    pub(crate) patrol_armed: bool,
    pub(crate) patrol_placed_any: bool,
    pub(crate) unload_armed: bool,
    pub(crate) armed_ability: Option<String>,
    pub(crate) armed_mod_ui_action: Option<(String, String)>,
    pub(crate) pending_cmds: Vec<SimCommand>,
    pub(crate) last_click_time: Instant,
    pub(crate) last_clicked_def: Option<UnitDefId>,
    pub(crate) last_right_tap_time: Instant,
    pub(crate) last_right_tap_pos: Vec2,
    pub(crate) window_focused: bool,
    pub(crate) should_exit: bool,

    pub(crate) paused: bool,
    pub(crate) sim_speed: f32,
    pub(crate) sim_accum: f32,
    pub(crate) last_frame: Instant,
    pub(crate) fps_smooth: f32,
}

impl IronfrontApp {
    #[inline]
    pub(crate) fn local_faction(&self) -> FactionId {
        self.world.human_faction.unwrap_or(FactionId::PLAYER)
    }
    pub fn new(assets_dir: PathBuf) -> Result<Self, String> {
        let settings_path = PathBuf::from("settings.toml");
        let settings = UserSettings::load_or_default(&settings_path);
        let mods_dir = PathBuf::from("mods");
        let registry = DataRegistry::load_with_mods(&assets_dir, &mods_dir)?;
        let atlas = SpriteAtlas::build_or_load_with_mods(&assets_dir, &registry.mod_asset_roots)?;
        let mut audio = AudioEngine::new(&assets_dir, settings.master_volume, settings.sfx_volume);
        if !registry.mod_asset_roots.is_empty() {
            audio.reload_from_dirs(&assets_dir, &registry.mod_asset_roots);
        }

        let mut world = SimWorld::new(160, 160, 2026_1206);
        world.setup_default_skirmish(&registry);

        let start_cam = Vec2::new(world.map.world_width() * 0.48, world.map.world_height() * 0.48);
        let camera = Camera2D::new(start_cam, 0.72, 1440.0, 900.0);

        Ok(Self {
            assets_dir,
            settings_path,
            settings,
            registry,
            atlas,
            world,
            vfx: VfxSystem::new(24_000, 32_000),
            audio,
            camera,
            gpu: None,
            screen: AppScreen::MainMenu,
            menu_state: MenuState::default(),
            keys_down: HashSet::new(),
            mouse_screen: Vec2::ZERO,
            left_drag_start: None,
            right_press_screen: None,
            right_dragged: false,
            mid_panning: false,
            last_pan_screen: Vec2::ZERO,
            selected: Vec::new(),
            control_groups: std::array::from_fn(|_| Vec::new()),
            placing_building: None,
            armed_ability: None,
            armed_mod_ui_action: None,
            attack_move_armed: false,
            patrol_armed: false,
            patrol_placed_any: false,
            unload_armed: false,
            last_click_time: Instant::now(),
            last_clicked_def: None,
            last_right_tap_time: Instant::now() - Duration::from_secs(2),
            last_right_tap_pos: Vec2::ZERO,
            fog_perspective: Some(FactionId::PLAYER),
            window_focused: true,
            paused: false,
            sim_speed: 1.0,
            sim_accum: 0.0,
            last_frame: Instant::now(),
            fps_smooth: 60.0,
            pending_cmds: Vec::new(),
            replay_playback: None,
            hud_state: HudState::default(),
            should_exit: false,
        })
    }

    pub(crate) fn init_gpu(&mut self, event_loop: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("IRONFRONT RTS v1.0 — Rust + wgpu")
            .with_inner_size(PhysicalSize::new(1440, 900));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let size = window.inner_size();

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("No compatible GPU adapter found");

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("ironfront_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .expect("Failed to create GPU device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let present_mode = match self.settings.frame_rate_mode {
            FrameRateMode::Vsync => wgpu::PresentMode::AutoVsync,
            _ => wgpu::PresentMode::AutoNoVsync,
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let renderer = WorldRenderer::new(&device, &queue, format, &self.atlas, &self.world);

        let egui_ctx = egui::Context::default();
        install_cjk_fallback_font(&egui_ctx);
        menu::apply_military_theme(&egui_ctx, &self.registry.ui_theme);
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let egui_renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);

        self.camera.resize(config.width as f32, config.height as f32);
        self.gpu = Some(GpuState {
            window,
            surface,
            device,
            queue,
            config,
            renderer,
            egui_ctx,
            egui_state,
            egui_renderer,
        });
    }

    pub(super) fn rebuild_renderer_if_ready(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.renderer = WorldRenderer::new(
                &gpu.device,
                &gpu.queue,
                gpu.config.format,
                &self.atlas,
                &self.world,
            );
        }
        self.hud_state.minimap_tex = None;
    }


    pub(crate) fn update_and_render(&mut self, event_loop: &ActiveEventLoop) {
        if self.should_exit {
            event_loop.exit();
            return;
        }

        // Background power saving & FPS cap (eliminates background flickering & 100% GPU burn!)
        let frame_start = Instant::now();
        if !self.window_focused && self.settings.background_throttle {
            std::thread::sleep(Duration::from_millis(66));
        } else {
            let min_frame = match self.settings.frame_rate_mode {
                FrameRateMode::Cap60 => Some(Duration::from_micros(16_600)),
                FrameRateMode::Cap120 => Some(Duration::from_micros(8_300)),
                FrameRateMode::Vsync | FrameRateMode::Unlimited => None,
            };
            if let Some(target_dt) = min_frame {
                let elapsed = frame_start.duration_since(self.last_frame);
                if elapsed < target_dt {
                    std::thread::sleep(target_dt - elapsed);
                }
            }
        }

        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.05);
        self.last_frame = now;
        if dt > 0.0001 {
            self.fps_smooth = self.fps_smooth * 0.9 + (1.0 / dt) * 0.1;
        }

        // Camera control (gentle scenic orbit on Main Menu; user keyboard pan In-Game)
        if self.screen == AppScreen::MainMenu {
            let t = self.world.tick as f32 * 0.008;
            let cx = self.world.map.world_width() * (0.50 + 0.12 * t.cos());
            let cy = self.world.map.world_height() * (0.50 + 0.12 * t.sin());
            self.camera.pos = Vec2::new(cx, cy);
        } else if self.screen == AppScreen::InGame && !self.menu_state.pause_open {
            let mut pan = Vec2::ZERO;
            if self.is_action_key_down(&self.settings.key_pan_up)
                || self.keys_down.contains(&KeyCode::ArrowUp)
            {
                pan.y -= 1.0;
            }
            if self.is_action_key_down(&self.settings.key_pan_down)
                || self.keys_down.contains(&KeyCode::ArrowDown)
            {
                pan.y += 1.0;
            }
            if self.is_action_key_down(&self.settings.key_pan_left)
                || self.keys_down.contains(&KeyCode::ArrowLeft)
            {
                pan.x -= 1.0;
            }
            if self.is_action_key_down(&self.settings.key_pan_right)
                || self.keys_down.contains(&KeyCode::ArrowRight)
            {
                pan.x += 1.0;
            }
            if pan.length_squared() > 0.0 {
                let speed = self.settings.camera_pan_speed / self.camera.zoom;
                self.camera.pos += pan.normalize() * speed * dt;
                self.camera
                    .clamp_to_world(self.world.map.world_width(), self.world.map.world_height());
            }
        }

        // Simulation step (live match OR deterministic Replay playback!)
        if self.replay_playback.is_none() && !self.pending_cmds.is_empty() {
            self.world.apply_commands(&self.pending_cmds, &self.registry);
            self.pending_cmds.clear();
        } else if self.replay_playback.is_some() {
            self.pending_cmds.clear();
        }
        let sim_active = self.screen == AppScreen::MainMenu
            || (self.screen == AppScreen::InGame && !self.paused && !self.menu_state.pause_open);
        if sim_active {
            self.sim_accum += dt * self.sim_speed;
            let max_steps = if self.replay_playback.is_some() { 16 } else { 4 };
            let mut steps = 0;
            while self.sim_accum >= FIXED_DT && steps < max_steps {
                if let Some(pb) = &mut self.replay_playback {
                    pb.step_tick(&mut self.world, &self.registry, FIXED_DT);
                } else {
                    self.world.step(&self.registry, FIXED_DT);
                }
                self.vfx.consume_events(&self.world.vfx_events, &self.registry);
                if self.screen == AppScreen::InGame {
                    self.hud_state.ingest_alerts(
                        &self.world.battle_alerts,
                        &self.registry,
                        self.local_faction(),
                        0.0,
                    );
                    if !self.world.mod_ui.pending_alerts.is_empty() {
                        let custom = std::mem::take(&mut self.world.mod_ui.pending_alerts);
                        self.hud_state
                            .ingest_custom_alerts(&custom, self.local_faction());
                    }
                    self.audio.consume_vfx_events(
                        &self.world.vfx_events,
                        &self.registry,
                        self.camera.pos,
                        self.camera.zoom,
                    );
                }
                self.sim_accum -= FIXED_DT;
                steps += 1;
            }
            self.hud_state
                .ingest_alerts(&[], &self.registry, self.local_faction(), dt);
            self.vfx.update_unit_emitters_and_trails(
                &self.world,
                &self.registry,
                &self.camera,
                self.fog_perspective,
                dt * self.sim_speed,
            );
            self.vfx.update(dt * self.sim_speed);

            // Auto-export complete Bot Developer Match Report Pack the moment a live match finishes!
            if self.replay_playback.is_none()
                && self.world.match_outcome != MatchOutcome::Ongoing
                && !self.menu_state.auto_report_exported
            {
                self.menu_state.auto_report_exported = true;
                self.export_current_match_report_pack(true);
            }
        }

        self.selected.retain(|&uid| self.world.units.resolve(uid).is_some());

        let Some(gpu) = &mut self.gpu else {
            return;
        };

        let frame = match gpu.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                return;
            }
            Err(e) => {
                log::warn!("Surface error: {e}");
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // egui UI pass
        gpu.egui_ctx.set_zoom_factor(self.settings.ui_scale);
        let raw_input = gpu.egui_state.take_egui_input(&gpu.window);
        let mut hud_actions = Vec::new();
        let mut menu_actions = Vec::new();
        let full_output = gpu.egui_ctx.run(raw_input, |ctx| match self.screen {
            AppScreen::MainMenu => {
                menu::draw_main_menu(
                    ctx,
                    &mut self.menu_state,
                    &mut self.settings,
                    &self.registry,
                    &mut menu_actions,
                );
            }
            AppScreen::MatchRoom => {
                menu::draw_match_room(ctx, &mut self.menu_state, &mut menu_actions);
            }
            AppScreen::InGame => {
                hud::draw_hud(
                    ctx,
                    &self.world,
                    &self.registry,
                    &mut self.camera,
                    &self.selected,
                    self.placing_building,
                    self.fog_perspective,
                    &self.settings,
                    self.paused,
                    self.sim_speed,
                    self.fps_smooth,
                    &mut self.hud_state,
                    &mut hud_actions,
                );
                if let Some(pb) = &self.replay_playback {
                    menu::draw_replay_bar(
                        ctx,
                        &self.world,
                        pb,
                        &mut self.paused,
                        &mut self.sim_speed,
                        &mut menu_actions,
                    );
                }
                if self.menu_state.pause_open {
                    menu::draw_pause_overlay(
                        ctx,
                        &mut self.menu_state,
                        &mut self.settings,
                        &self.registry,
                        &mut menu_actions,
                    );
                } else if self.replay_playback.is_none() {
                    menu::draw_match_over_report(
                        ctx,
                        &self.world,
                        &mut self.menu_state,
                        &mut menu_actions,
                    );
                }
            }
        });
        gpu.egui_state
            .handle_platform_output(&gpu.window, full_output.platform_output);

        let paint_jobs = gpu
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [gpu.config.width, gpu.config.height],
            pixels_per_point: full_output.pixels_per_point,
        };
        for (id, delta) in &full_output.textures_delta.set {
            gpu.egui_renderer
                .update_texture(&gpu.device, &gpu.queue, *id, delta);
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ironfront_encoder"),
            });

        gpu.egui_renderer
            .update_buffers(&gpu.device, &gpu.queue, &mut encoder, &paint_jobs, &screen_desc);

        let drag_box_world = if self.placing_building.is_none() {
            self.left_drag_start.and_then(|s| {
                if s.distance(self.mouse_screen) >= 6.0 {
                    Some((
                        self.camera.screen_to_world(s),
                        self.camera.screen_to_world(self.mouse_screen),
                    ))
                } else {
                    None
                }
            })
        } else {
            None
        };
        let grid_sz = self.settings.build_grid_size.max(8.0);
        let mut build_ghosts: Vec<(Vec2, f32, [u32; 2], bool)> = Vec::new();
        if let Some(bdef) = self.placing_building {
            let def = self.registry.get(bdef);
            let fp = def.effective_footprint_tiles(grid_sz);
            let end_w = self.camera.screen_to_world(self.mouse_screen);
            let pts = if def.requires_resource_node {
                vec![snap_building_for_def(&self.world, end_w, grid_sz, def)]
            } else if let Some(s) = self.left_drag_start {
                let start_w = self.camera.screen_to_world(s);
                compute_build_line_positions(start_w, end_w, grid_sz, fp)
            } else {
                vec![snap_building_for_def(&self.world, end_w, grid_sz, def)]
            };
            for wp in pts {
                let valid =
                    is_building_placement_valid(&self.world, &self.registry, wp, def, grid_sz);
                build_ghosts.push((wp, def.radius, fp, valid));
            }
        }

        let overlay = RenderOverlayState {
            selected_units: if self.screen == AppScreen::InGame {
                &self.selected
            } else {
                &[]
            },
            drag_box_world,
            build_ghosts: &build_ghosts,
            build_grid_size: grid_sz,
            show_health_bars: self.settings.show_health_bars,
            show_shield_rings: self.settings.show_shield_rings,
            attack_range_mode: self.settings.attack_range_mode,
            show_mount_gizmos: self.screen == AppScreen::InGame && self.hud_state.show_mount_gizmos,
            fog_perspective: if self.screen == AppScreen::InGame {
                self.fog_perspective
            } else {
                None
            },
        };

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("battlefield_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.04,
                            g: 0.08,
                            b: 0.14,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            gpu.renderer.render(
                &gpu.queue,
                &mut rpass,
                &self.camera,
                &self.world,
                &self.registry,
                &self.atlas,
                &self.vfx,
                &overlay,
                dt,
            );

            let rpass_static: &mut wgpu::RenderPass<'static> =
                unsafe { std::mem::transmute(&mut rpass) };
            gpu.egui_renderer
                .render(rpass_static, &paint_jobs, &screen_desc);
        }

        for id in &full_output.textures_delta.free {
            gpu.egui_renderer.free_texture(id);
        }

        gpu.queue.submit(Some(encoder.finish()));
        frame.present();
        gpu.window.request_redraw();

        self.handle_menu_actions(menu_actions);
        self.handle_hud_actions(hud_actions);
    }
}
fn install_cjk_fallback_font(ctx: &egui::Context) {
    let candidates = [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/msyh.ttf",
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/simsun.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "cjk_fallback".to_owned(),
                egui::FontData::from_owned(bytes).into(),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("cjk_fallback".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("cjk_fallback".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}

