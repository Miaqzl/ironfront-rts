use std::fs;
use std::path::Path;

use ironfront_core::UnitDefId;
use rustc_hash::FxHashMap;

use crate::UnitDef;

/// Immutable runtime registry of all unit & building definitions loaded from TOML files.
#[derive(Debug, Default)]
pub struct DataRegistry {
    defs: Vec<UnitDef>,
    by_name: FxHashMap<String, UnitDefId>,
    /// Resolved production indices (parallel to `defs[i].can_produce`).
    resolved_production: Vec<Vec<UnitDefId>>,
}

impl DataRegistry {
    /// Load all `.toml` files recursively from `assets_dir/units` and `assets_dir/buildings`.
    pub fn load_from_dir(assets_dir: &Path) -> Result<Self, String> {
        let mut raw_defs = Vec::new();
        for sub in ["units", "buildings"] {
            let dir = assets_dir.join(sub);
            if dir.exists() {
                collect_toml_defs(&dir, &mut raw_defs)?;
            }
        }
        // Sort deterministically by id so UnitDefId indices are 100% reproducible across machines.
        raw_defs.sort_by(|a, b| a.id.cmp(&b.id));

        let mut registry = Self::default();
        for def in raw_defs {
            let id = UnitDefId(registry.defs.len() as u16);
            if registry.by_name.insert(def.id.clone(), id).is_some() {
                return Err(format!("Duplicate unit/building id: {}", def.id));
            }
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

        log::info!("Loaded {} unit & building definitions.", registry.defs.len());
        Ok(registry)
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

fn collect_toml_defs(dir: &Path, out: &mut Vec<UnitDef>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Failed reading {:?}: {e}", dir))?;
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    paths.sort();

    for path in paths {
        if path.is_dir() {
            collect_toml_defs(&path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("toml") {
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("Failed reading {:?}: {e}", path))?;
            let def: UnitDef = toml::from_str(&text)
                .map_err(|e| format!("Failed parsing TOML {:?}: {e}", path))?;
            out.push(def);
        }
    }
    Ok(())
}
