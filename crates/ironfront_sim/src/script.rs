use std::sync::{Arc, Mutex};

use glam::Vec2;
use ironfront_core::{FactionId, FastRng, MAX_FACTIONS, MAX_RESOURCES};
use ironfront_data::DataRegistry;
use rhai::{Dynamic, Engine, Scope, AST};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

/// Custom alert pushed by a Mod script (`api.push_alert(...)`) for display in the HUD ticker & minimap ping.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModCustomAlert {
    pub faction: FactionId,
    pub message: String,
    pub pos: Vec2,
}

/// Runtime dynamic state for Mod declarative UI panels (`ui/panels/*.toml`), synchronized from `SimWorld` to HUD!
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModUiRuntime {
    pub panel_visible: FxHashMap<String, bool>,
    /// Keyed by `"{panel_id}:{widget_id}"`.
    pub widget_text: FxHashMap<String, String>,
    pub widget_progress: FxHashMap<String, f32>,
    pub widget_visible: FxHashMap<String, bool>,
    /// Ephemeral center-top toast banners (`(text, remaining_secs)`).
    pub toasts: Vec<(String, f32)>,
    /// Script-pushed custom battlefield alerts (drained each frame by HUD).
    #[serde(skip)]
    pub pending_alerts: Vec<ModCustomAlert>,
}

impl ModUiRuntime {
    pub fn tick(&mut self, dt: f32) {
        for (_, t) in &mut self.toasts {
            *t -= dt;
        }
        self.toasts.retain(|(_, t)| *t > 0.0);
    }

    pub fn is_panel_visible(&self, panel_id: &str, default_vis: bool) -> bool {
        self.panel_visible.get(panel_id).copied().unwrap_or(default_vis)
    }

    pub fn get_text<'a>(&'a self, panel_id: &str, widget_id: &str, default: &'a str) -> &'a str {
        let key = format!("{panel_id}:{widget_id}");
        self.widget_text.get(&key).map(|s| s.as_str()).unwrap_or(default)
    }

    pub fn get_progress(&self, panel_id: &str, widget_id: &str, default: f32) -> f32 {
        let key = format!("{panel_id}:{widget_id}");
        self.widget_progress.get(&key).copied().unwrap_or(default)
    }

    pub fn is_widget_visible(&self, panel_id: &str, widget_id: &str, default_vis: bool) -> bool {
        let key = format!("{panel_id}:{widget_id}");
        self.widget_visible.get(&key).copied().unwrap_or(default_vis)
    }
}

/// Repeating or one-shot timer registered by a Mod script via `api.set_timer(id, secs, repeat)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptTimer {
    pub id: String,
    pub interval: f32,
    pub remaining: f32,
    pub repeat: bool,
}

/// Deterministic world mutations queued by a Rhai script during an event hook and applied immediately afterward.
#[derive(Debug, Clone)]
pub enum ScriptEffect {
    AddResource {
        faction: FactionId,
        res_id: String,
        amount: f32,
    },
    SpendResource {
        faction: FactionId,
        res_id: String,
        amount: f32,
    },
    SpawnUnit {
        def_name: String,
        faction: FactionId,
        pos: Vec2,
    },
    DealAreaDamage {
        src_faction: FactionId,
        pos: Vec2,
        radius: f32,
        damage: f32,
        armor_pen: f32,
    },
    SpawnExplosion {
        pos: Vec2,
        radius: f32,
    },
    PushAlert {
        faction: FactionId,
        message: String,
        pos: Vec2,
    },
    DeclareVictory {
        winning_team: u8,
    },
    SetTimer {
        id: String,
        seconds: f32,
        repeat: bool,
    },
    UiSetPanelVisible {
        panel_id: String,
        visible: bool,
    },
    UiSetText {
        panel_id: String,
        widget_id: String,
        text: String,
    },
    UiSetProgress {
        panel_id: String,
        widget_id: String,
        value: f32,
    },
    UiSetVisible {
        panel_id: String,
        widget_id: String,
        visible: bool,
    },
    UiShowToast {
        text: String,
        seconds: f32,
    },
}

