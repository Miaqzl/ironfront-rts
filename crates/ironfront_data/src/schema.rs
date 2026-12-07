use ironfront_core::{LayerId, MovementDomain, UnitBranch};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::ammo::{AmmoCategory, AmmoDef, ImpactStyle, TrailStyle};
use crate::effects::{AttachmentDef, EmitterDef};
use crate::modding::AbilityDef;

/// Armor classes for tactical rock-paper-scissors & armor penetration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ArmorClass {
    #[default]
    Light,
    Medium,
    Heavy,
    SuperHeavy,
    Structure,
    Aircraft,
}

/// Movement VFX archetype so terrain-aware particles/decals are data-driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MovementVfxKind {
    #[default]
    None,
    InfantryFootsteps,
    WheeledTracks,
    TankTreads,
    MechStomp,
    NavalLightWake,
    NavalHeavyWake,
    SubmarineBubbles,
    JetContrail,
    RotorWash,
    HoverGlow,
}

/// Projectile visual & kinematic behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProjectileKind {
    #[default]
    Bullet,
    Shell,
    Missile,
    Torpedo,
    Laser,
    Plasma,
    Railgun,
    Bomb,
}

/// Shield configuration (self-regenerating or area shield projector).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShieldDef {
    pub max_shield: f32,
    pub regen_per_sec: f32,
    pub regen_delay: f32,
    #[serde(default)]
    pub aura_radius: f32,
}

/// Point-defense system (intercepts incoming enemy missiles/artillery shells in mid-air).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointDefenseDef {
    pub range: f32,
    pub cooldown: f32,
    #[serde(default = "default_one_u8")]
    pub burst: u8,
    #[serde(default = "default_pd_color")]
    pub beam_color: [f32; 4],
}

fn default_one_u8() -> u8 {
    1
}

fn default_pd_color() -> [f32; 4] {
    [0.35, 0.95, 1.0, 1.0]
}

/// How a multi-barrel turret fires its barrels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarrelFireMode {
    /// Fires all `burst_count` barrels simultaneously in one salvo.
    #[default]
    Salvo,
    /// Fires barrels one-by-one in sequence (staggered across barrels!).
    Alternating,
}

