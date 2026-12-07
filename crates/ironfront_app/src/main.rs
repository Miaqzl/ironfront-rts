mod hud;
mod menu;
mod placement;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;
use ironfront_assets::SpriteAtlas;
use ironfront_audio::{AudioEngine, SfxKind};
use ironfront_core::{FactionId, MapGenConfig, SimCommand, UnitDefId, UnitId, MAX_FACTIONS};
use ironfront_data::{DataRegistry, FrameRateMode, MousePanMode, UserSettings};
use ironfront_render::{Camera2D, RenderOverlayState, VfxSystem, WorldRenderer};
use ironfront_sim::{
    export_match_report_pack, load_replay_file, load_save_file, save_game_to_dir,
    save_replay_to_dir, BotController, BotProfile, BuiltinTacticalBot, ExternalProcessBot,
    MatchOutcome, ReplayInitConfig, ReplayPlayback, SimWorld,
};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::hud::{HudAction, HudState};
use crate::menu::{AppScreen, MenuAction, MenuState, MenuSubPanel, RebindTarget};
use crate::placement::{
    compute_build_line_positions, is_building_placement_valid, snap_building_for_def,
};

const FIXED_DT: f32 = 1.0 / 30.0;

struct GpuState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: WorldRenderer,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
}

struct IronfrontApp {
    assets_dir: PathBuf,
    settings_path: PathBuf,
    settings: UserSettings,
    registry: DataRegistry,
    atlas: SpriteAtlas,
    world: SimWorld,
    vfx: VfxSystem,
    audio: AudioEngine,
    camera: Camera2D,
    gpu: Option<GpuState>,

    screen: AppScreen,
    menu_state: MenuState,

    // Input & RTS selection state
    keys_down: HashSet<KeyCode>,
    mouse_screen: Vec2,
    left_drag_start: Option<Vec2>,
    right_press_screen: Option<Vec2>,
    right_dragged: bool,
    mid_panning: bool,
    last_pan_screen: Vec2,

    selected: Vec<UnitId>,
    control_groups: [Vec<UnitId>; 10],
    placing_building: Option<UnitDefId>,
    armed_ability: Option<String>,
    armed_mod_ui_action: Option<(String, String)>,
    attack_move_armed: bool,
    patrol_armed: bool,
    patrol_placed_any: bool,
    last_click_time: Instant,
    last_clicked_def: Option<UnitDefId>,
    last_right_tap_time: Instant,
    last_right_tap_pos: Vec2,
    fog_perspective: Option<FactionId>,

    // Timing & simulation loop
    window_focused: bool,
    paused: bool,
    sim_speed: f32,
    sim_accum: f32,
    last_frame: Instant,
    fps_smooth: f32,
    pending_cmds: Vec<SimCommand>,
    replay_playback: Option<ReplayPlayback>,
    hud_state: HudState,
    should_exit: bool,
}

