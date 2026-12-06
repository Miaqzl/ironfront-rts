use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Mouse pan behavior preference (user-configurable in Settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MousePanMode {
    /// Default: Short right-click = Move/Attack; Hold & drag right-click = Pan camera smoothly!
    #[default]
    RightDragPan,
    /// Classic PC RTS: Middle-mouse drag pans camera; Right-click always issues commands.
    MiddleDragPan,
    /// Both Right-drag and Middle-drag pan camera.
    BothDragPan,
}

/// When to display unit weapon & point-defense range circles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AttackRangeMode {
    /// Default: Show range ring when exactly 1 unit/building is selected.
    #[default]
    SingleSelected,
    /// Show range rings for all selected units.
    AllSelected,
    /// Never show range rings.
    Never,
}

/// Corner / layout anchor for HUD panels (Minimap & Command Panel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HudAnchor {
    #[default]
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
    FreeDrag,
}

/// Frame pacing & GPU power-saving mode (prevents 3500 FPS GPU burn!).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FrameRateMode {
    #[default]
    Vsync,
    Cap60,
    Cap120,
    Unlimited,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserSettings {
    #[serde(default)]
    pub mouse_pan_mode: MousePanMode,
    #[serde(default)]
    pub attack_range_mode: AttackRangeMode,
    #[serde(default)]
    pub frame_rate_mode: FrameRateMode,
    #[serde(default = "default_true")]
    pub background_throttle: bool,
    #[serde(default = "default_minimap_anchor")]
    pub minimap_anchor: HudAnchor,
    #[serde(default = "default_minimap_size")]
    pub minimap_size: f32,
    #[serde(default = "default_cmd_anchor")]
    pub command_panel_anchor: HudAnchor,
    #[serde(default = "default_pan_speed")]
    pub camera_pan_speed: f32,
    #[serde(default = "default_vol")]
    pub master_volume: f32,
    #[serde(default = "default_sfx_vol")]
    pub sfx_volume: f32,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default = "default_true")]
    pub show_health_bars: bool,
    #[serde(default = "default_true")]
    pub show_shield_rings: bool,
    #[serde(default = "default_true")]
    pub fog_of_war_enabled: bool,
    /// OCD-friendly build placement grid snapping!
    #[serde(default = "default_true")]
    pub build_grid_snap: bool,
    #[serde(default = "default_build_grid")]
    pub build_grid_size: f32,

    // Rebindable hotkey labels (stored as winit KeyCode names, e.g. "KeyW", "KeyQ")
    #[serde(default = "default_key_up")]
    pub key_pan_up: String,
    #[serde(default = "default_key_down")]
    pub key_pan_down: String,
    #[serde(default = "default_key_left")]
    pub key_pan_left: String,
    #[serde(default = "default_key_right")]
    pub key_pan_right: String,
    #[serde(default = "default_key_amove")]
    pub key_attack_move: String,
    #[serde(default = "default_key_stop")]
    pub key_stop: String,
}

fn default_minimap_anchor() -> HudAnchor { HudAnchor::TopRight }
fn default_minimap_size() -> f32 { 200.0 }
fn default_cmd_anchor() -> HudAnchor { HudAnchor::TopRight }
fn default_pan_speed() -> f32 { 760.0 }
fn default_vol() -> f32 { 0.75 }
fn default_sfx_vol() -> f32 { 0.85 }
fn default_ui_scale() -> f32 { 1.0 }
fn default_build_grid() -> f32 { 32.0 }
fn default_true() -> bool { true }
fn default_key_up() -> String { "KeyW".into() }
fn default_key_down() -> String { "KeyS".into() }
fn default_key_left() -> String { "KeyA".into() }
fn default_key_right() -> String { "KeyD".into() }
fn default_key_amove() -> String { "KeyQ".into() }
fn default_key_stop() -> String { "KeyX".into() }

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            mouse_pan_mode: MousePanMode::RightDragPan,
            attack_range_mode: AttackRangeMode::SingleSelected,
            frame_rate_mode: FrameRateMode::Vsync,
            background_throttle: true,
            minimap_anchor: HudAnchor::BottomLeft,
            minimap_size: 200.0,
            command_panel_anchor: HudAnchor::BottomRight,
            camera_pan_speed: default_pan_speed(),
            master_volume: default_vol(),
            sfx_volume: default_sfx_vol(),
            ui_scale: default_ui_scale(),
            show_health_bars: true,
            show_shield_rings: true,
            fog_of_war_enabled: true,
            build_grid_snap: true,
            build_grid_size: default_build_grid(),
            key_pan_up: default_key_up(),
            key_pan_down: default_key_down(),
            key_pan_left: default_key_left(),
            key_pan_right: default_key_right(),
            key_attack_move: default_key_amove(),
            key_stop: default_key_stop(),
        }
    }
}

impl UserSettings {
    pub fn load_or_default(path: &Path) -> Self {
        if let Ok(text) = fs::read_to_string(path) {
            if let Ok(parsed) = toml::from_str(&text) {
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, text).map_err(|e| e.to_string())
    }
}