/// Read-only world snapshot passed into a script hook invocation.
pub struct ScriptWorldSnapshot {
    pub tick: u64,
    pub world_width: f32,
    pub world_height: f32,
    pub resources: [[f32; MAX_RESOURCES]; MAX_FACTIONS],
    pub resource_names: Vec<String>,
    pub unit_counts: FxHashMap<(u8, String), i64>,
    pub faction_spawns: [Vec2; MAX_FACTIONS],
}

struct ScriptCtxInner {
    snap: ScriptWorldSnapshot,
    rng: FastRng,
    vars: FxHashMap<String, f64>,
    str_vars: FxHashMap<String, String>,
    effects: Vec<ScriptEffect>,
}

/// Safe handle exposed as `api` inside Rhai Mod scripts.
#[derive(Clone)]
pub struct ScriptApi {
    inner: Arc<Mutex<ScriptCtxInner>>,
}

impl ScriptApi {
    fn tick(&mut self) -> i64 {
        self.inner.lock().map_or(0, |g| g.snap.tick as i64)
    }
    fn world_width(&mut self) -> f64 {
        self.inner.lock().map_or(5120.0, |g| g.snap.world_width as f64)
    }
    fn world_height(&mut self) -> f64 {
        self.inner.lock().map_or(5120.0, |g| g.snap.world_height as f64)
    }
    fn spawn_x(&mut self, faction: i64) -> f64 {
        let f = (faction.clamp(0, (MAX_FACTIONS - 1) as i64)) as usize;
        self.inner.lock().map_or(512.0, |g| g.snap.faction_spawns[f].x as f64)
    }
    fn spawn_y(&mut self, faction: i64) -> f64 {
        let f = (faction.clamp(0, (MAX_FACTIONS - 1) as i64)) as usize;
        self.inner.lock().map_or(512.0, |g| g.snap.faction_spawns[f].y as f64)
    }
    fn get_resource(&mut self, faction: i64, res_id: &str) -> f64 {
        let Ok(g) = self.inner.lock() else {
            return 0.0;
        };
        let f = faction as usize;
        if f >= MAX_FACTIONS {
            return 0.0;
        }
        if let Some(slot) = g.snap.resource_names.iter().position(|r| r == res_id) {
            g.snap.resources[f][slot] as f64
        } else {
            0.0
        }
    }
    fn add_resource(&mut self, faction: i64, res_id: &str, amount: f64) {
        if let Ok(mut g) = self.inner.lock() {
            if (0..MAX_FACTIONS as i64).contains(&faction) {
                let f = faction as usize;
                if let Some(slot) = g.snap.resource_names.iter().position(|r| r == res_id) {
                    g.snap.resources[f][slot] += amount as f32;
                }
                g.effects.push(ScriptEffect::AddResource {
                    faction: FactionId(faction as u8),
                    res_id: res_id.to_string(),
                    amount: amount as f32,
                });
            }
        }
    }
    fn spend_resource(&mut self, faction: i64, res_id: &str, amount: f64) -> bool {
        let Ok(mut g) = self.inner.lock() else {
            return false;
        };
        if !(0..MAX_FACTIONS as i64).contains(&faction) {
            return false;
        }
        let f = faction as usize;
        if let Some(slot) = g.snap.resource_names.iter().position(|r| r == res_id) {
            if g.snap.resources[f][slot] >= amount as f32 {
                g.snap.resources[f][slot] -= amount as f32;
                g.effects.push(ScriptEffect::SpendResource {
                    faction: FactionId(faction as u8),
                    res_id: res_id.to_string(),
                    amount: amount as f32,
                });
                return true;
            }
        }
        false
    }
    fn count_units(&mut self, faction: i64, def_name: &str) -> i64 {
        let Ok(g) = self.inner.lock() else {
            return 0;
        };
        if !(0..MAX_FACTIONS as i64).contains(&faction) {
            return 0;
        }
        g.snap
            .unit_counts
            .get(&(faction as u8, def_name.to_string()))
            .copied()
            .unwrap_or(0)
    }
    fn spawn_unit(&mut self, def_name: &str, faction: i64, x: f64, y: f64) {
        if let Ok(mut g) = self.inner.lock() {
            if (0..MAX_FACTIONS as i64).contains(&faction) {
                g.effects.push(ScriptEffect::SpawnUnit {
                    def_name: def_name.to_string(),
                    faction: FactionId(faction as u8),
                    pos: Vec2::new(x as f32, y as f32),
                });
            }
        }
    }
    fn deal_area_damage(
        &mut self,
        src_faction: i64,
        x: f64,
        y: f64,
        radius: f64,
        damage: f64,
        armor_pen: f64,
    ) {
        if let Ok(mut g) = self.inner.lock() {
            if (0..MAX_FACTIONS as i64).contains(&src_faction) {
                g.effects.push(ScriptEffect::DealAreaDamage {
                    src_faction: FactionId(src_faction as u8),
                    pos: Vec2::new(x as f32, y as f32),
                    radius: radius.clamp(4.0, 600.0) as f32,
                    damage: damage.clamp(0.0, 50_000.0) as f32,
                    armor_pen: armor_pen.clamp(0.0, 200.0) as f32,
                });
            }
        }
    }
    fn spawn_explosion(&mut self, x: f64, y: f64, radius: f64) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::SpawnExplosion {
                pos: Vec2::new(x as f32, y as f32),
                radius: radius.clamp(8.0, 180.0) as f32,
            });
        }
    }
    fn push_alert(&mut self, faction: i64, msg: &str, x: f64, y: f64) {
        if let Ok(mut g) = self.inner.lock() {
            if (0..MAX_FACTIONS as i64).contains(&faction) {
                g.effects.push(ScriptEffect::PushAlert {
                    faction: FactionId(faction as u8),
                    message: msg.to_string(),
                    pos: Vec2::new(x as f32, y as f32),
                });
            }
        }
    }
    fn declare_victory(&mut self, winning_team: i64) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::DeclareVictory {
                winning_team: winning_team.clamp(0, 255) as u8,
            });
        }
    }
    fn set_timer(&mut self, id: &str, seconds: f64, repeat: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::SetTimer {
                id: id.to_string(),
                seconds: seconds.clamp(0.1, 3600.0) as f32,
                repeat,
            });
        }
    }
    fn get_var(&mut self, key: &str) -> f64 {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.vars.get(key).copied())
            .unwrap_or(0.0)
    }
    fn set_var(&mut self, key: &str, val: f64) {
        if let Ok(mut g) = self.inner.lock() {
            g.vars.insert(key.to_string(), val);
        }
    }
    fn get_str(&mut self, key: &str) -> String {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.str_vars.get(key).cloned())
            .unwrap_or_default()
    }
    fn set_str(&mut self, key: &str, val: &str) {
        if let Ok(mut g) = self.inner.lock() {
            g.str_vars.insert(key.to_string(), val.to_string());
        }
    }
    fn rand_range(&mut self, lo: f64, hi: f64) -> f64 {
        self.inner
            .lock()
            .map_or(lo, |mut g| g.rng.range_f32(lo as f32, hi as f32) as f64)
    }
    fn ui_set_panel_visible(&mut self, panel_id: &str, visible: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::UiSetPanelVisible {
                panel_id: panel_id.to_string(),
                visible,
            });
        }
    }
    fn ui_set_text(&mut self, panel_id: &str, widget_id: &str, text: &str) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::UiSetText {
                panel_id: panel_id.to_string(),
                widget_id: widget_id.to_string(),
                text: text.to_string(),
            });
        }
    }
    fn ui_set_progress(&mut self, panel_id: &str, widget_id: &str, value: f64) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::UiSetProgress {
                panel_id: panel_id.to_string(),
                widget_id: widget_id.to_string(),
                value: value.clamp(0.0, 1.0) as f32,
            });
        }
    }
    fn ui_set_visible(&mut self, panel_id: &str, widget_id: &str, visible: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::UiSetVisible {
                panel_id: panel_id.to_string(),
                widget_id: widget_id.to_string(),
                visible,
            });
        }
    }
    fn ui_show_toast(&mut self, text: &str, seconds: f64) {
        if let Ok(mut g) = self.inner.lock() {
            g.effects.push(ScriptEffect::UiShowToast {
                text: text.to_string(),
                seconds: seconds.clamp(0.5, 20.0) as f32,
            });
        }
    }
}