/// Weapon / Turret mount definition.
/// Supports multi-turret units (e.g. Battleship front/rear/AA turrets), explicit `render_order`
/// sorting, hull `mount_offset`, per-turret sprites, and staggered multi-barrel firing!
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponDef {
    pub name: String,
    /// Optional reference to a standalone ammunition profile in `assets/projectiles/<ammo>.toml`!
    /// Any explicit fields written on this weapon override the referenced ammo defaults.
    #[serde(default)]
    pub ammo: Option<String>,
    /// High-level military ordnance classification (`light`, `medium`, `heavy_shell`, `heavy_railgun`, `artillery`, `missile`, `torpedo`, `beam`).
    #[serde(default)]
    pub ammo_category: Option<AmmoCategory>,
    #[serde(default)]
    pub turret_id: String,
    /// Explicit draw order for multi-turret units (higher renders on top).
    #[serde(default)]
    pub render_order: i8,
    /// Local [forward, lateral] position on the unit hull where this turret is mounted!
    #[serde(default)]
    pub mount_offset: [f32; 2],
    /// Optional per-turret sprite override (allows different sprites for each turret on one unit!).
    #[serde(default)]
    pub turret_sprite_key: Option<String>,
    /// Visual scale multiplier for this turret's sprite (defaults to 1.0 of unit visual_size).
    #[serde(default = "default_one_f32")]
    pub turret_scale: f32,
    #[serde(default)]
    pub fire_mode: BarrelFireMode,
    /// Delay between staggered barrel shots (seconds).
    #[serde(default)]
    pub barrel_delay: f32,
    /// Custom barrel firing sequence (e.g. `[0, 2, 1]` fires barrel 1 -> barrel 3 -> barrel 2!).
    #[serde(default)]
    pub barrel_fire_order: Vec<usize>,
    /// If true, this weapon's turret cannot rotate independently — the whole unit hull turns to aim.
    #[serde(default)]
    pub turret_fixed: bool,
    /// Max angle offset (degrees) from turret/hull facing within which the weapon can fire.
    #[serde(default = "default_firing_arc")]
    pub firing_arc_deg: f32,
    /// Charge-up time (seconds) before firing each shot (0 = instant fire, >0 = glowing charge-up).
    #[serde(default)]
    pub charge_time: f32,
    /// Fraction of damage (0.0..=1.0) that bypasses energy shields directly onto hull HP.
    #[serde(default)]
    pub shield_pierce: f32,
    /// Parabolic ballistic arc height in world units (0 = direct fire, >0 = mortar/howitzer arc).
    #[serde(default)]
    pub ballistic_arc: f32,
    /// Deterministic impact scatter radius in world units (for mortars, MLRS, artillery).
    #[serde(default)]
    pub inaccuracy_radius: f32,

    #[serde(default)]
    pub damage: f32,
    #[serde(default)]
    pub armor_pen: f32,
    pub range: f32,
    pub cooldown: f32,
    #[serde(default = "default_one_u8")]
    pub burst_count: u8,
    #[serde(default)]
    pub burst_spread: f32,
    #[serde(default)]
    pub projectile_speed: f32,
    /// Optional cold-launch initial speed (for guided missiles that ignite & accelerate to `projectile_speed`).
    #[serde(default)]
    pub launch_speed: Option<f32>,
    /// Rocket acceleration in px/s^2 from `launch_speed` up to `projectile_speed`.
    #[serde(default)]
    pub projectile_accel: f32,
    /// Homing turn rate in rad/s for guided missiles & torpedoes (default 7.5).
    #[serde(default = "default_proj_turn")]
    pub projectile_turn_rate: f32,
    #[serde(default)]
    pub splash_radius: f32,
    #[serde(default)]
    pub projectile_kind: ProjectileKind,
    /// Optional custom projectile sprite key (lets Modders assign any custom PNG ordnance!).
    #[serde(default)]
    pub projectile_sprite_key: Option<String>,
    /// Visual projectile [length, width] in world units, matched to barrel caliber!
    #[serde(default)]
    pub projectile_size: Option<[f32; 2]>,
    /// Straight-line piercing count (0 = stops on first target; 2 = pierces through 3 units!).
    #[serde(default)]
    pub pierce_count: u8,
    #[serde(default)]
    pub interceptable: bool,
    /// If true, resolves instantly as a hitscan beam instead of a traveling projectile!
    #[serde(default)]
    pub hitscan: bool,
    /// Visual flight-trail generator style (auto-derived from `ammo_category` if omitted).
    #[serde(default)]
    pub trail_style: Option<TrailStyle>,
    /// Layered pixel-art impact feedback style (auto-derived from `ammo_category` if omitted).
    #[serde(default)]
    pub impact_style: Option<ImpactStyle>,

    /// Target domain/layer flags (plus optional custom min/max LayerId for modders).
    #[serde(default = "default_true")]
    pub can_hit_land: bool,
    #[serde(default = "default_true")]
    pub can_hit_sea: bool,
    #[serde(default)]
    pub can_hit_air: bool,
    #[serde(default)]
    pub can_hit_submerged: bool,
    #[serde(default)]
    pub min_target_layer: Option<i16>,
    #[serde(default)]
    pub max_target_layer: Option<i16>,

    /// Turret rotation speed in rad/s (0 = fixed forward).
    #[serde(default = "default_turret_turn")]
    pub turret_turn_rate: f32,
    /// Legacy single forward offset (used if `muzzle_points` is empty).
    #[serde(default)]
    pub muzzle_offset: f32,
    /// Exact local [forward, lateral] offsets for each barrel/gun on the turret/hull!
    #[serde(default)]
    pub muzzle_points: Vec<[f32; 2]>,
    /// Visual muzzle flash scale (matched to gun caliber).
    #[serde(default = "default_flash_scale")]
    pub muzzle_flash_scale: f32,
    /// Turret/gun barrel kickback distance in world units on firing (adds weighty tactile feedback!).
    #[serde(default)]
    pub recoil_distance: f32,
    /// Recoil spring recovery speed in world units/sec (default 14.0).
    #[serde(default = "default_recoil_recover")]
    pub recoil_recover_speed: f32,
    /// Subtle chassis kickback impulse when firing heavy cannons (world units).
    #[serde(default)]
    pub hull_kick: f32,
    /// Optional local `[forward, lateral]` breech port for ejecting spent brass shell casings!
    #[serde(default)]
    pub eject_casing_offset: Option<[f32; 2]>,
    /// Effect template id for ejected shell casings (defaults to `"brass_casing"`).
    #[serde(default)]
    pub casing_effect: Option<String>,
    /// Optional in-flight projectile smoke/bubble trail effect id from `assets/effects/*.toml`.
    #[serde(default)]
    pub trail_effect: Option<String>,
    /// Optional custom impact burst effect id from `assets/effects/*.toml`.
    #[serde(default)]
    pub impact_effect: Option<String>,
    /// Optional custom audio clip filename stem from `assets/audio/` played when firing.
    #[serde(default)]
    pub sfx_fire: Option<String>,
    /// Optional custom audio clip filename stem played on impact.
    #[serde(default)]
    pub sfx_impact: Option<String>,
}

