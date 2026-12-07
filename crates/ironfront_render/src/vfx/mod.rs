mod combat_fx;
mod emitters;
mod impacts;
mod movement_fx;

use glam::Vec2;
use ironfront_core::FastRng;
#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub pos: Vec2,
    pub vel: Vec2,
    pub angle: f32,
    pub size: Vec2,
    pub grow: f32,
    pub color: [f32; 4],
    pub life: f32,
    pub max_life: f32,
    /// 0 = circle, 1 = ring, 2 = oriented rect
    pub shape: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Beam {
    pub from: Vec2,
    pub to: Vec2,
    pub width: f32,
    pub color: [f32; 4],
    pub life: f32,
    pub max_life: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteAnimKind {
    Static(&'static str),
    HeExplosion,
    WaterSplash,
    MetalSparks,
    EnergyImpact,
    Shockwave,
    DustHit,
    SmokePuff(u8),
    WakeFoam(u8),
    WaterRipple,
    ShieldHit,
    JetFlame(u8),
}

impl SpriteAnimKind {
    #[inline]
    pub fn resolve_key(self, progress: f32) -> &'static str {
        let p = progress.clamp(0.0, 0.999);
        match self {
            Self::Static(k) => k,
            Self::HeExplosion => match (p * 6.0) as usize {
                0 => "fx_exp_he_0",
                1 => "fx_exp_he_1",
                2 => "fx_exp_he_2",
                3 => "fx_exp_he_3",
                4 => "fx_exp_he_4",
                _ => "fx_exp_he_5",
            },
            Self::WaterSplash => match (p * 5.0) as usize {
                0 => "fx_exp_water_0",
                1 => "fx_exp_water_1",
                2 => "fx_exp_water_2",
                3 => "fx_exp_water_3",
                _ => "fx_exp_water_4",
            },
            Self::MetalSparks => match (p * 4.0) as usize {
                0 => "fx_hit_spark_0",
                1 => "fx_hit_spark_1",
                2 => "fx_hit_spark_2",
                _ => "fx_hit_spark_3",
            },
            Self::EnergyImpact => match (p * 4.0) as usize {
                0 => "fx_hit_energy_0",
                1 => "fx_hit_energy_1",
                2 => "fx_hit_energy_2",
                _ => "fx_hit_energy_3",
            },
            Self::Shockwave => match (p * 4.0) as usize {
                0 => "fx_shockwave_0",
                1 => "fx_shockwave_1",
                2 => "fx_shockwave_2",
                _ => "fx_shockwave_3",
            },
            Self::DustHit => match (p * 3.0) as usize {
                0 => "fx_dust_hit_0",
                1 => "fx_dust_hit_1",
                _ => "fx_dust_hit_2",
            },
            Self::SmokePuff(v) => match v % 3 {
                0 => "fx_smoke_0",
                1 => "fx_smoke_1",
                _ => "fx_smoke_2",
            },
            Self::WakeFoam(v) => match v % 3 {
                0 => "fx_wake_foam_0",
                1 => "fx_wake_foam_1",
                _ => "fx_wake_foam_2",
            },
            Self::WaterRipple => match (p * 3.0) as usize {
                0 => "fx_water_ripple_0",
                1 => "fx_water_ripple_1",
                _ => "fx_water_ripple_2",
            },
            Self::ShieldHit => match (p * 4.0) as usize {
                0 => "fx_shield_hit_0",
                1 => "fx_shield_hit_1",
                2 => "fx_shield_hit_2",
                _ => "fx_shield_hit_3",
            },
            Self::JetFlame(v) => match v % 3 {
                0 => "fx_jet_flame_0",
                1 => "fx_jet_flame_1",
                _ => "fx_jet_flame_2",
            },
        }
    }
}

/// Textured / animated pixel-art VFX sprite (explosions, craters, muzzle blasts, volumetric smoke, ricochet sparks).
#[derive(Debug, Clone)]
pub struct SpriteEffect {
    pub pos: Vec2,
    pub vel: Vec2,
    pub drag: f32,
    pub angle: f32,
    pub spin: f32,
    pub size: Vec2,
    pub grow: f32,
    pub tint: [f32; 4],
    pub life: f32,
    pub max_life: f32,
    pub anim: SpriteAnimKind,
    pub custom_key: Option<String>,
    pub fade_out: bool,
}

impl SpriteEffect {
    #[inline]
    pub fn sprite_key(&self) -> &str {
        if let Some(ref k) = self.custom_key {
            return k.as_str();
        }
        let progress = 1.0 - (self.life / self.max_life.max(0.001)).clamp(0.0, 1.0);
        self.anim.resolve_key(progress)
    }
}

/// High-capacity ring-buffer VFX manager for:
/// - Ground decals (footprints, tire/tank treads, snow tracks, naval wakes, pixel blast craters)
/// - Animated pixel-art sprite VFX (multi-frame HE explosions, water geysers, ricochet sparks, volumetric smoke)
/// - Airborne particles (brass casings, shrapnel streaks, dust/spray, shockwaves)
/// - Point-Defense interception lasers & beams
pub struct VfxSystem {
    pub decals: Vec<Particle>,
    pub particles: Vec<Particle>,
    pub sprite_decals: Vec<SpriteEffect>,
    pub sprite_effects: Vec<SpriteEffect>,
    pub beams: Vec<Beam>,
    decal_cursor: usize,
    particle_cursor: usize,
    sprite_decal_cursor: usize,
    sprite_fx_cursor: usize,
    max_decals: usize,
    max_particles: usize,
    max_sprite_decals: usize,
    max_sprite_fx: usize,
    rng: FastRng,
    emitter_clock: f32,
    trail_clock: f32,
}

impl VfxSystem {
    pub fn new(max_decals: usize, max_particles: usize) -> Self {
        let max_sprite_decals = 6500;
        let max_sprite_fx = 4500;
        Self {
            decals: Vec::with_capacity(max_decals),
            particles: Vec::with_capacity(max_particles),
            sprite_decals: Vec::with_capacity(max_sprite_decals),
            sprite_effects: Vec::with_capacity(max_sprite_fx),
            beams: Vec::with_capacity(1024),
            decal_cursor: 0,
            particle_cursor: 0,
            sprite_decal_cursor: 0,
            sprite_fx_cursor: 0,
            max_decals,
            max_particles,
            max_sprite_decals,
            max_sprite_fx,
            rng: FastRng::new(0xDEAD_BEEF_CAFE_BABEu64),
            emitter_clock: 0.0,
            trail_clock: 0.0,
        }
    }

    #[inline]
    pub(super) fn push_sprite_decal(&mut self, fx: SpriteEffect) {
        if self.sprite_decals.len() < self.max_sprite_decals {
            self.sprite_decals.push(fx);
        } else {
            self.sprite_decals[self.sprite_decal_cursor] = fx;
            self.sprite_decal_cursor = (self.sprite_decal_cursor + 1) % self.max_sprite_decals;
        }
    }

    #[inline]
    pub(super) fn push_sprite_fx(&mut self, fx: SpriteEffect) {
        if self.sprite_effects.len() < self.max_sprite_fx {
            self.sprite_effects.push(fx);
        } else {
            self.sprite_effects[self.sprite_fx_cursor] = fx;
            self.sprite_fx_cursor = (self.sprite_fx_cursor + 1) % self.max_sprite_fx;
        }
    }

    #[inline]
    pub(super) fn push_decal(&mut self, p: Particle) {
        if self.decals.len() < self.max_decals {
            self.decals.push(p);
        } else {
            self.decals[self.decal_cursor] = p;
            self.decal_cursor = (self.decal_cursor + 1) % self.max_decals;
        }
    }

    #[inline]
    pub(super) fn push_particle(&mut self, p: Particle) {
        if self.particles.len() < self.max_particles {
            self.particles.push(p);
        } else {
            self.particles[self.particle_cursor] = p;
            self.particle_cursor = (self.particle_cursor + 1) % self.max_particles;
        }
    }


    pub fn update(&mut self, dt: f32) {
        update_list(&mut self.decals, dt);
        update_list(&mut self.particles, dt);
        update_sprite_list(&mut self.sprite_decals, dt);
        update_sprite_list(&mut self.sprite_effects, dt);
        for b in &mut self.beams {
            b.life -= dt;
        }
        self.beams.retain(|b| b.life > 0.0);
    }
}

fn update_sprite_list(list: &mut Vec<SpriteEffect>, dt: f32) {
    let mut i = 0;
    while i < list.len() {
        let fx = &mut list[i];
        fx.life -= dt;
        if fx.life <= 0.0 {
            list.swap_remove(i);
            continue;
        }
        if fx.drag > 0.0 {
            let damp = (1.0 - fx.drag * dt).max(0.0);
            fx.vel *= damp;
        }
        fx.pos += fx.vel * dt;
        fx.angle += fx.spin * dt;
        fx.size = (fx.size + Vec2::splat(fx.grow * dt)).max(Vec2::splat(1.0));
        i += 1;
    }
}

fn update_list(list: &mut Vec<Particle>, dt: f32) {
    let mut i = 0;
    while i < list.len() {
        let p = &mut list[i];
        p.life -= dt;
        if p.life <= 0.0 {
            list.swap_remove(i);
            continue;
        }
        p.pos += p.vel * dt;
        p.size = (p.size + Vec2::splat(p.grow * dt)).max(Vec2::splat(0.5));
        i += 1;
    }
}


