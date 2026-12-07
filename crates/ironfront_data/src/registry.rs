use std::fs;
use std::path::{Path, PathBuf};

use ironfront_core::{UnitDefId, MAX_RESOURCES};
use rustc_hash::FxHashMap;

use crate::modding::{
    discover_mods, merge_toml_values, GameRules, ModManifest, ModScriptDef, ResourceDef,
    ResourcesFile, UiPanelDef, UiThemeConfig,
};
use crate::{AmmoDef, EffectTemplate, UnitDef};

/// Immutable runtime registry of all unit, building, projectile/ammo, VFX, rules, multi-resource, UI, and script definitions.
/// Supports layered multi-mod overlays with partial TOML patching!
#[derive(Debug, Default)]
pub struct DataRegistry {
    defs: Vec<UnitDef>,
    by_name: FxHashMap<String, UnitDefId>,
    /// Resolved production indices (parallel to `defs[i].can_produce`).
    resolved_production: Vec<Vec<UnitDefId>>,
    /// Standalone ammunition definitions loaded from `assets/projectiles/*.toml` + enabled mods!
    ammos: FxHashMap<String, AmmoDef>,
    /// Reusable VFX templates loaded from `assets/effects/*.toml` + enabled mods.
    effects: FxHashMap<String, EffectTemplate>,
    /// Moddable global combat/veterancy/economy/victory rules (`rules.toml`).
    pub rules: GameRules,
    /// Custom multi-resource definitions (`resources.toml`; index 0 is always `credits`).
    pub resources: Vec<ResourceDef>,
    resource_by_name: FxHashMap<String, usize>,
    /// Moddable UI theme colors & rounding (`ui/theme.toml`).
    pub ui_theme: UiThemeConfig,
    /// Declarative custom HUD panels (`ui/panels/*.toml`).
    pub ui_panels: Vec<UiPanelDef>,
    /// Sandboxed Rhai event scripts (`scripts/*.rhai`).
    pub scripts: Vec<ModScriptDef>,
    /// Active enabled mod manifests (in load order).
    pub active_mods: Vec<ModManifest>,
    /// Active mod root directories (for layering custom sprites & audio).
    pub mod_asset_roots: Vec<PathBuf>,
}

impl DataRegistry {
    /// Load base `assets/` only (backwards-compatible entry point for headless tests & tools).
    pub fn load_from_dir(assets_dir: &Path) -> Result<Self, String> {
        Self::load_with_mod_roots(assets_dir, &[])
    }

    /// Load base `assets/` + all enabled mods from `mods_dir` (`mods/enabled_mods.toml`) in load order!
    pub fn load_with_mods(assets_dir: &Path, mods_dir: &Path) -> Result<Self, String> {
        let discovered = discover_mods(mods_dir);
        let enabled: Vec<(ModManifest, PathBuf)> = discovered
            .into_iter()
            .filter(|m| m.enabled)
            .map(|m| (m.manifest, m.root_dir))
            .collect();
        Self::load_with_mod_roots(assets_dir, &enabled)
    }

