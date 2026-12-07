use std::fs;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::ammo::DamageVsArmorMatrix;

// ============================================================================
// 1. MOD MANIFEST & MULTI-MOD LOAD ORDER (`mods/<folder>/mod.toml`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default = "default_author")]
    pub author: String,
    #[serde(default)]
    pub description: String,
    /// Default priority hint (higher loads later and overrides lower).
    #[serde(default)]
    pub load_order: i32,
}

fn default_version() -> String {
    "1.0.0".to_string()
}
fn default_author() -> String {
    "Modder".to_string()
}

#[derive(Debug, Clone)]
pub struct DiscoveredMod {
    pub manifest: ModManifest,
    pub root_dir: PathBuf,
    pub enabled: bool,
    pub unit_patch_count: usize,
    pub script_count: usize,
    pub ui_panel_count: usize,
    pub has_rules: bool,
    pub has_resources: bool,
    pub has_theme: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModLoadConfig {
    /// Ordered list of enabled mod IDs (applied sequentially after base `assets/`).
    #[serde(default)]
    pub enabled_mods: Vec<String>,
}

impl ModLoadConfig {
    pub fn load(mods_dir: &Path) -> Self {
        let path = mods_dir.join("enabled_mods.toml");
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(cfg) = toml::from_str::<Self>(&raw) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self, mods_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(mods_dir).map_err(|e| format!("Failed creating mods dir: {e}"))?;
        let path = mods_dir.join("enabled_mods.toml");
        let text = toml::to_string_pretty(self).map_err(|e| format!("Serialize error: {e}"))?;
        fs::write(&path, text).map_err(|e| format!("Failed writing enabled_mods.toml: {e}"))
    }
}

/// Scans `mods/*/mod.toml` and returns all discovered mods ordered by enabled load order then manifest order.
pub fn discover_mods(mods_dir: &Path) -> Vec<DiscoveredMod> {
    let cfg = ModLoadConfig::load(mods_dir);
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(mods_dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("mod.toml");
        if !manifest_path.exists() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = toml::from_str::<ModManifest>(&raw) else {
            log::warn!("Invalid mod.toml at {:?}", manifest_path);
            continue;
        };
        let enabled = cfg.enabled_mods.iter().any(|id| id == &manifest.id);
        let count_ext = |sub: &str, ext: &str| -> usize {
            let p = dir.join(sub);
            if !p.exists() {
                return 0;
            }
            count_files_recursive(&p, ext)
        };
        let unit_patch_count = count_ext("units", "toml") + count_ext("buildings", "toml");
        let script_count = count_ext("scripts", "rhai");
        let ui_panel_count = count_ext("ui/panels", "toml");
        found.push(DiscoveredMod {
            has_rules: dir.join("rules.toml").exists(),
            has_resources: dir.join("resources.toml").exists(),
            has_theme: dir.join("ui/theme.toml").exists(),
            manifest,
            root_dir: dir,
            enabled,
            unit_patch_count,
            script_count,
            ui_panel_count,
        });
    }
    found.sort_by(|a, b| {
        let pa = cfg
            .enabled_mods
            .iter()
            .position(|id| id == &a.manifest.id)
            .unwrap_or(usize::MAX);
        let pb = cfg
            .enabled_mods
            .iter()
            .position(|id| id == &b.manifest.id)
            .unwrap_or(usize::MAX);
        pa.cmp(&pb)
            .then(a.manifest.load_order.cmp(&b.manifest.load_order))
            .then(a.manifest.id.cmp(&b.manifest.id))
    });
    found
}

fn count_files_recursive(dir: &Path, ext: &str) -> usize {
    let mut n = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                n += count_files_recursive(&p, ext);
            } else if p.extension().and_then(|s| s.to_str()) == Some(ext) {
                n += 1;
            }
        }
    }
    n
}

// ============================================================================
// 2. GLOBAL MODDABLE GAME RULES (`assets/rules.toml` + Mod partial patches)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatRules {
    #[serde(default = "default_armor_factor")]
    pub armor_mitigation_factor: f32,
    #[serde(default = "default_highland_range")]
    pub highland_range_bonus: f32,
    #[serde(default = "default_highland_sight")]
    pub highland_sight_bonus: f32,
    #[serde(default)]
    pub friendly_fire: bool,
    /// Tactical `AmmoCategory x ArmorClass` damage multiplier matrix!
    #[serde(default)]
    pub damage_vs_armor: DamageVsArmorMatrix,
}