/// Serializable snapshot of `ModScriptEngine` runtime state for lossless Campaign/Mod Save & Load!
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptSaveState {
    pub timers: Vec<ScriptTimer>,
    pub vars: FxHashMap<String, f64>,
    pub str_vars: FxHashMap<String, String>,
    pub started: bool,
}

/// Sandboxed Rhai Mod Event Script Engine (zero filesystem/network access, strict operation quota!).
pub struct ModScriptEngine {
    engine: Engine,
    compiled: Vec<(String, AST)>,
    pub timers: Vec<ScriptTimer>,
    pub vars: FxHashMap<String, f64>,
    pub str_vars: FxHashMap<String, String>,
    pub started: bool,
}

impl Default for ModScriptEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ModScriptEngine {
    pub fn new() -> Self {
        let mut engine = Engine::new();
        // Hard anti-freeze sandbox limits: a buggy mod script can NEVER hang the 60 FPS game loop!
        engine.set_max_operations(50_000);
        engine.set_max_call_levels(24);
        engine.set_max_expr_depths(32, 32);
        engine.set_max_string_size(4096);
        engine.set_max_array_size(512);
        engine.set_max_map_size(256);

        engine
            .register_type_with_name::<ScriptApi>("ScriptApi")
            .register_fn("tick", ScriptApi::tick)
            .register_fn("world_width", ScriptApi::world_width)
            .register_fn("world_height", ScriptApi::world_height)
            .register_fn("spawn_x", ScriptApi::spawn_x)
            .register_fn("spawn_y", ScriptApi::spawn_y)
            .register_fn("get_resource", ScriptApi::get_resource)
            .register_fn("add_resource", ScriptApi::add_resource)
            .register_fn("spend_resource", ScriptApi::spend_resource)
            .register_fn("count_units", ScriptApi::count_units)
            .register_fn("spawn_unit", ScriptApi::spawn_unit)
            .register_fn("deal_area_damage", ScriptApi::deal_area_damage)
            .register_fn("spawn_explosion", ScriptApi::spawn_explosion)
            .register_fn("push_alert", ScriptApi::push_alert)
            .register_fn("declare_victory", ScriptApi::declare_victory)
            .register_fn("set_timer", ScriptApi::set_timer)
            .register_fn("get_var", ScriptApi::get_var)
            .register_fn("set_var", ScriptApi::set_var)
            .register_fn("get_str", ScriptApi::get_str)
            .register_fn("set_str", ScriptApi::set_str)
            .register_fn("rand_range", ScriptApi::rand_range)
            .register_fn("ui_set_panel_visible", ScriptApi::ui_set_panel_visible)
            .register_fn("ui_set_text", ScriptApi::ui_set_text)
            .register_fn("ui_set_progress", ScriptApi::ui_set_progress)
            .register_fn("ui_set_visible", ScriptApi::ui_set_visible)
            .register_fn("ui_show_toast", ScriptApi::ui_show_toast);

        Self {
            engine,
            compiled: Vec::new(),
            timers: Vec::new(),
            vars: FxHashMap::default(),
            str_vars: FxHashMap::default(),
            started: false,
        }
    }

