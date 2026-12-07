use serde::{Deserialize, Serialize};

/// Visual shape primitive rendered by the GPU shape pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EffectShape {
    /// Soft radially feathered smoke / exhaust / spark puff (shape = 0).
    #[default]
    SoftCircle,
    /// Expanding shockwave / water ripple ring (shape = 1).
    Ring,
    /// Crisp oriented rectangle (brass casings, debris, treads) (shape = 2).
    Rect,
    /// Thin sci-fi energy rim (shape = 3).
    ShieldRim,
    /// Directional tapered flame cone (shape = 4).
    MuzzleCone,
}

impl EffectShape {
    #[inline]
    pub fn shape_id(self) -> u32 {
        match self {
            Self::SoftCircle => 0,
            Self::Ring => 1,
            Self::Rect => 2,
            Self::ShieldRim => 3,
            Self::MuzzleCone => 4,
        }
    }
}

/// Reusable data-driven VFX particle/decal template loaded from `assets/effects/*.toml`.
/// Modders can define an effect once and reference it across any unit's `[[emitters]]` or `[[weapons]]`!
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectTemplate {
    pub id: String,
    #[serde(default)]
    pub shape: EffectShape,
    /// Optional pixel-art sprite key from `SpriteAtlas` (e.g. `"fx_smoke_0"`, `"fx_hit_spark_0"`).
    /// When set, spawns a crisp textured pixel-art VFX sprite instead of a plain geometric shape!
    #[serde(default)]
    pub sprite_key: Option<String>,
    /// RGBA color at spawn (0..1).
    #[serde(default = "default_color_start")]
    pub color_start: [f32; 4],
    /// Optional RGBA color at end of lifetime (defaults to `color_start` fading alpha to 0).
    #[serde(default)]
    pub color_end: Option<[f32; 4]>,
    /// Initial `[length, width]` in world units.
    #[serde(default = "default_size")]
    pub size: [f32; 2],
    /// Expansion rate in world units/sec (can be negative to shrink).
    #[serde(default)]
    pub grow: f32,
    /// Base ejection speed in world units/sec.
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// Random speed jitter (+/-).
    #[serde(default)]
    pub speed_jitter: f32,
    /// Random angular cone spread (+/- degrees).
    #[serde(default = "default_spread")]
    pub spread_deg: f32,
    /// Particle lifetime in seconds.
    #[serde(default = "default_life")]
    pub life: f32,
    /// Random lifetime jitter (+/- seconds).
    #[serde(default)]
    pub life_jitter: f32,
    /// Number of particles spawned per trigger burst.
    #[serde(default = "default_one_u8")]
    pub count: u8,
    /// If true, renders on the ground decal layer beneath units; false = airborne particle layer.
    #[serde(default)]
    pub decal: bool,
    /// If true, blends particle color with the underlying terrain biome color (sand/snow/grass/water).
    #[serde(default)]
    pub terrain_tinted: bool,
}

fn default_color_start() -> [f32; 4] {
    [0.75, 0.75, 0.75, 0.45]
}
fn default_size() -> [f32; 2] {
    [5.0, 5.0]
}
fn default_speed() -> f32 {
    12.0
}
fn default_spread() -> f32 {
    18.0
}
fn default_life() -> f32 {
    0.55
}
fn default_one_u8() -> u8 {
    1
}
fn default_one_f32() -> f32 {
    1.0
}
fn default_interval() -> f32 {
    0.22
}
fn default_min_zoom() -> f32 {
    0.45
}
fn default_hp_threshold() -> f32 {
    0.55
}
fn default_attach_size() -> [f32; 2] {
    [6.0, 6.0]
}
fn default_blink_freq() -> f32 {
    1.6
}

/// Condition that activates a unit/building VFX emitter (LOD-culled on the render side for zero sim cost!).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EmitterTrigger {
    /// Emits continuously whenever unit is completed (e.g. engine heat vents, industrial smokestacks).
    #[default]
    Always,
    /// Emits when moving above `min_speed` (e.g. tank rear radiator diesel exhaust).
    Moving,
    /// Emits only while stationary (e.g. idling engine heat shimmer).
    Idle,
    /// Emits when unit HP ratio falls below `hp_threshold` (e.g. black smoke < 55%, sparks/fire < 30%).
    DamagedBelow,
    /// Emits while primary weapon is charging up (`charge_time > 0`).
    Charging,
    /// Emits during aircraft takeoff or landing transitions.
    TakingOffOrLanding,
    /// Emits while building is under construction (`build_completion < 1.0`, e.g. welding sparks!).
    UnderConstruction,
}