impl WeaponDef {
    /// Merge defaults from a referenced `AmmoDef` (`assets/projectiles/<ammo>.toml`) while preserving explicit weapon overrides.
    pub fn apply_ammo_def(&mut self, ammo: &AmmoDef) {
        if self.ammo_category.is_none() {
            self.ammo_category = Some(ammo.category);
        }
        let target_kind = ammo
            .projectile_kind
            .unwrap_or_else(|| ammo.category.default_projectile_kind());
        if self.projectile_kind == ProjectileKind::Bullet && target_kind != ProjectileKind::Bullet {
            self.projectile_kind = target_kind;
        }
        if self.projectile_sprite_key.is_none() {
            self.projectile_sprite_key = ammo.sprite_key.clone();
        }
        if self.projectile_size.is_none() {
            self.projectile_size = ammo.visual_size;
        }
        if self.projectile_speed <= 0.01 {
            self.projectile_speed = ammo.speed;
        }
        if self.launch_speed.is_none() {
            self.launch_speed = ammo.launch_speed;
        }
        if self.projectile_accel <= 0.01 && ammo.accel > 0.0 {
            self.projectile_accel = ammo.accel;
        }
        if (self.projectile_turn_rate - 7.5).abs() < 0.01 && ammo.turn_rate > 0.0 {
            self.projectile_turn_rate = ammo.turn_rate;
        }
        if self.damage <= 0.01 {
            if let Some(d) = ammo.damage {
                self.damage = d;
            }
        }
        if self.armor_pen <= 0.01 {
            if let Some(ap) = ammo.armor_pen {
                self.armor_pen = ap;
            }
        }
        if self.shield_pierce <= 0.001 {
            if let Some(sp) = ammo.shield_pierce {
                self.shield_pierce = sp;
            }
        }
        if self.splash_radius <= 0.01 {
            if let Some(sr) = ammo.splash_radius {
                self.splash_radius = sr;
            }
        }
        if self.ballistic_arc <= 0.01 {
            if let Some(ba) = ammo.ballistic_arc {
                self.ballistic_arc = ba;
            }
        }
        if self.inaccuracy_radius <= 0.01 {
            if let Some(ir) = ammo.inaccuracy_radius {
                self.inaccuracy_radius = ir;
            }
        }
        if self.pierce_count == 0 {
            self.pierce_count = ammo.pierce_count;
        }
        if !self.interceptable {
            if let Some(ic) = ammo.interceptable {
                self.interceptable = ic;
            }
        }
        if !self.hitscan {
            self.hitscan = ammo.hitscan;
        }
        if self.trail_style.is_none() {
            self.trail_style = Some(
                ammo.trail_style
                    .unwrap_or_else(|| ammo.category.default_trail_style()),
            );
        }
        if self.impact_style.is_none() {
            self.impact_style = Some(
                ammo.impact_style
                    .unwrap_or_else(|| ammo.category.default_impact_style()),
            );
        }
        if self.impact_effect.is_none() {
            self.impact_effect = ammo.impact_effect.clone();
        }
        if self.sfx_impact.is_none() {
            self.sfx_impact = ammo.sfx_impact.clone();
        }
    }

    #[inline]
    pub fn effective_ammo_category(&self) -> AmmoCategory {
        self.ammo_category.unwrap_or_else(|| {
            AmmoCategory::infer_legacy(
                self.projectile_kind,
                self.ballistic_arc,
                self.damage,
                self.splash_radius,
            )
        })
    }

    #[inline]
    pub fn effective_trail_style(&self) -> TrailStyle {
        self.trail_style
            .unwrap_or_else(|| self.effective_ammo_category().default_trail_style())
    }

    #[inline]
    pub fn effective_impact_style(&self) -> ImpactStyle {
        self.impact_style
            .unwrap_or_else(|| self.effective_ammo_category().default_impact_style())
    }