    pub fn load_from_registry(&mut self, registry: &DataRegistry) {
        self.compiled.clear();
        self.timers.clear();
        self.vars.clear();
        self.str_vars.clear();
        self.started = false;
        self.compile_registry_scripts(registry);
    }

    /// Recompile scripts from `registry` while restoring saved variables, timers & `started` flag!
    pub fn restore_from_save(&mut self, state: ScriptSaveState, registry: &DataRegistry) {
        self.compiled.clear();
        self.compile_registry_scripts(registry);
        self.timers = state.timers;
        self.vars = state.vars;
        self.str_vars = state.str_vars;
        self.started = state.started;
    }

    pub fn to_save_state(&self) -> ScriptSaveState {
        ScriptSaveState {
            timers: self.timers.clone(),
            vars: self.vars.clone(),
            str_vars: self.str_vars.clone(),
            started: self.started,
        }
    }

    fn compile_registry_scripts(&mut self, registry: &DataRegistry) {
        for s in &registry.scripts {
            match self.engine.compile(&s.source) {
                Ok(ast) => {
                    log::info!("Compiled sandboxed Rhai mod script '{}'", s.id);
                    self.compiled.push((s.id.clone(), ast));
                }
                Err(e) => {
                    log::error!("Failed compiling mod script '{}': {e}", s.id);
                }
            }
        }
    }

