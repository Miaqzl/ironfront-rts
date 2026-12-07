use serde::{Deserialize, Serialize};

use crate::schema::{ArmorClass, ProjectileKind};

/// High-level military ordnance classification (Light / Medium / Heavy / Artillery / Missile / Torpedo / Beam).
/// Drives tactical damage-vs-armor multipliers, target-leading eligibility, flight trails & layered impact VFX!
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AmmoCategory {
    /// 5.56mm–20mm rifle rounds, heavy machine guns, helicopter/fighter rotary cannons.
    Light,
    /// 30mm–130mm autocannons, tank AP/HE shells, destroyer guns.
    #[default]
    Medium,
    /// 155mm–406mm battleship main guns, heavy siege artillery direct/semi-arc shells.
    HeavyShell,
    /// Hypervelocity electromagnetic sabot slugs (high armor/shield pen + multi-target piercing!).
    HeavyRailgun,
    /// High-arc parabolic MLRS rockets, mortars & aerial free-fall bombs (crosses cliffs!).
    Artillery,
    /// Rocket-propelled guided missiles (cold launch -> ignition acceleration -> white smoke plume!).
    Missile,
    /// Underwater guided torpedoes (subsurface bubble wake + towering ocean geyser!).
    Torpedo,
    /// Instant hitscan focused energy/laser beams.
    Beam,
}

impl AmmoCategory {
    /// Infer a clean default `AmmoCategory` from legacy `ProjectileKind` + caliber/arc stats (100% backwards-compatible!).
    pub fn infer_legacy(kind: ProjectileKind, ballistic_arc: f32, damage: f32, splash: f32) -> Self {
        if ballistic_arc > 8.0 || kind == ProjectileKind::Bomb {
            return Self::Artillery;
        }
        match kind {
            ProjectileKind::Bullet => {
                if damage >= 26.0 || splash >= 8.0 {
                    Self::Medium
                } else {
                    Self::Light
                }
            }
            ProjectileKind::Shell => {
                if damage >= 145.0 || splash >= 28.0 {
                    Self::HeavyShell
                } else {
                    Self::Medium
                }
            }
            ProjectileKind::Railgun | ProjectileKind::Plasma => Self::HeavyRailgun,
            ProjectileKind::Missile => Self::Missile,
            ProjectileKind::Torpedo => Self::Torpedo,
            ProjectileKind::Laser => Self::Beam,
            ProjectileKind::Bomb => Self::Artillery,
        }
    }

    #[inline]
    pub fn default_projectile_kind(self) -> ProjectileKind {
        match self {
            Self::Light => ProjectileKind::Bullet,
            Self::Medium | Self::HeavyShell => ProjectileKind::Shell,
            Self::HeavyRailgun => ProjectileKind::Railgun,
            Self::Artillery => ProjectileKind::Bomb,
            Self::Missile => ProjectileKind::Missile,
            Self::Torpedo => ProjectileKind::Torpedo,
            Self::Beam => ProjectileKind::Laser,
        }
    }

    #[inline]
    pub fn default_trail_style(self) -> TrailStyle {
        match self {
            Self::Light => TrailStyle::LightTracer,
            Self::Medium => TrailStyle::ShellWisp,
            Self::HeavyShell => TrailStyle::HeavySmoke,
            Self::HeavyRailgun => TrailStyle::RailgunIon,
            Self::Artillery => TrailStyle::ArtillerySmoke,
            Self::Missile => TrailStyle::MissilePlume,
            Self::Torpedo => TrailStyle::TorpedoBubbles,
            Self::Beam => TrailStyle::None,
        }
    }

    #[inline]
    pub fn default_impact_style(self) -> ImpactStyle {
        match self {
            Self::Light => ImpactStyle::LightSpark,
            Self::Medium => ImpactStyle::MediumHe,
            Self::HeavyShell => ImpactStyle::HeavyOrdnance,
            Self::HeavyRailgun => ImpactStyle::RailgunArc,
            Self::Artillery => ImpactStyle::HeavyOrdnance,
            Self::Missile => ImpactStyle::MissileBlast,
            Self::Torpedo => ImpactStyle::TorpedoGeyser,
            Self::Beam => ImpactStyle::BeamBurn,
        }
    }

    #[inline]
    pub fn is_guided(self) -> bool {
        matches!(self, Self::Missile | Self::Torpedo)
    }

    #[inline]
    pub fn uses_target_leading(self) -> bool {
        !self.is_guided() && self != Self::Beam
    }
}