    /// Load base `assets/` followed by an explicit ordered list of `(ModManifest, root_dir)` overlays.
    pub fn load_with_mod_roots(
        assets_dir: &Path,
        mods: &[(ModManifest, PathBuf)],
    ) -> Result<Self, String> {
        // 1. Collect & deep-merge unit/building TOMLs by `id` (supports partial Mod patches!)
        let mut unit_tables: FxHashMap<String, toml::Value> = FxHashMap::default();
        let mut ammo_tables: FxHashMap<String, toml::Value> = FxHashMap::default();
        let mut effect_tables: FxHashMap<String, toml::Value> = FxHashMap::default();
        let mut rules_val: toml::Value =
            toml::Value::try_from(GameRules::default()).unwrap_or(toml::Value::Table(Default::default()));
        let mut theme_val: toml::Value =
            toml::Value::try_from(UiThemeConfig::default()).unwrap_or(toml::Value::Table(Default::default()));
        let mut resource_order: Vec<String> = vec!["credits".to_string()];
        let mut resource_map: FxHashMap<String, ResourceDef> = FxHashMap::default();
        resource_map.insert("credits".to_string(), ResourceDef::default_credits());
        let mut panel_order: Vec<String> = Vec::new();
        let mut panel_map: FxHashMap<String, UiPanelDef> = FxHashMap::default();
        let mut scripts: Vec<ModScriptDef> = Vec::new();

        // Build ordered layer list: base `assets/` first, then each enabled mod!
        let mut layers: Vec<(String, PathBuf)> = vec![("base".to_string(), assets_dir.to_path_buf())];
        for (manifest, root) in mods {
            layers.push((manifest.id.clone(), root.clone()));
        }

        for (layer_id, root) in &layers {
            // Units & buildings (full defs or partial patches keyed by `id`)
            for sub in ["units", "buildings"] {
                let dir = root.join(sub);
                if dir.exists() {
                    collect_merged_toml_by_id(&dir, &mut unit_tables)?;
                }
            }
            // Projectiles / standalone ammunition catalog (`assets/projectiles/*.toml`)
            let proj_dir = root.join("projectiles");
            if proj_dir.exists() {
                collect_merged_toml_by_id(&proj_dir, &mut ammo_tables)?;
            }
            // Effects
            let fx_dir = root.join("effects");
            if fx_dir.exists() {
                collect_merged_toml_by_id(&fx_dir, &mut effect_tables)?;
            }
            // Global rules.toml (deep merged!)
            let rules_path = root.join("rules.toml");
            if rules_path.exists() {
                let raw = fs::read_to_string(&rules_path)
                    .map_err(|e| format!("Failed reading {:?}: {e}", rules_path))?;
                let val: toml::Value = toml::from_str(&raw)
                    .map_err(|e| format!("Failed parsing {:?}: {e}", rules_path))?;
                merge_toml_values(&mut rules_val, val);
            }
            // Custom multi-resources (`resources.toml`)
            let res_path = root.join("resources.toml");
            if res_path.exists() {
                let raw = fs::read_to_string(&res_path)
                    .map_err(|e| format!("Failed reading {:?}: {e}", res_path))?;
                let rf: ResourcesFile = toml::from_str(&raw)
                    .map_err(|e| format!("Failed parsing {:?}: {e}", res_path))?;
                for r in rf.resources {
                    if !resource_map.contains_key(&r.id) {
                        if resource_order.len() < MAX_RESOURCES {
                            resource_order.push(r.id.clone());
                            resource_map.insert(r.id.clone(), r);
                        } else {
                            log::warn!(
                                "Ignoring resource '{}' (max {} resources supported)",
                                r.id,
                                MAX_RESOURCES
                            );
                        }
                    } else {
                        resource_map.insert(r.id.clone(), r);
                    }
                }
            }
            // UI Theme (`ui/theme.toml`, deep merged!)
            let theme_path = root.join("ui").join("theme.toml");
            if theme_path.exists() {
                let raw = fs::read_to_string(&theme_path)
                    .map_err(|e| format!("Failed reading {:?}: {e}", theme_path))?;
                let val: toml::Value = toml::from_str(&raw)
                    .map_err(|e| format!("Failed parsing {:?}: {e}", theme_path))?;
                merge_toml_values(&mut theme_val, val);
            }
            // Declarative UI panels (`ui/panels/*.toml`)
            let panels_dir = root.join("ui").join("panels");
            if panels_dir.exists() {
                collect_ui_panels(&panels_dir, &mut panel_order, &mut panel_map)?;
            }
            // Rhai event scripts (`scripts/*.rhai`)
            let scripts_dir = root.join("scripts");
            if scripts_dir.exists() {
                collect_scripts(&scripts_dir, layer_id, &mut scripts)?;
            }
        }

        // Deserialize merged units deterministically sorted by id
        let mut unit_keys: Vec<String> = unit_tables.keys().cloned().collect();
        unit_keys.sort();
        let mut registry = Self::default();
        for key in unit_keys {
            let val = unit_tables.remove(&key).unwrap();
            let def: UnitDef = val
                .try_into()
                .map_err(|e| format!("Failed deserializing merged unit '{}': {e}", key))?;
            let id = UnitDefId(registry.defs.len() as u16);
            registry.by_name.insert(def.id.clone(), id);
            registry.defs.push(def);
        }

        // Resolve can_produce strings to UnitDefIds
        registry.resolved_production = registry
            .defs
            .iter()
            .map(|d| {
                d.can_produce
                    .iter()
                    .filter_map(|name| {
                        let found = registry.by_name.get(name).copied();
                        if found.is_none() {
                            log::warn!("Unit '{}' references unknown producible '{}'", d.id, name);
                        }
                        found
                    })
                    .collect()
            })
            .collect();

        // Deserialize merged standalone ammunition catalog FIRST so weapons can inherit ammo defaults!
        for (key, val) in ammo_tables {
            let adef: AmmoDef = val
                .try_into()
                .map_err(|e| format!("Failed deserializing merged ammo '{}': {e}", key))?;
            registry.ammos.insert(adef.id.clone(), adef);
        }

        // Resolve referenced `ammo = "..."` presets onto every weapon (explicit weapon fields win!)
        for def in &mut registry.defs {
            for w in &mut def.weapons {
                if let Some(ref aid) = w.ammo {
                    if let Some(adef) = registry.ammos.get(aid) {
                        w.apply_ammo_def(adef);
                    } else {
                        log::warn!(
                            "Unit '{}' weapon '{}' references unknown ammo '{}'",
                            def.id,
                            w.name,
                            aid
                        );
                    }
                }
                if w.projectile_speed <= 0.01 {
                    w.projectile_speed = 420.0;
                }
            }
        }

        // Deserialize merged effects
        for (key, val) in effect_tables {
            let fx: EffectTemplate = val
                .try_into()
                .map_err(|e| format!("Failed deserializing merged effect '{}': {e}", key))?;
            registry.effects.insert(fx.id.clone(), fx);
        }

        registry.rules = rules_val
            .try_into()
            .map_err(|e| format!("Failed deserializing rules.toml: {e}"))?;
        registry.ui_theme = theme_val
            .try_into()
            .map_err(|e| format!("Failed deserializing ui/theme.toml: {e}"))?;

        for (slot, rid) in resource_order.into_iter().enumerate() {
            if let Some(rdef) = resource_map.remove(&rid) {
                registry.resource_by_name.insert(rdef.id.clone(), slot);
                registry.resources.push(rdef);
            }
        }
        for pid in panel_order {
            if let Some(pdef) = panel_map.remove(&pid) {
                registry.ui_panels.push(pdef);
            }
        }
        registry.scripts = scripts;
        registry.active_mods = mods.iter().map(|(m, _)| m.clone()).collect();
        registry.mod_asset_roots = mods.iter().map(|(_, p)| p.clone()).collect();

        log::info!(
            "Loaded {} units, {} ammos, {} effects, {} resources, {} UI panels, {} scripts ({} active mods).",
            registry.defs.len(),
            registry.ammos.len(),
            registry.effects.len(),
            registry.resources.len(),
            registry.ui_panels.len(),
            registry.scripts.len(),
            registry.active_mods.len()
        );
        Ok(registry)
    }