impl IronfrontApp {
    fn new(assets_dir: PathBuf) -> Result<Self, String> {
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

    fn init_gpu(&mut self, event_loop: &ActiveEventLoop) {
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

    fn rebuild_renderer_if_ready(&mut self) {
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

    fn start_new_skirmish(
        &mut self,
        map_cfg: MapGenConfig,
        starting_credits: f32,
        economy_multiplier: f32,
        shared_ally_vision: bool,
        shared_ally_control: bool,
        starting_force: ironfront_core::StartingForcePreset,
        fog_enabled: bool,
        slots: &[(FactionId, u8, BotProfile, String, Option<PathBuf>)],
    ) {
        self.world = SimWorld::new_with_config(map_cfg.clone());
        self.world.shared_ally_vision = shared_ally_vision;
        self.world.shared_ally_control = shared_ally_control;
        self.world.economy_multiplier = economy_multiplier;
        self.world.faction_credits = [starting_credits; MAX_FACTIONS];
        for i in 0..MAX_FACTIONS {
            self.world.set_bot(FactionId(i as u8), None);
        }
        let mut active_teams = Vec::new();
        let mut slot_bots = Vec::new();
        let mut p0_is_human = false;
        for (fac, team, profile, script, cwd) in slots {
            if *fac == FactionId::PLAYER && *profile == BotProfile::Human {
                p0_is_human = true;
            }
            self.world
                .set_bot(*fac, make_bot(*profile, script, cwd.as_deref()));
            active_teams.push((*fac, *team));
            slot_bots.push((*fac, *profile, script.clone(), cwd.clone()));
        }
        let human_fac = if p0_is_human {
            Some(FactionId::PLAYER)
        } else {
            None
        };
        self.world.init_config = ReplayInitConfig {
            map_cfg,
            starting_credits,
            economy_multiplier,
            shared_ally_vision,
            shared_ally_control,
            starting_force,
            human_faction: human_fac,
            active_factions: active_teams.clone(),
            slot_bots,
        };
        self.world.record_replay = true;
        self.replay_playback = None;
        self.world.setup_match_with_preset(
            &self.registry,
            &active_teams,
            starting_force,
            human_fac,
        );

        self.vfx = VfxSystem::new(24_000, 32_000);
        self.selected.clear();
        self.placing_building = None;
        self.attack_move_armed = false;
        self.patrol_armed = false;
        self.patrol_placed_any = false;
        self.paused = false;
        self.menu_state.pause_open = false;
        self.menu_state.match_end_dismissed = false;
        self.menu_state.report_open = false;
        self.menu_state.last_report_dir = None;
        self.menu_state.last_report_html = None;
        self.menu_state.auto_report_exported = false;
        self.menu_state.sub_panel = MenuSubPanel::None;
        self.screen = AppScreen::InGame;
        self.fog_perspective = if !p0_is_human || !fog_enabled {
            None
        } else {
            Some(FactionId::PLAYER)
        };
        self.camera.pos = if p0_is_human {
            self.world.map.spawn_points[0]
        } else {
            Vec2::new(
                self.world.map.world_width() * 0.50,
                self.world.map.world_height() * 0.50,
            )
        };
        self.camera.zoom = if p0_is_human { 0.92 } else { 0.55 };
        self.rebuild_renderer_if_ready();
        self.audio.play_ui(SfxKind::OrderAck);
    }

    fn handle_left_release(&mut self) {
        let Some(start) = self.left_drag_start.take() else {
            return;
        };
        let end = self.mouse_screen;
        let world_pos = self.camera.screen_to_world(end);

        if let Some((panel_id, action_id)) = self.armed_mod_ui_action.take() {
            self.pending_cmds.push(SimCommand::ModUiAction {
                faction: FactionId::PLAYER,
                panel_id,
                action_id,
                target_pos: Some(world_pos),
            });
            self.audio.play_ui(SfxKind::OrderAck);
            return;
        }
        if let Some(ability_id) = self.armed_ability.take() {
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::CastAbility {
                    faction: FactionId::PLAYER,
                    units: self.selected.clone(),
                    ability_id,
                    target_pos: Some(world_pos),
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }

        if let Some(bdef) = self.placing_building {
            let def = self.registry.get(bdef);
            let g = self.settings.build_grid_size.max(8.0);
            let fp = def.effective_footprint_tiles(g);
            let start_world = self.camera.screen_to_world(start);
            let line_pts = if def.requires_resource_node {
                vec![snap_building_for_def(&self.world, world_pos, g, def)]
            } else {
                compute_build_line_positions(start_world, world_pos, g, fp)
            };
            let mut placed_any = false;
            for pt in line_pts {
                if is_building_placement_valid(&self.world, &self.registry, pt, def, g) {
                    self.pending_cmds.push(SimCommand::BuildStructure {
                        faction: FactionId::PLAYER,
                        builders: self.selected.clone(),
                        def_id: bdef,
                        pos: pt,
                    });
                    placed_any = true;
                }
            }
            if placed_any {
                self.audio.play_ui(SfxKind::OrderAck);
            }
            let shift_held = self.keys_down.contains(&KeyCode::ShiftLeft)
                || self.keys_down.contains(&KeyCode::ShiftRight);
            if !shift_held {
                self.placing_building = None;
            }
            return;
        }

        if self.patrol_armed {
            let shift = self.keys_down.contains(&KeyCode::ShiftLeft)
                || self.keys_down.contains(&KeyCode::ShiftRight);
            let append = shift && self.patrol_placed_any;
            self.patrol_placed_any = true;
            if !shift {
                self.patrol_armed = false;
                self.patrol_placed_any = false;
            }
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::Patrol {
                    faction: FactionId::PLAYER,
                    units: self.selected.clone(),
                    target: world_pos,
                    append,
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }

        if self.attack_move_armed {
            self.attack_move_armed = false;
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::Move {
                    faction: FactionId::PLAYER,
                    units: self.selected.clone(),
                    target: world_pos,
                    attack_move: true,
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }

        self.selected.clear();
        if start.distance(end) < 6.0 {
            let mut best: Option<(UnitId, UnitDefId, FactionId, f32)> = None;
            for idx in 0..self.world.units.len() {
                if !self.world.units.alive[idx] {
                    continue;
                }
                let u_fac = self.world.units.faction[idx];
                // Allow clicking ANY visible unit (Player, Ally, OR Enemy!) to inspect status!
                if let Some(vf) = self.fog_perspective {
                    if !self.world.is_ally(u_fac, vf)
                        && !self.world.fog.is_visible(vf, self.world.units.pos[idx])
                    {
                        continue;
                    }
                }
                let r = self.registry.get(self.world.units.def_id[idx]).radius.max(14.0);
                let d = self.world.units.pos[idx].distance(world_pos);
                if d <= r && best.map_or(true, |(_, _, _, bd)| d < bd) {
                    best = Some((
                        self.world.units.unit_id(idx),
                        self.world.units.def_id[idx],
                        u_fac,
                        d,
                    ));
                }
            }
            if let Some((uid, clicked_def, clicked_fac, _)) = best {
                let now = Instant::now();
                let is_double_click = self.last_clicked_def == Some(clicked_def)
                    && now.duration_since(self.last_click_time).as_millis() < 360;
                self.last_click_time = now;
                self.last_clicked_def = Some(clicked_def);

                if is_double_click && self.world.can_control(FactionId::PLAYER, clicked_fac) {
                    // Double-click selects all visible controllable units of the same type!
                    let (vmin, vmax) = self.camera.visible_bounds(20.0);
                    for idx in 0..self.world.units.len() {
                        if self.world.units.alive[idx]
                            && self.world.can_control(FactionId::PLAYER, self.world.units.faction[idx])
                            && self.world.units.def_id[idx] == clicked_def
                        {
                            let p = self.world.units.pos[idx];
                            if p.x >= vmin.x && p.x <= vmax.x && p.y >= vmin.y && p.y <= vmax.y {
                                self.selected.push(self.world.units.unit_id(idx));
                            }
                        }
                    }
                } else {
                    self.selected.push(uid);
                }
                self.audio.play_ui(SfxKind::UiClick);
            }
        } else {
            let wa = self.camera.screen_to_world(start);
            let wb = world_pos;
            let min_p = wa.min(wb);
            let max_p = wa.max(wb);
            let mut mobile = Vec::new();
            let mut buildings = Vec::new();
            for idx in 0..self.world.units.len() {
                if !self.world.units.alive[idx]
                    || !self.world.can_control(FactionId::PLAYER, self.world.units.faction[idx])
                {
                    continue;
                }
                let p = self.world.units.pos[idx];
                if p.x >= min_p.x && p.x <= max_p.x && p.y >= min_p.y && p.y <= max_p.y {
                    let uid = self.world.units.unit_id(idx);
                    if self.registry.get(self.world.units.def_id[idx]).is_building {
                        buildings.push(uid);
                    } else {
                        mobile.push(uid);
                    }
                }
            }
            self.selected = if !mobile.is_empty() { mobile } else { buildings };
            if !self.selected.is_empty() {
                self.audio.play_ui(SfxKind::UiClick);
            }
        }
    }

    fn handle_right_tap(&mut self) {
        if self.placing_building.is_some() {
            self.placing_building = None;
            return;
        }
        self.attack_move_armed = false;
        self.patrol_armed = false;
        self.patrol_placed_any = false;
        if self.selected.is_empty() {
            return;
        }

        let world_pos = self.camera.screen_to_world(self.mouse_screen);

        let mut clicked_enemy = None;
        for idx in 0..self.world.units.len() {
            if !self.world.units.alive[idx]
                || !self.world.is_enemy(self.world.units.faction[idx], FactionId::PLAYER)
            {
                continue;
            }
            let r = self.registry.get(self.world.units.def_id[idx]).radius + 10.0;
            if self.world.units.pos[idx].distance(world_pos) <= r {
                clicked_enemy = Some(self.world.units.unit_id(idx));
                break;
            }
        }

        let now = Instant::now();
        let is_double_right = now.duration_since(self.last_right_tap_time).as_millis() < 380
            && self.mouse_screen.distance(self.last_right_tap_pos) < 28.0;
        self.last_right_tap_time = now;
        self.last_right_tap_pos = self.mouse_screen;

        if let Some(target) = clicked_enemy {
            self.pending_cmds.push(SimCommand::AttackTarget {
                faction: FactionId::PLAYER,
                units: self.selected.clone(),
                target,
            });
        } else {
            let march_attack = is_double_right
                || self.keys_down.contains(&KeyCode::ShiftLeft)
                || self.keys_down.contains(&KeyCode::ShiftRight);
            self.pending_cmds.push(SimCommand::Move {
                faction: FactionId::PLAYER,
                units: self.selected.clone(),
                target: world_pos,
                attack_move: march_attack,
            });
        }
        self.audio.play_ui(SfxKind::OrderAck);
    }

    fn update_and_render(&mut self, event_loop: &ActiveEventLoop) {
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
                        FactionId::PLAYER,
                        0.0,
                    );
                    if !self.world.mod_ui.pending_alerts.is_empty() {
                        let custom = std::mem::take(&mut self.world.mod_ui.pending_alerts);
                        self.hud_state
                            .ingest_custom_alerts(&custom, FactionId::PLAYER);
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
                .ingest_alerts(&[], &self.registry, FactionId::PLAYER, dt);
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

        // Apply Menu Actions
        for action in menu_actions {
            match action {
                MenuAction::OpenMatchRoom => {
                    self.screen = AppScreen::MatchRoom;
                    self.menu_state.preview_dirty = true;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::StartSkirmish {
                    map_cfg,
                    starting_credits,
                    economy_multiplier,
                    shared_ally_vision,
                    shared_ally_control,
                    starting_force,
                    fog_enabled,
                    slots,
                } => self.start_new_skirmish(
                    map_cfg,
                    starting_credits,
                    economy_multiplier,
                    shared_ally_vision,
                    shared_ally_control,
                    starting_force,
                    fog_enabled,
                    &slots,
                ),
                MenuAction::ContinueSpectating => {
                    // Security guard: ONLY unlock God View if player is actually defeated or match ended!
                    if self.world.match_outcome != ironfront_sim::MatchOutcome::Ongoing {
                        self.fog_perspective = None;
                    }
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::RestartMatch => {
                    let mut active_slots = Vec::new();
                    for i in 0..MAX_FACTIONS {
                        if self.menu_state.slots[i].active {
                            active_slots.push((
                                FactionId(i as u8),
                                self.menu_state.slots[i].team,
                                self.menu_state.slots[i].profile,
                                self.menu_state.slots[i].script_cmd.clone(),
                                self.menu_state.slots[i].script_cwd.clone(),
                            ));
                        }
                    }
                    if active_slots.len() >= 2 {
                        let map_cfg = self.menu_state.map_cfg.clone();
                        let credits = self.menu_state.skirmish_credits;
                        let econ = self.menu_state.economy_multiplier;
                        let sav = self.menu_state.shared_ally_vision;
                        let sac = self.menu_state.shared_ally_control;
                        let sf = self.menu_state.starting_force;
                        let fog = self.menu_state.match_fog_enabled;
                        self.start_new_skirmish(map_cfg, credits, econ, sav, sac, sf, fog, &active_slots);
                    }
                }
                MenuAction::SaveGame(name) => {
                    let sg = self.world.to_save_game(name);
                    match save_game_to_dir(Path::new("saves"), &sg) {
                        Ok(p) => {
                            self.menu_state.status_toast =
                                Some(format!("✅ 存档成功: {}", p.display()));
                            self.menu_state.refresh_saves_and_replays();
                        }
                        Err(e) => {
                            self.menu_state.status_toast = Some(format!("❌ 存档失败: {e}"));
                        }
                    }
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::LoadGame(path) => match load_save_file(&path) {
                    Ok(save) => {
                        let slot_bots = save.init.slot_bots.clone();
                        let human_fac = save.human_faction;
                        self.world = SimWorld::from_save_game(save);
                        for (fac, prof, cmd, cwd) in &slot_bots {
                            self.world
                                .set_bot(*fac, make_bot(*prof, cmd, cwd.as_deref()));
                        }
                        self.replay_playback = None;
                        self.vfx = VfxSystem::new(24_000, 32_000);
                        self.selected.clear();
                        self.placing_building = None;
                        self.paused = false;
                        self.sim_speed = 1.0;
                        self.menu_state.pause_open = false;
                        self.menu_state.sub_panel = MenuSubPanel::None;
                        self.menu_state.match_end_dismissed = false;
                        self.menu_state.report_open = false;
                        self.menu_state.last_report_dir = None;
                        self.menu_state.last_report_html = None;
                        self.menu_state.auto_report_exported = false;
                        self.screen = AppScreen::InGame;
                        self.fog_perspective = human_fac;
                        self.camera.pos = if human_fac.is_some() {
                            self.world.map.spawn_points[0]
                        } else {
                            Vec2::new(
                                self.world.map.world_width() * 0.5,
                                self.world.map.world_height() * 0.5,
                            )
                        };
                        self.rebuild_renderer_if_ready();
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                    Err(e) => {
                        self.menu_state.status_toast = Some(format!("❌ 读档失败: {e}"));
                    }
                },
                MenuAction::DeleteSave(path) => {
                    let _ = std::fs::remove_file(&path);
                    self.menu_state.refresh_saves_and_replays();
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::SaveReplay(name) => {
                    let rep = self.world.to_replay_file(name);
                    match save_replay_to_dir(Path::new("replays"), &rep) {
                        Ok(p) => {
                            self.menu_state.status_toast =
                                Some(format!("✅ 录像已保存: {}", p.display()));
                            self.menu_state.refresh_saves_and_replays();
                        }
                        Err(e) => {
                            self.menu_state.status_toast = Some(format!("❌ 保存录像失败: {e}"));
                        }
                    }
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::ExportReportPack => {
                    self.export_current_match_report_pack(false);
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::OpenPath(path) => {
                    open_path_in_os(&path);
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::WatchReplay(path) => match load_replay_file(&path) {
                    Ok(rep) => {
                        let (pb, world) = ReplayPlayback::start(rep, &self.registry);
                        self.world = world;
                        self.replay_playback = Some(pb);
                        self.vfx = VfxSystem::new(24_000, 32_000);
                        self.selected.clear();
                        self.placing_building = None;
                        self.paused = false;
                        self.sim_speed = 2.0;
                        self.menu_state.pause_open = false;
                        self.menu_state.sub_panel = MenuSubPanel::None;
                        self.menu_state.report_open = false;
                        self.screen = AppScreen::InGame;
                        self.fog_perspective = None; // God view by default in Replay Theater!
                        self.camera.pos = Vec2::new(
                            self.world.map.world_width() * 0.5,
                            self.world.map.world_height() * 0.5,
                        );
                        self.camera.zoom = 0.58;
                        self.rebuild_renderer_if_ready();
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                    Err(e) => {
                        self.menu_state.status_toast = Some(format!("❌ 加载录像失败: {e}"));
                    }
                },
                MenuAction::DeleteReplay(path) => {
                    let _ = std::fs::remove_file(&path);
                    self.menu_state.refresh_saves_and_replays();
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::ExitReplay => {
                    self.replay_playback = None;
                    self.sim_speed = 1.0;
                    self.paused = false;
                    self.screen = AppScreen::MainMenu;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::ResumeGame => {
                    self.menu_state.pause_open = false;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::ReturnToMainMenu => {
                    self.screen = AppScreen::MainMenu;
                    self.menu_state.pause_open = false;
                    self.selected.clear();
                    self.audio.play_ui(SfxKind::UiClick);
                }
                MenuAction::SaveSettings => {
                    self.audio.master_volume = self.settings.master_volume;
                    self.audio.sfx_volume = self.settings.sfx_volume;
                    if let Some(gpu) = &mut self.gpu {
                        gpu.config.present_mode = match self.settings.frame_rate_mode {
                            FrameRateMode::Vsync => wgpu::PresentMode::AutoVsync,
                            _ => wgpu::PresentMode::AutoNoVsync,
                        };
                        gpu.surface.configure(&gpu.device, &gpu.config);
                    }
                    let _ = self.settings.save(&self.settings_path);
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                MenuAction::ReloadData => {
                    self.reload_all_mods_and_assets();
                }
                MenuAction::ExitApp => self.should_exit = true,
            }
        }

        // Apply In-Game HUD Actions
        for action in hud_actions {
            match action {
                HudAction::TogglePause => self.paused = !self.paused,
                HudAction::OpenMenu => {
                    self.menu_state.pause_open = !self.menu_state.pause_open;
                    self.menu_state.sub_panel = MenuSubPanel::None;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::OpenBattleReport => {
                    self.menu_state.report_open = !self.menu_state.report_open;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::ToggleMountGizmos => {
                    self.hud_state.show_mount_gizmos = !self.hud_state.show_mount_gizmos;
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::HotReloadAssets => {
                    self.reload_all_mods_and_assets();
                }
                HudAction::SetSpeed(s) => self.sim_speed = s,
                HudAction::CycleFogPerspective => {
                    self.fog_perspective = match self.fog_perspective {
                        Some(f) if f == FactionId::PLAYER => None,
                        None => Some(FactionId::ENEMY),
                        Some(_) => Some(FactionId::PLAYER),
                    };
                }
                HudAction::ArmPatrol => {
                    if !self.selected.is_empty() {
                        self.patrol_armed = true;
                        self.patrol_placed_any = false;
                        self.attack_move_armed = false;
                    }
                }
                HudAction::HoldPosition => {
                    if !self.selected.is_empty() {
                        self.pending_cmds.push(SimCommand::HoldPosition {
                            faction: FactionId::PLAYER,
                            units: self.selected.clone(),
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::ArmAttackMove => {
                    if !self.selected.is_empty() {
                        self.attack_move_armed = true;
                        self.patrol_armed = false;
                        self.patrol_placed_any = false;
                    }
                }
                HudAction::StopUnits => {
                    if !self.selected.is_empty() {
                        self.pending_cmds.push(SimCommand::Stop {
                            faction: FactionId::PLAYER,
                            units: self.selected.clone(),
                        });
                        self.audio.play_ui(SfxKind::UiClick);
                    }
                }
                HudAction::QueueUnitMulti { def_id, count } => {
                    // Load-balanced production across ALL selected capable factories (shortest queue first!)
                    let mut factories: Vec<(UnitId, usize)> = self
                        .selected
                        .iter()
                        .filter_map(|&uid| {
                            let idx = self.world.units.resolve(uid)?;
                            if !self
                                .world
                                .can_control(FactionId::PLAYER, self.world.units.faction[idx])
                                || self.world.units.build_completion[idx] < 0.99
                            {
                                return None;
                            }
                            let fdef_id = self.world.units.def_id[idx];
                            if !self.registry.producible_ids(fdef_id).contains(&def_id) {
                                return None;
                            }
                            Some((uid, self.world.units.build_queue[idx].len()))
                        })
                        .collect();
                    if !factories.is_empty() {
                        for _ in 0..count {
                            if let Some(best) = factories.iter_mut().min_by_key(|(_, q)| *q) {
                                best.1 += 1;
                                self.pending_cmds.push(SimCommand::QueueProduction {
                                    faction: FactionId::PLAYER,
                                    factory: best.0,
                                    def_id,
                                    count: 1,
                                });
                            }
                        }
                        self.audio.play_ui(SfxKind::UiClick);
                    }
                }
                HudAction::CancelUnitMulti { def_id } => {
                    // Cancel 1 queued unit from the selected factory with the longest queue of `def_id` (100% refund!)
                    let best_factory = self
                        .selected
                        .iter()
                        .filter_map(|&uid| {
                            let idx = self.world.units.resolve(uid)?;
                            if !self
                                .world
                                .can_control(FactionId::PLAYER, self.world.units.faction[idx])
                            {
                                return None;
                            }
                            let cnt = self.world.units.build_queue[idx]
                                .iter()
                                .filter(|&&q| q == def_id)
                                .count();
                            (cnt > 0).then_some((uid, cnt))
                        })
                        .max_by_key(|(_, cnt)| *cnt)
                        .map(|(uid, _)| uid);
                    if let Some(factory) = best_factory {
                        self.pending_cmds.push(SimCommand::CancelProduction {
                            faction: FactionId::PLAYER,
                            factory,
                            def_id,
                        });
                        self.audio.play_ui(SfxKind::UiClick);
                    }
                }
                HudAction::SellSelectedBuildings => {
                    let blds: Vec<UnitId> = self
                        .selected
                        .iter()
                        .copied()
                        .filter(|&uid| {
                            self.world.units.resolve(uid).is_some_and(|idx| {
                                self.world
                                    .can_control(FactionId::PLAYER, self.world.units.faction[idx])
                                    && self.registry.get(self.world.units.def_id[idx]).is_building
                            })
                        })
                        .collect();
                    if !blds.is_empty() {
                        self.pending_cmds.push(SimCommand::SellBuilding {
                            faction: FactionId::PLAYER,
                            buildings: blds,
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::JumpCameraTo(target_pos) => {
                    self.camera.pos = target_pos;
                    self.camera
                        .clamp_to_world(self.world.map.world_width(), self.world.map.world_height());
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::CastAbility {
                    ability_id,
                    point_target,
                } => {
                    if point_target {
                        self.armed_ability = Some(ability_id);
                        self.armed_mod_ui_action = None;
                        self.placing_building = None;
                        self.audio.play_ui(SfxKind::UiClick);
                    } else if !self.selected.is_empty() {
                        self.pending_cmds.push(SimCommand::CastAbility {
                            faction: FactionId::PLAYER,
                            units: self.selected.clone(),
                            ability_id,
                            target_pos: None,
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::ModUiAction {
                    panel_id,
                    action_id,
                    point_target,
                } => {
                    if point_target {
                        self.armed_mod_ui_action = Some((panel_id, action_id));
                        self.armed_ability = None;
                        self.placing_building = None;
                        self.audio.play_ui(SfxKind::UiClick);
                    } else {
                        self.pending_cmds.push(SimCommand::ModUiAction {
                            faction: FactionId::PLAYER,
                            panel_id,
                            action_id,
                            target_pos: None,
                        });
                        self.audio.play_ui(SfxKind::OrderAck);
                    }
                }
                HudAction::StartPlaceBuilding(def_id) => {
                    self.placing_building = Some(def_id);
                    self.audio.play_ui(SfxKind::UiClick);
                }
                HudAction::SpawnStressWave(per_side) => {
                    let ww = self.world.map.world_width();
                    let wh = self.world.map.world_height();
                    self.pending_cmds.push(SimCommand::SpawnStressArmy {
                        faction: FactionId::PLAYER,
                        center: Vec2::new(ww * 0.30, wh * 0.30),
                        count: per_side,
                        spread: 950.0,
                    });
                    self.pending_cmds.push(SimCommand::SpawnStressArmy {
                        faction: FactionId::ENEMY,
                        center: Vec2::new(ww * 0.70, wh * 0.70),
                        count: per_side,
                        spread: 950.0,
                    });
                    self.audio.play_ui(SfxKind::OrderAck);
                }
                HudAction::ResetBattle => {
                    let map_cfg = self.menu_state.map_cfg.clone();
                    let cred = self.menu_state.skirmish_credits;
                    let econ = self.menu_state.economy_multiplier;
                    let shared = self.menu_state.shared_ally_vision;
                    let shared_ctrl = self.menu_state.shared_ally_control;
                    let sf = self.menu_state.starting_force;
                    let fog_on = self.menu_state.match_fog_enabled;
                    let mut slots = Vec::new();
                    for i in 0..MAX_FACTIONS {
                        if self.menu_state.slots[i].active {
                            slots.push((
                                FactionId(i as u8),
                                self.menu_state.slots[i].team,
                                self.menu_state.slots[i].profile,
                                self.menu_state.slots[i].script_cmd.clone(),
                                self.menu_state.slots[i].script_cwd.clone(),
                            ));
                        }
                    }
                    self.start_new_skirmish(map_cfg, cred, econ, shared, shared_ctrl, sf, fog_on, &slots);
                }
            }
        }
    }

    fn reload_all_mods_and_assets(&mut self) {
        let mods_dir = PathBuf::from("mods");
        match DataRegistry::load_with_mods(&self.assets_dir, &mods_dir) {
            Ok(reg) => {
                self.registry = reg;
                self.world.init_mod_runtime(&self.registry);
                if let Some(gpu) = &self.gpu {
                    menu::apply_military_theme(&gpu.egui_ctx, &self.registry.ui_theme);
                }
            }
            Err(e) => {
                log::error!("Failed reloading mods/assets: {e}");
                self.menu_state.status_toast = Some(format!("❌ Mod 加载错误: {e}"));
                return;
            }
        }
        if let Ok(atl) =
            SpriteAtlas::build_or_load_with_mods(&self.assets_dir, &self.registry.mod_asset_roots)
        {
            self.atlas = atl;
            self.rebuild_renderer_if_ready();
        }
        self.audio
            .reload_from_dirs(&self.assets_dir, &self.registry.mod_asset_roots);
        self.menu_state.refresh_mods();
        self.menu_state.status_toast = Some(format!(
            "✅ 已重载 {} 单位 | {} 资源 | {} 自定义面板 | {} 脚本",
            self.registry.len(),
            self.registry.resources.len(),
            self.registry.ui_panels.len(),
            self.registry.scripts.len()
        ));
        self.audio.play_ui(SfxKind::OrderAck);
    }

    fn export_current_match_report_pack(&mut self, auto_triggered: bool) {
        let map_tag = format!("{:?}", self.world.init_config.map_cfg.preset);
        let match_name = if auto_triggered {
            format!("match_{map_tag}")
        } else {
            format!("snapshot_{map_tag}")
        };
        match export_match_report_pack(
            Path::new("match_reports"),
            &self.world,
            &self.registry,
            &match_name,
        ) {
            Ok(pack) => {
                // Also mirror the replay into `replays/` on match completion so Replay Theater sees it immediately!
                if auto_triggered {
                    let rep = self.world.to_replay_file(&match_name);
                    let _ = save_replay_to_dir(Path::new("replays"), &rep);
                    self.menu_state.refresh_saves_and_replays();
                }
                log::info!("Exported Match Report Pack to {}", pack.dir.display());
                self.menu_state.status_toast = Some(format!(
                    "✅ 对局战报包已导出: {}",
                    pack.dir.display()
                ));
                self.menu_state.last_report_dir = Some(pack.dir);
                self.menu_state.last_report_html = Some(pack.html_report_path);
            }
            Err(e) => {
                log::error!("Failed exporting Match Report Pack: {e}");
                self.menu_state.status_toast = Some(format!("❌ 战报包导出失败: {e}"));
            }
        }
    }

    fn is_action_key_down(&self, name: &str) -> bool {
        self.keys_down.iter().any(|k| format!("{k:?}") == name)
    }

    fn handle_hotkey(&mut self, code: KeyCode) {
        // Handle key rebinding in Settings panel
        if let Some(target) = self.menu_state.rebinding {
            if code == KeyCode::Escape {
                self.menu_state.rebinding = None;
                return;
            }
            let key_name = format!("{code:?}");
            match target {
                RebindTarget::PanUp => self.settings.key_pan_up = key_name,
                RebindTarget::PanDown => self.settings.key_pan_down = key_name,
                RebindTarget::PanLeft => self.settings.key_pan_left = key_name,
                RebindTarget::PanRight => self.settings.key_pan_right = key_name,
                RebindTarget::AttackMove => self.settings.key_attack_move = key_name,
                RebindTarget::Stop => self.settings.key_stop = key_name,
            }
            self.menu_state.rebinding = None;
            self.audio.play_ui(SfxKind::UiClick);
            return;
        }

        if self.screen == AppScreen::MainMenu {
            if code == KeyCode::Escape {
                self.menu_state.sub_panel = MenuSubPanel::None;
            }
            return;
        }

        if code == KeyCode::F9 && self.screen == AppScreen::InGame {
            self.hud_state.show_mount_gizmos = !self.hud_state.show_mount_gizmos;
            self.audio.play_ui(SfxKind::UiClick);
            return;
        }
        if code == KeyCode::Tab && self.screen == AppScreen::InGame {
            if let Some(pos) = self.hud_state.last_alert_pos {
                self.camera.pos = pos;
                self.camera
                    .clamp_to_world(self.world.map.world_width(), self.world.map.world_height());
                self.audio.play_ui(SfxKind::UiClick);
            }
            return;
        }
        if code == KeyCode::Delete && self.screen == AppScreen::InGame && !self.menu_state.pause_open {
            let blds: Vec<UnitId> = self
                .selected
                .iter()
                .copied()
                .filter(|&uid| {
                    self.world.units.resolve(uid).is_some_and(|idx| {
                        self.world
                            .can_control(FactionId::PLAYER, self.world.units.faction[idx])
                            && self.registry.get(self.world.units.def_id[idx]).is_building
                    })
                })
                .collect();
            if !blds.is_empty() {
                self.pending_cmds.push(SimCommand::SellBuilding {
                    faction: FactionId::PLAYER,
                    buildings: blds,
                });
                self.audio.play_ui(SfxKind::OrderAck);
            }
            return;
        }
        if code == KeyCode::Escape {
            if self.placing_building.is_some()
                || self.attack_move_armed
                || self.armed_ability.is_some()
                || self.armed_mod_ui_action.is_some()
            {
                self.placing_building = None;
                self.attack_move_armed = false;
                self.armed_ability = None;
                self.armed_mod_ui_action = None;
            } else if self.menu_state.sub_panel != MenuSubPanel::None {
                self.menu_state.sub_panel = MenuSubPanel::None;
            } else {
                self.menu_state.pause_open = !self.menu_state.pause_open;
            }
            return;
        }

        if self.menu_state.pause_open {
            return;
        }

        let ctrl = self.keys_down.contains(&KeyCode::ControlLeft)
            || self.keys_down.contains(&KeyCode::ControlRight);
        let code_name = format!("{code:?}");

        if code == KeyCode::Space {
            self.paused = !self.paused;
        } else if code == KeyCode::KeyP {
            if !self.selected.is_empty() {
                self.patrol_armed = true;
                self.patrol_placed_any = false;
                self.attack_move_armed = false;
            }
        } else if code == KeyCode::KeyH {
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::HoldPosition {
                    faction: FactionId::PLAYER,
                    units: self.selected.clone(),
                });
            }
        } else if code_name == self.settings.key_attack_move {
            if !self.selected.is_empty() {
                self.attack_move_armed = true;
            }
        } else if code_name == self.settings.key_stop {
            if !self.selected.is_empty() {
                self.pending_cmds.push(SimCommand::Stop {
                    faction: FactionId::PLAYER,
                    units: self.selected.clone(),
                });
            }
        } else if matches!(
            code,
            KeyCode::Digit1
                | KeyCode::Digit2
                | KeyCode::Digit3
                | KeyCode::Digit4
                | KeyCode::Digit5
                | KeyCode::Digit6
                | KeyCode::Digit7
                | KeyCode::Digit8
                | KeyCode::Digit9
        ) {
            let g = match code {
                KeyCode::Digit1 => 1,
                KeyCode::Digit2 => 2,
                KeyCode::Digit3 => 3,
                KeyCode::Digit4 => 4,
                KeyCode::Digit5 => 5,
                KeyCode::Digit6 => 6,
                KeyCode::Digit7 => 7,
                KeyCode::Digit8 => 8,
                _ => 9,
            };
            if ctrl {
                self.control_groups[g] = self.selected.clone();
            } else {
                self.selected = self.control_groups[g].clone();
            }
        }
    }
}

impl ApplicationHandler for IronfrontApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_none() {
            self.init_gpu(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let mut egui_consumed = false;
        if let Some(gpu) = &mut self.gpu {
            let resp = gpu.egui_state.on_window_event(&gpu.window, &event);
            egui_consumed = resp.consumed;
        }

        let in_game_interactive =
            self.screen == AppScreen::InGame && !self.menu_state.pause_open;

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
            }
            WindowEvent::Resized(new_size) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.config.width = new_size.width.max(1);
                    gpu.config.height = new_size.height.max(1);
                    gpu.surface.configure(&gpu.device, &gpu.config);
                }
                self.camera
                    .resize(new_size.width as f32, new_size.height as f32);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = Vec2::new(position.x as f32, position.y as f32);
                if in_game_interactive {
                    let allow_right_pan = matches!(
                        self.settings.mouse_pan_mode,
                        MousePanMode::RightDragPan | MousePanMode::BothDragPan
                    );
                    if allow_right_pan {
                        if let Some(start) = self.right_press_screen {
                            if self.right_dragged || start.distance(p) > 6.0 {
                                self.right_dragged = true;
                                let delta = (p - self.last_pan_screen) / self.camera.zoom;
                                self.camera.pos -= delta;
                                self.camera.clamp_to_world(
                                    self.world.map.world_width(),
                                    self.world.map.world_height(),
                                );
                                self.last_pan_screen = p;
                            }
                        }
                    }
                    if self.mid_panning {
                        let delta = (p - self.last_pan_screen) / self.camera.zoom;
                        self.camera.pos -= delta;
                        self.camera.clamp_to_world(
                            self.world.map.world_width(),
                            self.world.map.world_height(),
                        );
                        self.last_pan_screen = p;
                    }
                }
                self.mouse_screen = p;
            }
            WindowEvent::MouseWheel { delta, .. } if in_game_interactive && !egui_consumed => {
                let scroll_y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => (pos.y as f32) * 0.05,
                };
                let factor = if scroll_y > 0.0 { 1.14 } else { 1.0 / 1.14 };
                self.camera.zoom_at(factor, self.mouse_screen);
            }
            WindowEvent::MouseInput { state, button, .. }
                if in_game_interactive && !egui_consumed =>
            {
                match button {
                    MouseButton::Left => match state {
                        ElementState::Pressed => self.left_drag_start = Some(self.mouse_screen),
                        ElementState::Released => self.handle_left_release(),
                    },
                    MouseButton::Right => match state {
                        ElementState::Pressed => {
                            self.right_press_screen = Some(self.mouse_screen);
                            self.right_dragged = false;
                            self.last_pan_screen = self.mouse_screen;
                        }
                        ElementState::Released => {
                            let was_drag = self.right_dragged;
                            self.right_press_screen = None;
                            self.right_dragged = false;
                            if !was_drag {
                                self.handle_right_tap();
                            }
                        }
                    },
                    MouseButton::Middle => {
                        let allow_mid = matches!(
                            self.settings.mouse_pan_mode,
                            MousePanMode::MiddleDragPan | MousePanMode::BothDragPan
                        );
                        if allow_mid {
                            match state {
                                ElementState::Pressed => {
                                    self.mid_panning = true;
                                    self.last_pan_screen = self.mouse_screen;
                                }
                                ElementState::Released => self.mid_panning = false,
                            }
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        ..
                    },
                ..
            } => match state {
                ElementState::Pressed => {
                    self.keys_down.insert(code);
                    if self.menu_state.rebinding.is_some() || !egui_consumed {
                        self.handle_hotkey(code);
                    }
                }
                ElementState::Released => {
                    self.keys_down.remove(&code);
                    // Releasing Shift after laying down patrol points cleanly disarms patrol mode
                    // so the next left-click deselects without overwriting the patrol loop!
                    if matches!(code, KeyCode::ShiftLeft | KeyCode::ShiftRight)
                        && self.patrol_armed
                        && self.patrol_placed_any
                    {
                        self.patrol_armed = false;
                        self.patrol_placed_any = false;
                    }
                }
            },
            WindowEvent::RedrawRequested => {
                self.update_and_render(event_loop);
            }
            _ => {}
        }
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

fn resolve_assets_dir() -> PathBuf {
    let local = PathBuf::from("assets");
    if local.exists() {
        return local;
    }
    let manifest_up = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    if manifest_up.exists() {
        return manifest_up;
    }
    local
}

fn open_path_in_os(path: &Path) {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(target_os = "windows")]
    {
        // Strip Windows verbatim `\\?\` prefix so Explorer & browsers accept the path cleanly.
        let s = abs.to_string_lossy();
        let clean = s.strip_prefix(r"\\?\").unwrap_or(&s);
        if abs.is_dir() {
            let _ = std::process::Command::new("explorer").arg(clean).spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", clean])
                .spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&abs).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&abs).spawn();
    }
}

fn make_bot(
    profile: BotProfile,
    script_cmd: &str,
    cwd: Option<&std::path::Path>,
) -> Option<Box<dyn BotController>> {
    match profile {
        BotProfile::Human => None,
        BotProfile::BalancedCommander
        | BotProfile::AggressiveRush
        | BotProfile::TurtleAegis => Some(Box::new(BuiltinTacticalBot::new(profile))),
        BotProfile::ExternalScript => match ExternalProcessBot::spawn_in_dir(script_cmd, cwd) {
            Ok(b) => Some(Box::new(b)),
            Err(e) => {
                log::error!("{e}; falling back to BalancedCommanderBot.");
                Some(Box::new(BuiltinTacticalBot::new(
                    BotProfile::BalancedCommander,
                )))
            }
        },
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let assets_dir = resolve_assets_dir();
    let mut app = IronfrontApp::new(assets_dir).expect("Failed to initialize Ironfront RTS");

    let event_loop = EventLoop::new().expect("Failed to create event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut app).expect("Event loop error");
}