/// Visual flight-trail generator attached to active projectiles (rendered in `VfxSystem`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrailStyle {
    #[default]
    None,
    /// Subtle thin golden-white tracer streak for rifle/MG/rotary rounds.
    LightTracer,
    /// Crisp faint heat-smoke wisps for 35mm–127mm shells.
    ShellWisp,
    /// Dense grey-white ballistic vapor & smoke stream for 155mm–406mm heavy shells.
    HeavySmoke,
    /// Electric cyan ionized sparks + periodic Mach sonic-boom rings!
    RailgunIon,
    /// Bright orange rocket flare + curling white exhaust smoke plume!
    MissilePlume,
    /// Continuous subsurface white foam & rising bubble stream!
    TorpedoBubbles,
    /// Parabolic rocket/mortar smoke arc.
    ArtillerySmoke,
}

/// Layered pixel-art impact feedback archetype (NO permanent craters, NO flat cheap shapes!).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ImpactStyle {
    /// Crisp directional metal ricochet star spark + angled micro-sparks (no fireball/crater).
    LightSpark,
    /// Bright flash + 6-frame medium pixel fireball + directional shrapnel sparks + grey smoke puff.
    #[default]
    MediumHe,
    /// Multi-stage heavy detonation: blinding core flash + pixel shockwave ring + secondary fireballs + hot embers + rising smoke column.
    HeavyOrdnance,
    /// High-energy jagged electric cyan arc burst + forward-spraying armor-spall sparks + molten slag droplets!
    RailgunArc,
    /// Sharp warhead flash + crisp explosion + radiating white rocket smoke petals + sparks.
    MissileBlast,
    /// Towering 2-stage naval water geyser (dark navy base + foaming white spray crown + water droplets).
    TorpedoGeyser,
    /// Concentrated laser contact burn flash + molten sparks.
    BeamBurn,
}

/// Reusable, moddable standalone ammunition definition loaded from `assets/projectiles/*.toml`
/// (and layered Mod patches in `mods/<mod_id>/projectiles/*.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmmoDef {
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub category: AmmoCategory,
    /// Optional explicit `ProjectileKind` (auto-derived from `category` if omitted).
    #[serde(default)]
    pub projectile_kind: Option<ProjectileKind>,
    /// Optional custom sprite key (allows Modders to supply ANY custom PNG projectile!).
    #[serde(default)]
    pub sprite_key: Option<String>,
    /// Visual `[length, width]` caliber sizing in world units.
    #[serde(default)]
    pub visual_size: Option<[f32; 2]>,

    /// Default cruise/muzzle speed (px/s).
    #[serde(default = "default_ammo_speed")]
    pub speed: f32,
    /// Optional lower initial launch speed (e.g. cold-launch missile that ignites & accelerates!).
    #[serde(default)]
    pub launch_speed: Option<f32>,
    /// Rocket motor acceleration (px/s^2) from `launch_speed` up to `speed`.
    #[serde(default)]
    pub accel: f32,
    /// Homing turn rate (rad/s) for guided `Missile` / `Torpedo` rounds.
    #[serde(default = "default_turn_rate")]
    pub turn_rate: f32,

    #[serde(default)]
    pub damage: Option<f32>,
    #[serde(default)]
    pub armor_pen: Option<f32>,
    #[serde(default)]
    pub shield_pierce: Option<f32>,
    #[serde(default)]
    pub splash_radius: Option<f32>,
    #[serde(default)]
    pub ballistic_arc: Option<f32>,
    #[serde(default)]
    pub inaccuracy_radius: Option<f32>,

    /// Straight-line penetration count (0 = stops on first target; 2 = pierces through 3 units total!).
    #[serde(default)]
    pub pierce_count: u8,
    /// If true, enemy Point Defense lasers can shoot this projectile out of the sky.
    #[serde(default)]
    pub interceptable: Option<bool>,
    /// If true, resolves instantly as a hitscan energy beam instead of a traveling sprite.
    #[serde(default)]
    pub hitscan: bool,
    /// Optional explicit flight trail style (auto-derived from `category` if omitted).
    #[serde(default)]
    pub trail_style: Option<TrailStyle>,
    /// Optional explicit impact feedback style (auto-derived from `category` if omitted).
    #[serde(default)]
    pub impact_style: Option<ImpactStyle>,
    /// Optional custom named VFX template on impact (`assets/effects/*.toml`).
    #[serde(default)]
    pub impact_effect: Option<String>,
    /// Optional custom impact sound clip stem (`assets/audio/*.wav`).
    #[serde(default)]
    pub sfx_impact: Option<String>,
}

fn default_ammo_speed() -> f32 {
    450.0
}