    #[inline]
    pub fn ammo(&self, id: &str) -> Option<&AmmoDef> {
        self.ammos.get(id)
    }

    #[inline]
    pub fn ammo_count(&self) -> usize {
        self.ammos.len()
    }

    #[inline]
    pub fn resource_index(&self, id: &str) -> Option<usize> {
        self.resource_by_name.get(id).copied()
    }

    #[inline]
    pub fn effect(&self, id: &str) -> Option<&EffectTemplate> {
        self.effects.get(id)
    }

    #[inline]
    pub fn effect_count(&self) -> usize {
        self.effects.len()
    }

    #[inline]
    pub fn get(&self, id: UnitDefId) -> &UnitDef {
        &self.defs[id.0 as usize]
    }

    #[inline]
    pub fn find_id(&self, name: &str) -> Option<UnitDefId> {
        self.by_name.get(name).copied()
    }

    #[inline]
    pub fn all(&self) -> &[UnitDef] {
        &self.defs
    }

    #[inline]
    pub fn producible_ids(&self, id: UnitDefId) -> &[UnitDefId] {
        &self.resolved_production[id.0 as usize]
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.defs.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }
}

fn collect_merged_toml_by_id(
    dir: &Path,
    out: &mut FxHashMap<String, toml::Value>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Failed reading {:?}: {e}", dir))?;
    let mut paths: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();

    for path in paths {
        if path.is_dir() {
            collect_merged_toml_by_id(&path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("toml") {
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("Failed reading {:?}: {e}", path))?;
            let val: toml::Value = toml::from_str(&text)
                .map_err(|e| format!("Failed parsing TOML {:?}: {e}", path))?;
            let id = val
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .ok_or_else(|| format!("TOML {:?} missing required string field `id`", path))?;
            if let Some(existing) = out.get_mut(&id) {
                merge_toml_values(existing, val);
            } else {
                out.insert(id, val);
            }
        }
    }
    Ok(())
}

fn collect_ui_panels(
    dir: &Path,
    order: &mut Vec<String>,
    map: &mut FxHashMap<String, UiPanelDef>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Failed reading {:?}: {e}", dir))?;
    let mut paths: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_ui_panels(&path, order, map)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("toml") {
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("Failed reading {:?}: {e}", path))?;
            let panel: UiPanelDef = toml::from_str(&text)
                .map_err(|e| format!("Failed parsing UI panel {:?}: {e}", path))?;
            if !map.contains_key(&panel.id) {
                order.push(panel.id.clone());
            }
            map.insert(panel.id.clone(), panel);
        }
    }
    Ok(())
}

fn collect_scripts(dir: &Path, mod_id: &str, out: &mut Vec<ModScriptDef>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Failed reading {:?}: {e}", dir))?;
    let mut paths: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_scripts(&path, mod_id, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("rhai") {
            let source = fs::read_to_string(&path)
                .map_err(|e| format!("Failed reading script {:?}: {e}", path))?;
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("script")
                .to_string();
            out.push(ModScriptDef {
                id: format!("{mod_id}:{stem}"),
                mod_id: mod_id.to_string(),
                source,
            });
        }
    }
    Ok(())
}