impl Default for CombatRules {
    fn default() -> Self {
        Self {
            armor_mitigation_factor: 8.0,
            highland_range_bonus: 0.12,
            highland_sight_bonus: 0.20,
            friendly_fire: false,
            damage_vs_armor: DamageVsArmorMatrix::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VeterancyRules {
    #[serde(default = "default_xp_ratio")]
    pub xp_per_kill_cost_ratio: f32,
    #[serde(default = "default_rank_thresholds")]
    pub rank_thresholds: [f32; 3],
    #[serde(default = "default_rank_hp_bonus")]
    pub hp_bonus_per_rank: f32,
    #[serde(default = "default_rank_rof_bonus")]
    pub fire_rate_bonus_per_rank: f32,
    #[serde(default = "default_rank_regen")]
    pub regen_per_rank: f32,
    /// Predictive target-leading accuracy by veterancy rank `[Rank 0, Rank 1, Rank 2, Rank 3]` (0.0..=1.0).
    /// Higher-rank crews lead moving targets much more accurately!
    #[serde(default = "default_lead_accuracy")]
    pub lead_accuracy_by_rank: [f32; 4],
}

impl Default for VeterancyRules {
    fn default() -> Self {
        Self {
            xp_per_kill_cost_ratio: 0.25,
            rank_thresholds: [75.0, 200.0, 450.0],
            hp_bonus_per_rank: 0.12,
            fire_rate_bonus_per_rank: 0.12,
            regen_per_rank: 2.5,
            lead_accuracy_by_rank: default_lead_accuracy(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconomyRules {
    #[serde(default = "default_sell_refund")]
    pub sell_refund_ratio: f32,
    #[serde(default = "default_one")]
    pub blueprint_refund_ratio: f32,
    #[serde(default = "default_one")]
    pub cancel_queue_refund_ratio: f32,
    /// Optional finite reserve per mineral vein (0.0 = infinite classic Rusted Warfare veins!).
    #[serde(default)]
    pub vein_finite_reserves: f32,
}

impl Default for EconomyRules {
    fn default() -> Self {
        Self {
            sell_refund_ratio: 0.75,
            blueprint_refund_ratio: 1.0,
            cancel_queue_refund_ratio: 1.0,
            vein_finite_reserves: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VictoryMode {
    /// Eliminate all enemy production/builders (classic RTS).
    #[default]
    Annihilation,
    /// Victory controlled solely by Mod scripts (`api.declare_victory(team)`).
    Scripted,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VictoryRules {
    #[serde(default)]
    pub mode: VictoryMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarterUnitsRules {
    #[serde(default = "default_starter_hq")]
    pub hq: String,
    #[serde(default = "default_starter_builder")]
    pub builder: String,
    #[serde(default = "default_starter_extractor")]
    pub extractor: String,
    #[serde(default = "default_starter_factory")]
    pub land_factory: String,
    #[serde(default = "default_starter_squad")]
    pub skirmish_squad: Vec<String>,
}

impl Default for StarterUnitsRules {
    fn default() -> Self {
        Self {
            hq: default_starter_hq(),
            builder: default_starter_builder(),
            extractor: default_starter_extractor(),
            land_factory: default_starter_factory(),
            skirmish_squad: default_starter_squad(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GameRules {
    #[serde(default)]
    pub combat: CombatRules,
    #[serde(default)]
    pub veterancy: VeterancyRules,
    #[serde(default)]
    pub economy: EconomyRules,
    #[serde(default)]
    pub victory: VictoryRules,
    #[serde(default)]
    pub starter_units: StarterUnitsRules,
}

fn default_starter_hq() -> String {
    "command_center".to_string()
}
fn default_starter_builder() -> String {
    "combat_engineer".to_string()
}
fn default_starter_extractor() -> String {
    "resource_extractor".to_string()
}
fn default_starter_factory() -> String {
    "land_factory".to_string()
}
fn default_starter_squad() -> Vec<String> {
    vec![
        "main_battle_tank".into(),
        "main_battle_tank".into(),
        "shock_trooper".into(),
        "shock_trooper".into(),
        "shock_trooper".into(),
        "shock_trooper".into(),
    ]
}

fn default_armor_factor() -> f32 {
    8.0
}
fn default_highland_range() -> f32 {
    0.12
}
fn default_highland_sight() -> f32 {
    0.20
}
fn default_xp_ratio() -> f32 {
    0.25
}
fn default_rank_thresholds() -> [f32; 3] {
    [75.0, 200.0, 450.0]
}
fn default_lead_accuracy() -> [f32; 4] {
    [0.25, 0.55, 0.80, 1.00]
}
fn default_rank_hp_bonus() -> f32 {
    0.12
}
fn default_rank_rof_bonus() -> f32 {
    0.12
}
fn default_rank_regen() -> f32 {
    2.5
}
fn default_sell_refund() -> f32 {
    0.75
}
fn default_one() -> f32 {
    1.0
}

// ============================================================================
// 3. CUSTOM MULTI-RESOURCE ECONOMY (`assets/resources.toml`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    /// Accumulating currency (e.g. Credits, Oil, Uranium, Command Points).
    #[default]
    Stockpile,
    /// Instantaneous production-vs-upkeep balance (e.g. Red Alert Power MW; deficit triggers penalty!).
    Balance,
    /// Population / Supply cap (e.g. StarCraft Supply; `used / cap`, blocks unit production when full!).
    Cap,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceDef {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default = "default_res_color")]
    pub color: [u8; 3],
    #[serde(default)]
    pub kind: ResourceKind,
    #[serde(default)]
    pub starting_amount: f32,
    /// Base cap or passive balance granted by HQ even before extra buildings.
    #[serde(default)]
    pub base_capacity: f32,
    /// Efficiency multiplier when a `Balance` resource is in deficit (e.g. 0.55 = 55% build/fire speed).
    #[serde(default = "default_low_penalty")]
    pub low_balance_penalty: f32,
}

fn default_res_color() -> [u8; 3] {
    [98, 242, 118]
}
fn default_low_penalty() -> f32 {
    0.55
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResourcesFile {
    #[serde(default)]
    pub resources: Vec<ResourceDef>,
}

impl ResourceDef {
    pub fn default_credits() -> Self {
        Self {
            id: "credits".to_string(),
            display_name: "资金".to_string(),
            prefix: "$".to_string(),
            suffix: String::new(),
            color: [98, 242, 118],
            kind: ResourceKind::Stockpile,
            starting_amount: 2500.0,
            base_capacity: 0.0,
            low_balance_penalty: 1.0,
        }
    }
}

// ============================================================================
// 4. DATA-DRIVEN UNIT ACTIVE ABILITIES (`[[abilities]]` in unit TOML)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AbilityTargetMode {
    /// Immediate cast on clicking the ability button (e.g. Overdrive, Repair Pulse, Siege Transform).
    #[default]
    Instant,
    /// Arms a tactical cursor so player left-clicks a battlefield coordinate (e.g. Airstrike, Smoke Screen, Airdrop).
    PointTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbilityDef {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub target_mode: AbilityTargetMode,
    #[serde(default = "default_ability_cd")]
    pub cooldown: f32,
    /// Optional resource costs (`{ credits = 150.0, command_pts = 1.0 }`).
    #[serde(default)]
    pub resource_costs: FxHashMap<String, f32>,
    /// Optional timed self-buff duration (seconds).
    #[serde(default)]
    pub buff_duration: f32,
    #[serde(default = "default_one")]
    pub buff_speed_mult: f32,
    #[serde(default = "default_one")]
    pub buff_fire_rate_mult: f32,
    #[serde(default)]
    pub buff_armor_bonus: f32,
    /// Instant self-heal HP amount.
    #[serde(default)]
    pub heal_amount: f32,
    /// Optional area damage burst at caster or target_pos!
    #[serde(default)]
    pub area_damage: f32,
    #[serde(default)]
    pub area_radius: f32,
    #[serde(default)]
    pub area_armor_pen: f32,
    /// Optional unit id to transform into (e.g. tank <-> siege mode!).
    #[serde(default)]
    pub transform_to: Option<String>,
    /// Optional Rhai script callback `on_ability_cast` is always notified with `ability_id`.
    #[serde(default)]
    pub trigger_script: bool,
}

fn default_ability_cd() -> f32 {
    12.0
}

// ============================================================================
// 5. MODDABLE UI THEME & DECLARATIVE CUSTOM HUD PANELS (`ui/theme.toml`, `ui/panels/*.toml`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiThemeConfig {
    #[serde(default = "d_panel_bg")]
    pub panel_bg: [u8; 3],
    #[serde(default = "d_header_bg")]
    pub header_bg: [u8; 3],
    #[serde(default = "d_border")]
    pub border: [u8; 3],
    #[serde(default = "d_card_bg")]
    pub card_bg: [u8; 3],
    #[serde(default = "d_card_hover")]
    pub card_hover: [u8; 3],
    #[serde(default = "d_text")]
    pub text: [u8; 3],
    #[serde(default = "d_muted")]
    pub muted_text: [u8; 3],
    #[serde(default = "d_accent")]
    pub accent_primary: [u8; 3],
    #[serde(default = "d_warn")]
    pub accent_warning: [u8; 3],
    #[serde(default = "d_danger")]
    pub accent_danger: [u8; 3],
    #[serde(default = "d_rounding")]
    pub rounding: f32,
}

fn d_panel_bg() -> [u8; 3] { [18, 22, 18] }
fn d_header_bg() -> [u8; 3] { [13, 16, 13] }
fn d_border() -> [u8; 3] { [76, 88, 70] }
fn d_card_bg() -> [u8; 3] { [29, 35, 27] }
fn d_card_hover() -> [u8; 3] { [44, 53, 39] }
fn d_text() -> [u8; 3] { [220, 226, 212] }
fn d_muted() -> [u8; 3] { [154, 166, 146] }
fn d_accent() -> [u8; 3] { [98, 242, 118] }
fn d_warn() -> [u8; 3] { [242, 194, 68] }
fn d_danger() -> [u8; 3] { [242, 86, 74] }
fn d_rounding() -> f32 { 1.0 }

impl Default for UiThemeConfig {
    fn default() -> Self {
        Self {
            panel_bg: d_panel_bg(),
            header_bg: d_header_bg(),
            border: d_border(),
            card_bg: d_card_bg(),
            card_hover: d_card_hover(),
            text: d_text(),
            muted_text: d_muted(),
            accent_primary: d_accent(),
            accent_warning: d_warn(),
            accent_danger: d_danger(),
            rounding: d_rounding(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiPanelAnchor {
    #[default]
    TopCenter,
    BottomCenter,
    LeftCenter,
    RightCenter,
    TopLeft,
    BottomLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiWidgetKind {
    #[default]
    Label,
    ProgressBar,
    Button,
    Separator,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiWidgetDef {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: UiWidgetKind,
    #[serde(default)]
    pub text: String,
    /// Optional tooltip on hover.
    #[serde(default)]
    pub tooltip: String,
    /// Initial progress (0.0..=1.0) for `ProgressBar`.
    #[serde(default)]
    pub value: f32,
    /// Optional RGB color `[r, g, b]` for text or bar fill.
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    /// Action id dispatched via `SimCommand::ModUiAction` when `Button` is clicked!
    #[serde(default)]
    pub on_click: Option<String>,
    /// If true, clicking this button arms a battlefield point-target cursor before dispatching `ModUiAction`!
    #[serde(default)]
    pub point_target: bool,
    #[serde(default = "default_true_mod")]
    pub visible: bool,
}

fn default_true_mod() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiPanelDef {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub anchor: UiPanelAnchor,
    #[serde(default)]
    pub offset: [f32; 2],
    #[serde(default = "default_panel_width")]
    pub width: f32,
    #[serde(default = "default_true_mod")]
    pub visible: bool,
    #[serde(default)]
    pub widgets: Vec<UiWidgetDef>,
}

fn default_panel_width() -> f32 {
    280.0
}

// ============================================================================
// 6. MOD SCRIPTS (`scripts/*.rhai`) & TOML DEEP MERGE UTILITY
// ============================================================================

#[derive(Debug, Clone)]
pub struct ModScriptDef {
    pub id: String,
    pub mod_id: String,
    pub source: String,
}

/// Recursively merges `patch` into `base` (tables merge key-by-key; scalars/arrays replace cleanly!).
/// Enables partial Mod patches like overriding just `max_hp` or `[[abilities]]` on an existing unit!
pub fn merge_toml_values(base: &mut toml::Value, patch: toml::Value) {
    match (base, patch) {
        (toml::Value::Table(base_map), toml::Value::Table(patch_map)) => {
            for (k, v) in patch_map {
                if let Some(existing) = base_map.get_mut(&k) {
                    merge_toml_values(existing, v);
                } else {
                    base_map.insert(k, v);
                }
            }
        }
        (slot, replacement) => {
            *slot = replacement;
        }
    }
}
