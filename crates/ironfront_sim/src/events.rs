use glam::Vec2;
use ironfront_core::{TerrainType, UnitDefId};
use ironfront_data::{MovementVfxKind, ProjectileKind};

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
    /// Engineer construction (gold) or repair (emerald-cyan) nano-beam.
    NanoBeam {
        from: Vec2,
        to: Vec2,
        is_repair: bool,
    },
}
