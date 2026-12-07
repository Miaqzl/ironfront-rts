use glam::Vec2;
use ironfront_core::{FactionId, TerrainType, UnitDefId};
use ironfront_data::{ImpactStyle, MovementVfxKind, ProjectileKind};

/// Tactical battlefield alert category displayed in the HUD event log & pulsing minimap radar pings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleAlertKind {
    UnderAttack,
    UnitProduced,
    BuildingCompleted,
    StructureLost,
}

/// Zero-allocation tactical battlefield alert event emitted by `SimWorld`.
#[derive(Debug, Clone, Copy)]
pub struct BattleAlert {
    pub faction: FactionId,
    pub kind: BattleAlertKind,
    pub pos: Vec2,
    pub def_id: UnitDefId,
}

/// Zero-allocation slot tag identifying which data-driven effect template on a unit/weapon to spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedEffectSlot {
    Casing,
    Impact,
    WeldSparks,
}

/// Simulation-to-Presentation event stream (100% Copy, zero heap allocations even at 10,000 units!).
#[derive(Debug, Clone, Copy)]
pub enum VfxEvent {
    MovementTrail {
        pos: Vec2,
        heading: f32,
        vfx_kind: MovementVfxKind,
        terrain: TerrainType,
        size: f32,
    },
    MuzzleFlash {
        pos: Vec2,
        angle: f32,
        kind: ProjectileKind,
        scale: f32,
        def_id: UnitDefId,
        weapon_idx: u8,
    },
    /// Triggers a named `assets/effects/*.toml` template (shell casings, custom impacts, weld sparks).
    NamedEffect {
        pos: Vec2,
        angle: f32,
        def_id: UnitDefId,
        weapon_idx: u8,
        slot: NamedEffectSlot,
        scale: f32,
    },
    /// Triggers a custom external audio clip (`sfx_impact` / `sfx_death`) if present in `assets/audio/`.
    CustomSfx {
        pos: Vec2,
        def_id: UnitDefId,
        weapon_idx: u8,
        is_death: bool,
    },
    PointDefenseBeam {
        from: Vec2,
        to: Vec2,
        color: [f32; 4],
    },
    InterceptionBurst {
        pos: Vec2,
    },
    ShieldHit {
        pos: Vec2,
        radius: f32,
    },
    Explosion {
        pos: Vec2,
        radius: f32,
        on_water: bool,
    },
    /// Crisp direct-hit impact burst (ricochet metal sparks for bullets, electric arc for lasers/railguns).
    HitImpact {
        pos: Vec2,
        kind: ProjectileKind,
        on_water: bool,
    },
    /// Layered caliber-specific pixel-art impact burst (LightSpark / MediumHe / HeavyOrdnance / RailgunArc / MissileBlast / TorpedoGeyser / BeamBurn).
    OrdnanceImpact {
        pos: Vec2,
        angle: f32,
        style: ImpactStyle,
        radius: f32,
        on_water: bool,
    },
    /// Instant hitscan laser / focused energy beam from muzzle straight to target contact point.
    HitscanBeam {
        from: Vec2,
        to: Vec2,
        color: [f32; 4],
        width: f32,
    },
    /// Engineer construction (gold) or repair (emerald-cyan) nano-beam.
    NanoBeam {
        from: Vec2,
        to: Vec2,
        is_repair: bool,
    },
}