    #[inline]
    pub fn has_scripts(&self) -> bool {
        !self.compiled.is_empty()
    }

    /// Invoke an event hook function (e.g. `on_match_start`, `on_timer`, `on_ui_action`, `on_ability_cast`, `on_unit_killed`)
    /// across all compiled mod scripts that define it, returning all queued deterministic `ScriptEffect`s.
    pub fn invoke_hook(
        &mut self,
        fn_name: &str,
        extra_args: Vec<Dynamic>,
        snap: ScriptWorldSnapshot,
        rng: &mut FastRng,
    ) -> Vec<ScriptEffect> {
        if self.compiled.is_empty() {
            return Vec::new();
        }
        let inner = Arc::new(Mutex::new(ScriptCtxInner {
            snap,
            rng: *rng,
            vars: std::mem::take(&mut self.vars),
            str_vars: std::mem::take(&mut self.str_vars),
            effects: Vec::new(),
        }));
        let api = ScriptApi {
            inner: inner.clone(),
        };

        for (sid, ast) in &self.compiled {
            // Check whether this script defines `fn_name` with arity (1 + extra_args.len())
            let want_arity = 1 + extra_args.len();
            let has_fn = ast
                .iter_functions()
                .any(|f| f.name == fn_name && f.params.len() == want_arity);
            if !has_fn {
                continue;
            }
            let mut scope = Scope::new();
            let mut args = Vec::with_capacity(want_arity);
            args.push(Dynamic::from(api.clone()));
            args.extend(extra_args.iter().cloned());
            let opts = rhai::CallFnOptions::new().eval_ast(false).rewind_scope(false);
            if let Err(err) = self
                .engine
                .call_fn_with_options::<Dynamic>(opts, &mut scope, ast, fn_name, args)
            {
                log::warn!("Mod script '{}' error in {}(): {}", sid, fn_name, err);
            }
        }

        let mut g = inner.lock().unwrap();
        *rng = g.rng;
        self.vars = std::mem::take(&mut g.vars);
        self.str_vars = std::mem::take(&mut g.str_vars);
        std::mem::take(&mut g.effects)
    }

    pub fn upsert_timer(&mut self, id: String, seconds: f32, repeat: bool) {
        if let Some(t) = self.timers.iter_mut().find(|t| t.id == id) {
            t.interval = seconds;
            t.remaining = seconds;
            t.repeat = repeat;
        } else {
            self.timers.push(ScriptTimer {
                id,
                interval: seconds,
                remaining: seconds,
                repeat,
            });
        }
    }

    pub fn advance_timers(&mut self, dt: f32) -> Vec<String> {
        let mut fired = Vec::new();
        let mut i = 0;
        while i < self.timers.len() {
            self.timers[i].remaining -= dt;
            if self.timers[i].remaining <= 0.0 {
                fired.push(self.timers[i].id.clone());
                if self.timers[i].repeat {
                    self.timers[i].remaining += self.timers[i].interval.max(0.1);
                    i += 1;
                } else {
                    self.timers.swap_remove(i);
                }
            } else {
                i += 1;
            }
        }
        fired
    }
}
