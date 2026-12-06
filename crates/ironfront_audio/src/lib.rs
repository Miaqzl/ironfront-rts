use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;
use ironfront_data::ProjectileKind;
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
/// Loads real `.wav`, `.ogg`, or `.mp3` files from `assets/audio/` into RAM for zero-latency playback.
/// Missing files stay silent (no robotic code-synthesized beeps!).
pub struct AudioEngine {
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    /// Raw encoded audio file bytes cached in RAM for zero-copy multi-voice decoding.
    clips: [Option<Arc<[u8]>>; SFX_COUNT],
    last_played: [Instant; SFX_COUNT],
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
            master_volume,
            sfx_volume,
        };
        engine.reload_from_dir(assets_dir);
        engine
    }

    /// Scan `assets/audio/` for `<name>.wav`, `<name>.ogg`, or `<name>.mp3`.
    pub fn reload_from_dir(&mut self, assets_dir: &Path) {
        let audio_dir = assets_dir.join("audio");
        let _ = fs::create_dir_all(&audio_dir);
        let mut loaded = 0usize;

        for (i, stem) in SFX_FILENAMES.iter().enumerate() {
            self.clips[i] = None;
            for ext in ["wav", "ogg", "mp3"] {
                let path: PathBuf = audio_dir.join(format!("{stem}.{ext}"));
                if path.exists() {
                    if let Ok(bytes) = fs::read(&path) {
                        self.clips[i] = Some(Arc::from(bytes));
                        loaded += 1;
                        log::info!("Loaded external SFX: {:?}", path);
                        break;
                    }
                }
            }
        }
        log::info!(
            "AudioEngine ready: {loaded}/{SFX_COUNT} external audio files loaded from {:?}.",
            audio_dir
        );
    }

    pub fn play_ui(&mut self, kind: SfxKind) {
        self.play_internal(kind, 0.55, Duration::from_millis(40));
    }

    pub fn consume_vfx_events(&mut self, events: &[VfxEvent], cam_pos: Vec2, cam_zoom: f32) {
        if self.handle.is_none() || self.master_volume * self.sfx_volume <= 0.01 {
            return;
        }
        let hear_radius = (1100.0 / cam_zoom.max(0.25)).min(2600.0);
        let hear_r2 = hear_radius * hear_radius;

        for &ev in events {
            let (kind, pos, base_gain, min_gap_ms) = match ev {
                VfxEvent::MuzzleFlash {
                    pos, kind, scale, ..
                } => match kind {
                    ProjectileKind::Bullet => (SfxKind::Rifle, pos, 0.30 * scale.min(1.2), 55),
                    ProjectileKind::Shell | ProjectileKind::Bomb => {
                        (SfxKind::Cannon, pos, 0.55 * scale.min(1.4), 90)
                    }
                    ProjectileKind::Missile | ProjectileKind::Torpedo => {
                        (SfxKind::Missile, pos, 0.38, 95)
                    }
                    ProjectileKind::Laser | ProjectileKind::Plasma => {
                        (SfxKind::Laser, pos, 0.36, 70)
                    }
                    ProjectileKind::Railgun => (SfxKind::Railgun, pos, 0.65, 110),
                },
                VfxEvent::PointDefenseBeam { from, .. } => (SfxKind::Laser, from, 0.28, 65),
                VfxEvent::ShieldHit { pos, .. } => (SfxKind::ShieldHit, pos, 0.36, 85),
                VfxEvent::Explosion {
                    pos,
                    radius,
                    on_water,
                } => {
                    let k = if on_water {
                        SfxKind::ExplosionWater
                    } else {
                        SfxKind::ExplosionLand
                    };
                    (k, pos, (0.38 + radius * 0.012).min(0.80), 85)
                }
                _ => continue,
            };

            let d2 = cam_pos.distance_squared(pos);
            if d2 > hear_r2 {
                continue;
            }
            let atten = (1.0 - (d2.sqrt() / hear_radius)).powi(2).clamp(0.05, 1.0);
            self.play_internal(kind, base_gain * atten, Duration::from_millis(min_gap_ms));
        }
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
