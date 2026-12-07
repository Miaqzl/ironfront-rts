use egui::{Align2, Color32, Stroke};
use ironfront_data::{HudAnchor, UiThemeConfig};

/// Dynamic HUD color palette derived directly from ui/theme.toml (DataRegistry::ui_theme).
/// Replaces legacy hardcoded constants so Mod themes skin both menus AND the entire in-game HUD!
#[derive(Debug, Clone, Copy)]
pub struct HudPalette {
    pub bg: Color32,
    pub header: Color32,
    pub border: Color32,
    pub border_inner: Color32,
    pub card_bg: Color32,
    pub card_hover: Color32,
    pub card_queued: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub red: Color32,
    pub cyan: Color32,
    pub rounding: f32,
}

impl HudPalette {
    pub fn from_theme(t: &UiThemeConfig) -> Self {
        let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
        let border_inner = Color32::from_rgb(
            (t.border[0] as f32 * 0.62) as u8,
            (t.border[1] as f32 * 0.62) as u8,
            (t.border[2] as f32 * 0.62) as u8,
        );
        let card_queued = Color32::from_rgb(
            ((t.card_bg[0] as f32 * 0.8 + t.accent_primary[0] as f32 * 0.2) as u8).min(255),
            ((t.card_bg[1] as f32 * 0.8 + t.accent_primary[1] as f32 * 0.2) as u8).min(255),
            ((t.card_bg[2] as f32 * 0.8 + t.accent_primary[2] as f32 * 0.2) as u8).min(255),
        );
        Self {
            bg: rgb(t.panel_bg),
            header: rgb(t.header_bg),
            border: rgb(t.border),
            border_inner,
            card_bg: rgb(t.card_bg),
            card_hover: rgb(t.card_hover),
            card_queued,
            text: rgb(t.text),
            muted: rgb(t.muted_text),
            green: rgb(t.accent_primary),
            amber: rgb(t.accent_warning),
            red: rgb(t.accent_danger),
            cyan: Color32::from_rgb(84, 214, 238),
            rounding: t.rounding,
        }
    }

    pub fn frame(&self) -> egui::Frame {
        egui::Frame::none()
            .fill(self.bg)
            .stroke(Stroke::new(1.5_f32, self.border))
            .rounding(egui::Rounding::same(self.rounding))
            .inner_margin(egui::Margin::same(6.0))
    }
}

pub fn apply_anchor(win: egui::Window<'_>, anchor: HudAnchor, top_y: f32) -> egui::Window<'_> {
    match anchor {
        HudAnchor::TopRight => win.anchor(Align2::RIGHT_TOP, [-6.0, top_y]),
        HudAnchor::TopLeft => win.anchor(Align2::LEFT_TOP, [6.0, top_y]),
        HudAnchor::BottomLeft => win.anchor(Align2::LEFT_BOTTOM, [6.0, -6.0]),
        HudAnchor::BottomRight => win.anchor(Align2::RIGHT_BOTTOM, [-6.0, -6.0]),
        HudAnchor::FreeDrag => win.default_pos([1000.0, top_y]),
    }
}