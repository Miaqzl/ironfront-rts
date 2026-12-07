use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;
use ironfront_data::{DataRegistry, ImpactStyle, ProjectileKind};
use ironfront_sim::VfxEvent;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum SfxKind {
    Rifle = 0,
    Cannon = 1,
    Missile = 2,
    Laser = 3,
    Railgun = 4,
    ShieldHit = 5,
    ExplosionLand = 6,
    ExplosionWater = 7,
    UiClick = 8,
    OrderAck = 9,
}

const SFX_COUNT: usize = 10;

pub const SFX_FILENAMES: [&str; SFX_COUNT] = [
    "rifle",
    "cannon",
    "missile",
    "laser",
    "railgun",
    "shield_hit",
    "explosion_land",
    "explosion_water",
    "ui_click",
    "order_ack",
];

/// External-asset military SFX engine.
/// Loads all `.wav`, `.ogg`, or `.mp3` files from `assets/audio/` into RAM for zero-latency playback,
/// supporting both standard slots AND arbitrary modder-named clips (`sfx_fire`, `sfx_impact`, `sfx_death`)!
pub struct AudioEngine {
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    clips: [Option<Arc<[u8]>>; SFX_COUNT],
    last_played: [Instant; SFX_COUNT],
    /// Arbitrary modder-provided audio clips indexed by filename stem (e.g. `"tank_120mm"`).
    named_clips: HashMap<String, Arc<[u8]>>,
    named_last_played: HashMap<String, Instant>,
    pub master_volume: f32,
    pub sfx_volume: f32,
}

impl AudioEngine {
    pub fn new(assets_dir: &Path, master_volume: f32, sfx_volume: f32) -> Self {
        let (_stream, handle) = match OutputStream::try_default() {
            Ok((s, h)) => (Some(s), Some(h)),
            Err(e) => {
                log::warn!("Audio device unavailable ({e}); running muted.");
                (None, None)
            }
        };

        let mut engine = Self {
            _stream,
            handle,
            clips: std::array::from_fn(|_| None),
            last_played: [Instant::now() - Duration::from_secs(10); SFX_COUNT],
            named_clips: HashMap::new(),
            named_last_played: HashMap::new(),
            master_volume,
            sfx_volume,
        };
        engine.reload_from_dir(assets_dir);
        engine
    }

    /// Scan `assets/audio/` for standard clips AND any arbitrary custom `.wav`/`.ogg`/`.mp3` files.
    pub fn reload_from_dir(&mut self, assets_dir: &Path) {
        self.reload_from_dirs(assets_dir, &[]);
    }