fn default_turn_rate() -> f32 {
    7.5
}

/// Tactical damage multiplier row `[light, medium, heavy, super_heavy, structure, aircraft]`
/// for one `AmmoCategory` against all 6 `ArmorClass` tiers!
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ArmorMultiplierRow {
    #[serde(default = "d_one")]
    pub light: f32,
    #[serde(default = "d_one")]
    pub medium: f32,
    #[serde(default = "d_one")]
    pub heavy: f32,
    #[serde(default = "d_one")]
    pub super_heavy: f32,
    #[serde(default = "d_one")]
    pub structure: f32,
    #[serde(default = "d_one")]
    pub aircraft: f32,
}

impl ArmorMultiplierRow {
    pub const fn new(
        light: f32,
        medium: f32,
        heavy: f32,
        super_heavy: f32,
        structure: f32,
        aircraft: f32,
    ) -> Self {
        Self {
            light,
            medium,
            heavy,
            super_heavy,
            structure,
            aircraft,
        }
    }

    #[inline]
    pub fn for_armor(self, armor: ArmorClass) -> f32 {
        match armor {
            ArmorClass::Light => self.light,
            ArmorClass::Medium => self.medium,
            ArmorClass::Heavy => self.heavy,
            ArmorClass::SuperHeavy => self.super_heavy,
            ArmorClass::Structure => self.structure,
            ArmorClass::Aircraft => self.aircraft,
        }
    }
}

impl Default for ArmorMultiplierRow {
    fn default() -> Self {
        Self::new(1.0, 1.0, 1.0, 1.0, 1.0, 1.0)
    }
}

/// Data-driven `AmmoCategory x ArmorClass` tactical counter matrix configured in `assets/rules.toml`!
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DamageVsArmorMatrix {
    #[serde(default = "row_light")]
    pub light: ArmorMultiplierRow,
    #[serde(default = "row_medium")]
    pub medium: ArmorMultiplierRow,
    #[serde(default = "row_heavy_shell")]
    pub heavy_shell: ArmorMultiplierRow,
    #[serde(default = "row_heavy_railgun")]
    pub heavy_railgun: ArmorMultiplierRow,
    #[serde(default = "row_artillery")]
    pub artillery: ArmorMultiplierRow,
    #[serde(default = "row_missile")]
    pub missile: ArmorMultiplierRow,
    #[serde(default = "row_torpedo")]
    pub torpedo: ArmorMultiplierRow,
    #[serde(default = "row_beam")]
    pub beam: ArmorMultiplierRow,
}

impl Default for DamageVsArmorMatrix {
    fn default() -> Self {
        Self {
            light: row_light(),
            medium: row_medium(),
            heavy_shell: row_heavy_shell(),
            heavy_railgun: row_heavy_railgun(),
            artillery: row_artillery(),
            missile: row_missile(),
            torpedo: row_torpedo(),
            beam: row_beam(),
        }
    }
}

impl DamageVsArmorMatrix {
    #[inline]
    pub fn multiplier(&self, category: AmmoCategory, armor: ArmorClass) -> f32 {
        let row = match category {
            AmmoCategory::Light => self.light,
            AmmoCategory::Medium => self.medium,
            AmmoCategory::HeavyShell => self.heavy_shell,
            AmmoCategory::HeavyRailgun => self.heavy_railgun,
            AmmoCategory::Artillery => self.artillery,
            AmmoCategory::Missile => self.missile,
            AmmoCategory::Torpedo => self.torpedo,
            AmmoCategory::Beam => self.beam,
        };
        row.for_armor(armor).clamp(0.1, 4.0)
    }
}

fn d_one() -> f32 {
    1.0
}
fn row_light() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(1.25, 0.90, 0.45, 0.30, 0.35, 1.15)
}
fn row_medium() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(0.95, 1.15, 1.05, 0.85, 0.95, 0.95)
}
fn row_heavy_shell() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(0.85, 1.05, 1.20, 1.25, 1.35, 0.65)
}
fn row_heavy_railgun() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(0.75, 1.15, 1.35, 1.40, 1.10, 1.00)
}
fn row_artillery() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(1.20, 1.05, 0.95, 0.90, 1.35, 0.50)
}
fn row_missile() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(0.90, 1.10, 1.15, 1.15, 1.05, 1.30)
}
fn row_torpedo() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(0.90, 1.10, 1.30, 1.40, 1.20, 0.10)
}
fn row_beam() -> ArmorMultiplierRow {
    ArmorMultiplierRow::new(1.15, 1.05, 0.95, 0.90, 0.85, 1.25)
}
