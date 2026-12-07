use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// Normalize angle to [-PI, PI].
#[inline]
pub fn wrap_angle(mut a: f32) -> f32 {
    a %= TAU;
    if a > PI {
        a -= TAU;
    } else if a < -PI {
        a += TAU;
    }
    a
}

/// Shortest signed angular difference from `current` to `target`.
#[inline]
pub fn angle_diff(current: f32, target: f32) -> f32 {
    wrap_angle(target - current)
}

/// Rotate `current` toward `target` by at most `max_delta` radians.
#[inline]
pub fn rotate_towards(current: f32, target: f32, max_delta: f32) -> f32 {
    let diff = angle_diff(current, target);
    if diff.abs() <= max_delta {
        target
    } else {
        wrap_angle(current + diff.signum() * max_delta)
    }
}

/// Convert angle (radians) to unit direction vector.
#[inline]
pub fn angle_to_vec2(angle: f32) -> Vec2 {
    Vec2::new(angle.cos(), angle.sin())
}

/// Canonical vertical parallax scale for airborne altitude (`draw_y -= alt * VISUAL_ALT_LIFT_SCALE`).
pub const VISUAL_ALT_LIFT_SCALE: f32 = 0.42;

/// Canonical vertical screen-Y lift per highland elevation tier above Tier 1 (`(tier - 1) * VISUAL_TIER_LIFT_PX`).
pub const VISUAL_TIER_LIFT_PX: f32 = 5.0;

/// Canonical screen-Y lift contributed by terrain elevation tier (0 for water / Tier 1).
#[inline]
pub fn visual_tier_lift(tier: u8) -> f32 {
    (tier.saturating_sub(1) as f32) * VISUAL_TIER_LIFT_PX
}

/// Canonical combined vertical visual lift for any unit, muzzle, emitter, or projectile!
#[inline]
pub fn visual_vertical_lift(altitude: f32, ground_tier: u8) -> f32 {
    altitude * VISUAL_ALT_LIFT_SCALE + visual_tier_lift(ground_tier)
}

/// Deterministic fast PRNG (xorshift64*) for simulation & VFX without external RNG overhead.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FastRng {
    state: u64,
}

impl FastRng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform float in [0.0, 1.0).
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    /// Uniform float in [min, max).
    #[inline]
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }
}