    /// Resolve exact local `[forward, lateral]` muzzle point for shot index `shot_idx`,
    /// honoring custom `barrel_fire_order` (e.g. `[0, 2, 1]`).
    pub fn muzzle_for_shot(&self, shot_idx: usize) -> [f32; 2] {
        if self.muzzle_points.is_empty() {
            [self.muzzle_offset, 0.0]
        } else if !self.barrel_fire_order.is_empty() {
            let barrel_idx = self.barrel_fire_order[shot_idx % self.barrel_fire_order.len()];
            self.muzzle_points[barrel_idx % self.muzzle_points.len()]
        } else {
            self.muzzle_points[shot_idx % self.muzzle_points.len()]
        }
    }

    /// Effective half-angle firing cone in radians.
    pub fn effective_firing_arc_rad(&self) -> f32 {
        let deg = if self.turret_fixed && self.firing_arc_deg >= 359.0 {
            22.0
        } else {
            self.firing_arc_deg
        };
        deg.clamp(4.0, 360.0).to_radians()
    }
}

fn default_firing_arc() -> f32 {
    360.0
}

fn default_proj_turn() -> f32 {
    7.5
}

fn default_true() -> bool {
    true
}

fn default_turret_turn() -> f32 {
    4.5
}

fn default_flash_scale() -> f32 {
    1.0
}

fn default_recoil_recover() -> f32 {
    14.0
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_build_range() -> f32 {
    135.0
}

fn default_accel() -> f32 {
    6.5
}

/// Complete data-driven definition for any unit or building.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitDef {
    pub id: String,
    pub display_name: String,
    pub branch: UnitBranch,
    pub domain: MovementDomain,
    #[serde(default)]
    pub is_building: bool,
    /// If true, this building MUST be placed on an unoccupied strategic resource vein (`GameMap::resource_nodes`).
    #[serde(default)]
    pub requires_resource_node: bool,
    /// Optional explicit grid footprint `[width_tiles, height_tiles]` (e.g. `[2, 2]`, `[4, 2]`).
    /// If omitted, auto-calculated from `radius` and the active build grid size.
    #[serde(default)]
    pub footprint_tiles: Option<[u32; 2]>,
    #[serde(default)]
    pub is_submersible: bool,

    /// Extensible vertical layer for modders (defaults based on domain if omitted).
    #[serde(default)]
    pub layer: Option<i16>,
    /// Cruise altitude for aircraft (0 for ground/sea). Drives takeoff/landing transitions!
    #[serde(default)]
    pub cruise_altitude: f32,
    /// Takeoff / climb speed in altitude-units per second.
    #[serde(default = "default_climb_rate")]
    pub climb_rate: f32,
    /// True for helicopters/VTOL hovercraft that can hover & land vertically; false for fixed-wing jets that loiter/circle!
    #[serde(default)]
    pub vtol: bool,

    // Economy & production
    pub cost: f32,
    pub build_time: f32,
    #[serde(default)]
    pub income_per_sec: f32,
    #[serde(default)]
    pub can_produce: Vec<String>,
    #[serde(default)]
    pub build_power: f32,
    /// Max working distance for builder construction & repair beams (engineers stop here, never face-hug!).
    #[serde(default = "default_build_range")]
    pub build_range: f32,
    /// Cargo slot capacity for transports (0 = not a transport).
    #[serde(default)]
    pub transport_capacity: u8,
    /// Cargo slots consumed when this unit boards a transport (0 = non-transportable; default 1 for land units).
    #[serde(default = "default_one_u8")]
    pub transport_size: u8,
    /// Automatic repair station radius in world units (0 = disabled).
    #[serde(default)]
    pub auto_repair_radius: f32,
    /// Automatic repair HP/sec per nearby damaged ally (0 = disabled).
    #[serde(default)]
    pub auto_repair_rate: f32,
    /// If true, this unit/building's sensors detect enemy submerged submarines within its sight range!
    #[serde(default)]
    pub reveals_submerged: bool,

    // Survivability
    pub max_hp: f32,
    #[serde(default)]
    pub armor: f32,
    #[serde(default)]
    pub armor_class: ArmorClass,
    #[serde(default)]
    pub shield: Option<ShieldDef>,
    #[serde(default)]
    pub point_defense: Option<PointDefenseDef>,

    // Kinematics
    #[serde(default)]
    pub speed: f32,
    /// Unit physical mass (prevents light infantry from pushing heavy tanks/mechs!).
    #[serde(default)]
    pub mass: f32,
    /// Smooth velocity acceleration responsiveness (higher = snappier, lower = heavier inertia).
    #[serde(default = "default_accel")]
    pub acceleration: f32,
    #[serde(default = "default_turn_rate")]
    pub turn_rate: f32,
    pub radius: f32,
    #[serde(default = "default_sight")]
    pub sight_range: f32,

    // Visuals & Moddable Resolution-Independent Sprites
    pub sprite_key: String,
    /// Optional second animation frame (e.g., moving tank treads / walking infantry).
    #[serde(default)]
    pub sprite_move_key: Option<String>,
    /// Optional multi-frame movement animation sequence (supports 2, 4, 8+ frames cleanly!).
    #[serde(default)]
    pub sprite_move_frames: Vec<String>,
    #[serde(default)]
    pub turret_sprite_key: Option<String>,
    /// World display size in world units — independent of source PNG pixel resolution!
    pub visual_size: f32,
    #[serde(default)]
    pub vfx_kind: MovementVfxKind,
    /// Optional custom death/explosion sound clip stem from `assets/audio/`.
    #[serde(default)]
    pub sfx_death: Option<String>,

    /// Data-driven mount-point particle emitters (exhaust grilles, heat vents, damage smoke/sparks!).
    #[serde(default)]
    pub emitters: Vec<EmitterDef>,
    /// Data-driven mechanical & lighting attachments (spinning radar dishes, blinking wingtip lights!).
    #[serde(default)]
    pub attachments: Vec<AttachmentDef>,

    /// Optional extra custom resource costs (e.g. `{ oil = 50.0, pop = 2.0 }`).
    #[serde(default)]
    pub extra_costs: FxHashMap<String, f32>,
    /// Optional custom resource production/capacity (e.g. `{ power = 40.0, pop = 10.0 }`).
    #[serde(default)]
    pub resource_production: FxHashMap<String, f32>,
    /// Optional custom resource upkeep/consumption (e.g. `{ power = 15.0 }`).
    #[serde(default)]
    pub resource_upkeep: FxHashMap<String, f32>,
    /// Data-driven or script-hooked active abilities shown on the unit command panel!
    #[serde(default)]
    pub abilities: Vec<AbilityDef>,

    // Weapons
    #[serde(default)]
    pub weapons: Vec<WeaponDef>,
}

