mod app;
mod hud;
mod menu;
mod placement;

use std::path::PathBuf;

use glam::Vec2;
use ironfront_data::MousePanMode;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::WindowId;

use crate::app::IronfrontApp;
use crate::menu::AppScreen;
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


fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    // Write any unexpected fatal panic + backtrace to `ironfront_crash.log` for instant diagnosis
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let msg = format!("=== IRONFRONT CRASH REPORT ===\n{info}\n\nBacktrace:\n{bt}\n");
        let _ = std::fs::write("ironfront_crash.log", msg);
        prev_hook(info);
    }));
    let assets_dir = resolve_assets_dir();
    let mut app = IronfrontApp::new(assets_dir).expect("Failed to initialize Ironfront RTS");

    let event_loop = EventLoop::new().expect("Failed to create event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut app).expect("Event loop error");
}