    /// Layered multi-mod audio reload: scans base `assets/audio/` followed by each enabled mod's `audio/` folder.
    pub fn reload_from_dirs(&mut self, assets_dir: &Path, mod_roots: &[PathBuf]) {
        let audio_dir = assets_dir.join("audio");
        let _ = fs::create_dir_all(&audio_dir);
        self.named_clips.clear();
        self.named_last_played.clear();

        let mut scan_dirs = vec![audio_dir.clone()];
        for mroot in mod_roots {
            let ma = mroot.join("audio");
            if ma.exists() {
                scan_dirs.push(ma);
            }
        }
        for dir in &scan_dirs {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_file() {
                        continue;
                    }
                    let ext = path
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if !matches!(ext.as_str(), "wav" | "ogg" | "mp3") {
                        continue;
                    }
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if let Ok(bytes) = fs::read(&path) {
                        self.named_clips.insert(stem.to_string(), Arc::from(bytes));
                    }
                }
            }
        }

        let mut loaded = 0usize;
        for (i, stem) in SFX_FILENAMES.iter().enumerate() {
            self.clips[i] = self.named_clips.get(*stem).cloned();
            if self.clips[i].is_some() {
                loaded += 1;
            } else {
                // Keep direct check for fallback clarity
                for ext in ["wav", "ogg", "mp3"] {
                    let path: PathBuf = audio_dir.join(format!("{stem}.{ext}"));
                    if path.exists() {
                        if let Ok(bytes) = fs::read(&path) {
                            let arc: Arc<[u8]> = Arc::from(bytes);
                            self.clips[i] = Some(arc.clone());
                            self.named_clips.insert((*stem).to_string(), arc);
                            loaded += 1;
                            break;
                        }
                    }
                }
            }
        }
        log::info!(
            "AudioEngine ready: {loaded}/{SFX_COUNT} core clips + {} total named audio clips from {:?}.",
            self.named_clips.len(),
            audio_dir
        );
    }

    pub fn play_ui(&mut self, kind: SfxKind) {
        self.play_internal(kind, 0.55, Duration::from_millis(40));
    }

    pub fn consume_vfx_events(
        &mut self,
        events: &[VfxEvent],
        registry: &DataRegistry,
        cam_pos: Vec2,
        cam_zoom: f32,
    ) {
        if self.handle.is_none() || self.master_volume * self.sfx_volume <= 0.01 {
            return;
        }
        let hear_radius = (1100.0 / cam_zoom.max(0.25)).min(2600.0);
        let hear_r2 = hear_radius * hear_radius;

        for &ev in events {
            match ev {
                VfxEvent::CustomSfx {
                    pos,
                    def_id,
                    weapon_idx,
                    is_death,
                } => {
                    let d2 = cam_pos.distance_squared(pos);
                    if d2 > hear_r2 {
                        continue;
                    }
                    let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
                    let def = registry.get(def_id);
                    let clip_name = if is_death {
                        def.sfx_death.as_deref()
                    } else {
                        def.weapons
                            .get(weapon_idx as usize)
                            .and_then(|w| w.sfx_impact.as_deref())
                    };
                    if let Some(key) = clip_name {
                        self.play_named(key, 0.65 * atten, Duration::from_millis(75));
                    }
                }
                VfxEvent::MuzzleFlash {
                    pos,
                    kind,
                    scale,
                    def_id,
                    weapon_idx,
                    ..
                } => {
                    let d2 = cam_pos.distance_squared(pos);
                    if d2 > hear_r2 {
                        continue;
                    }
                    let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
                    let custom = registry
                        .get(def_id)
                        .weapons
                        .get(weapon_idx as usize)
                        .and_then(|w| w.sfx_fire.as_deref());
                    if let Some(key) = custom {
                        if self.play_named(key, 0.55 * scale.min(1.4) * atten, Duration::from_millis(65))
                        {
                            continue;
                        }
                    }
                    let (sfx, base_gain, min_gap_ms) = match kind {
                        ProjectileKind::Bullet => (SfxKind::Rifle, 0.30 * scale.min(1.2), 55),
                        ProjectileKind::Shell | ProjectileKind::Bomb => {
                            (SfxKind::Cannon, 0.55 * scale.min(1.4), 90)
                        }
                        ProjectileKind::Missile | ProjectileKind::Torpedo => {
                            (SfxKind::Missile, 0.38, 95)
                        }
                        ProjectileKind::Laser | ProjectileKind::Plasma => (SfxKind::Laser, 0.36, 70),
                        ProjectileKind::Railgun => (SfxKind::Railgun, 0.65, 110),
                    };
                    self.play_internal(sfx, base_gain * atten, Duration::from_millis(min_gap_ms));
                }
                VfxEvent::PointDefenseBeam { from, .. } => {
                    let d2 = cam_pos.distance_squared(from);
                    if d2 <= hear_r2 {
                        let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
                        self.play_internal(SfxKind::Laser, 0.28 * atten, Duration::from_millis(65));
                    }
                }
                VfxEvent::ShieldHit { pos, .. } => {
                    let d2 = cam_pos.distance_squared(pos);
                    if d2 <= hear_r2 {
                        let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
                        self.play_internal(
                            SfxKind::ShieldHit,
                            0.36 * atten,
                            Duration::from_millis(85),
                        );
                    }
                }
                VfxEvent::HitscanBeam { from, .. } => {
                    let d2 = cam_pos.distance_squared(from);
                    if d2 <= hear_r2 {
                        let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
                        self.play_internal(SfxKind::Laser, 0.34 * atten, Duration::from_millis(65));
                    }
                }
                VfxEvent::OrdnanceImpact {
                    pos,
                    style,
                    radius,
                    on_water,
                    ..
                } => {
                    let d2 = cam_pos.distance_squared(pos);
                    if d2 <= hear_r2 {
                        let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
                        let (k, gain, gap_ms) = match style {
                            ImpactStyle::LightSpark => (
                                if on_water {
                                    SfxKind::ExplosionWater
                                } else {
                                    SfxKind::Rifle
                                },
                                0.14,
                                90,
                            ),
                            ImpactStyle::MediumHe => (
                                if on_water {
                                    SfxKind::ExplosionWater
                                } else {
                                    SfxKind::ExplosionLand
                                },
                                (0.34 + radius * 0.008).min(0.62),
                                85,
                            ),
                            ImpactStyle::HeavyOrdnance => (
                                if on_water {
                                    SfxKind::ExplosionWater
                                } else {
                                    SfxKind::ExplosionLand
                                },
                                (0.58 + radius * 0.010).min(0.88),
                                95,
                            ),
                            ImpactStyle::RailgunArc => (SfxKind::Railgun, 0.46, 95),
                            ImpactStyle::MissileBlast => (
                                if on_water {
                                    SfxKind::ExplosionWater
                                } else {
                                    SfxKind::ExplosionLand
                                },
                                (0.44 + radius * 0.009).min(0.76),
                                85,
                            ),
                            ImpactStyle::TorpedoGeyser => (
                                SfxKind::ExplosionWater,
                                (0.60 + radius * 0.010).min(0.88),
                                95,
                            ),
                            ImpactStyle::BeamBurn => (SfxKind::Laser, 0.18, 95),
                        };
                        self.play_internal(k, gain * atten, Duration::from_millis(gap_ms));
                    }
                }
                VfxEvent::Explosion {
                    pos,
                    radius,
                    on_water,
                } => {
                    let d2 = cam_pos.distance_squared(pos);
                    if d2 <= hear_r2 {
                        let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
                        let k = if on_water {
                            SfxKind::ExplosionWater
                        } else {
                            SfxKind::ExplosionLand
                        };
                        self.play_internal(
                            k,
                            (0.38 + radius * 0.012).min(0.80) * atten,
                            Duration::from_millis(85),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn play_named(&mut self, key: &str, gain: f32, min_gap: Duration) -> bool {
        let Some(handle) = &self.handle else {
            return false;
        };
        let Some(bytes) = self.named_clips.get(key).cloned() else {
            return false;
        };
        let now = Instant::now();
        if let Some(&last) = self.named_last_played.get(key) {
            if now.duration_since(last) < min_gap {
                return true;
            }
        }
        self.named_last_played.insert(key.to_string(), now);
        let vol = (gain * self.master_volume * self.sfx_volume).clamp(0.0, 1.0);
        if vol <= 0.005 {
            return true;
        }
        if let Ok(source) = Decoder::new(Cursor::new(bytes)) {
            if let Ok(sink) = Sink::try_new(handle) {
                sink.set_volume(vol);
                sink.append(source);
                sink.detach();
            }
        }
        true
    }

    fn play_internal(&mut self, kind: SfxKind, gain: f32, min_gap: Duration) {
        let Some(handle) = &self.handle else {
            return;
        };
        let idx = kind as usize;
        let Some(bytes) = self.clips[idx].clone() else {
            return;
        };
        let now = Instant::now();
        if now.duration_since(self.last_played[idx]) < min_gap {
            return;
        }
        self.last_played[idx] = now;

        let vol = (gain * self.master_volume * self.sfx_volume).clamp(0.0, 1.0);
        if vol <= 0.005 {
            return;
        }
        if let Ok(source) = Decoder::new(Cursor::new(bytes)) {
            if let Ok(sink) = Sink::try_new(handle) {
                sink.set_volume(vol);
                sink.append(source);
                sink.detach();
            }
        }
    }
}
