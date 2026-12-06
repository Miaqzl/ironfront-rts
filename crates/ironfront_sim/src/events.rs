use glam::Vec2;
use ironfront_core::TerrainType;
use ironfront_data::{MovementVfxKind, ProjectileKind};

/// Simulation-to-Presentation event stream (drives both GPU VFX and procedural Audio SFX).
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