/// Mount-point particle emitter attached to a unit hull or turret (`[[emitters]]` in unit TOML).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmitterDef {
    #[serde(default)]
    pub name: String,
    /// Local `[forward, lateral]` position on the hull (or turret if `attach_to_turret` is set).
    #[serde(default)]
    pub offset: [f32; 2],
    /// Optional weapon turret index (0..N) to inherit turret rotation & position.
    #[serde(default)]
    pub attach_to_turret: Option<usize>,
    #[serde(default)]
    pub trigger: EmitterTrigger,
    /// For `DamagedBelow`: trigger when `hp / max_hp < hp_threshold` (default 0.55).
    #[serde(default = "default_hp_threshold")]
    pub hp_threshold: f32,
    /// For `Moving`: minimum speed in world units/sec (default 6.0).
    #[serde(default)]
    pub min_speed: f32,
    /// Seconds between emissions (default 0.22).
    #[serde(default = "default_interval")]
    pub interval: f32,
    /// Local ejection angle in degrees (0 = forward, 180 = rear exhaust, 90 = right, -90 = left).
    #[serde(default)]
    pub dir_angle_deg: f32,
    /// Effect template id from `assets/effects/*.toml`.
    pub effect: String,
    /// Visual size/velocity scale multiplier.
    #[serde(default = "default_one_f32")]
    pub scale: f32,
    /// Camera zoom LOD threshold below which this subtle detail emitter sleeps (default 0.45).
    #[serde(default = "default_min_zoom")]
    pub min_zoom: f32,
}

/// Animation behavior for a decorative/mechanical attachment mounted on a unit or building.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentMode {
    /// Fixed decorative part or badge.
    #[default]
    Static,
    /// Continuous rotation (radar dishes, drill turbines, cooling fans).
    Spin,
    /// Periodic strobe / navigation light (wingtip red/green lights, airfield runway strobes).
    Blink,
    /// Only visible when unit HP fraction drops below `hp_threshold` (battle damage scorch overlay).
    DamageOverlay,
}

/// Mechanical or lighting attachment mounted onto a unit/building (`[[attachments]]` in unit TOML).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentDef {
    #[serde(default)]
    pub name: String,
    /// Optional sprite key from atlas (if omitted, renders a crisp procedural glowing light/shape using `shape_color`!).
    #[serde(default)]
    pub sprite_key: Option<String>,
    /// Procedural color `[r, g, b, a]` used when `sprite_key` is None (ideal for nav lights, radar pips, runway strobes!).
    #[serde(default)]
    pub shape_color: Option<[f32; 4]>,
    /// Local `[forward, lateral]` position on hull or turret.
    #[serde(default)]
    pub offset: [f32; 2],
    /// `[length, width]` in world units.
    #[serde(default = "default_attach_size")]
    pub size: [f32; 2],
    /// Optional weapon turret index (0..N) to move & rotate with.
    #[serde(default)]
    pub attach_to_turret: Option<usize>,
    /// Layer ordering (higher draws on top).
    #[serde(default)]
    pub render_order: i8,
    #[serde(default)]
    pub mode: AttachmentMode,
    /// Angular speed in rad/s for `Spin` mode (e.g. 2.2 rad/s for radar dish).
    #[serde(default)]
    pub spin_speed: f32,
    /// Blink frequency in Hz for `Blink` mode (default 1.6 Hz).
    #[serde(default = "default_blink_freq")]
    pub blink_freq: f32,
    /// Phase offset (0..1) so left/right strobes or runway lights can alternate!
    #[serde(default)]
    pub blink_phase: f32,
    /// For `DamageOverlay`: show when `hp / max_hp < hp_threshold`.
    #[serde(default = "default_hp_threshold")]
    pub hp_threshold: f32,
}