impl UnitDef {
    pub fn default_layer(&self) -> LayerId {
        if let Some(l) = self.layer {
            return LayerId(l);
        }
        if self.is_submersible {
            LayerId::SUBMERGED
        } else if self.domain == MovementDomain::Air {
            LayerId::HIGH_AIR
        } else {
            LayerId::SURFACE
        }
    }

    pub fn effective_cruise_altitude(&self) -> f32 {
        if self.cruise_altitude > 0.0 {
            self.cruise_altitude
        } else if self.domain == MovementDomain::Air {
            24.0
        } else {
            0.0
        }
    }

    /// Physical mass for separation & solid collision physics (infantry cannot push jeeps or heavy tanks!).
    #[inline]
    pub fn effective_mass(&self) -> f32 {
        if self.mass > 0.0 {
            return self.mass;
        }
        if self.is_building {
            return 10_000.0;
        }
        match self.armor_class {
            ArmorClass::Light => {
                if self.radius <= 9.0 {
                    1.0
                } else {
                    6.0
                }
            }
            ArmorClass::Aircraft => 8.0,
            ArmorClass::Medium => 18.0,
            ArmorClass::Heavy => 38.0,
            ArmorClass::SuperHeavy => 95.0,
            ArmorClass::Structure => 10_000.0,
        }
    }

    /// Effective cargo slots consumed when boarding a transport (0 = cannot be transported).
    #[inline]
    pub fn effective_transport_size(&self) -> u8 {
        if self.is_building
            || self.transport_capacity > 0
            || self.domain == MovementDomain::Air
            || self.domain == MovementDomain::Sea
        {
            0
        } else {
            self.transport_size
        }
    }

    /// Grid footprint `[width_tiles, height_tiles]` for building placement & alignment.
    /// Uses explicit `footprint_tiles` from TOML if configured, otherwise auto-calculates from `radius`.
    #[inline]
    pub fn effective_footprint_tiles(&self, grid_size: f32) -> [u32; 2] {
        if let Some([w, h]) = self.footprint_tiles {
            return [w.max(1), h.max(1)];
        }
        let g = grid_size.max(8.0);
        let n = ((self.radius * 2.0) / g).ceil().max(1.0) as u32;
        [n, n]
    }
}

fn default_turn_rate() -> f32 {
    3.8
}

fn default_sight() -> f32 {
    260.0
}

fn default_climb_rate() -> f32 {
    11.0
}
