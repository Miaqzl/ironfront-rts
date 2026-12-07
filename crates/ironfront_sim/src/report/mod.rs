mod html;
mod markdown;

pub use html::render_match_report_html;
pub use markdown::render_match_report_markdown;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ironfront_core::{FactionId, UnitDefId, MAX_FACTIONS};
use ironfront_data::DataRegistry;
use serde::{Deserialize, Serialize};

use crate::bot_api::BotProfile;
use crate::fog::FOG_UNEXPLORED;
use crate::world::{MatchOutcome, SimWorld};

pub const MATCH_REPORT_FORMAT_VERSION: u32 = 1;

/// Per-unit-type fast flat counters tracked during simulation (indexed by `UnitDefId.0`, zero hot-loop allocations).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UnitTypeCounters {
    pub produced: u32,
    pub lost: u32,
    pub killed_as_attacker: u32,
    pub damage_dealt: f64,
}

/// Snapshot of a single faction at a sampled timestamp in the match timeline.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimelineFactionSample {
    pub faction: u8,
    pub credits: f32,
    pub income_per_sec: f32,
    pub unit_count: u32,
    pub building_count: u32,
    pub army_value: f32,
    pub extractors: u32,
    pub total_damage: f64,
    pub total_kills: u32,
    pub explored_pct: f32,
}

/// Periodic time-series snapshot (sampled every 10 seconds of game time + final tick).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimelineSample {
    pub tick: u64,
    pub time_sec: f32,
    pub factions: Vec<TimelineFactionSample>,
}

/// Notable discrete battle milestone (first factory, key structure lost, faction eliminated, etc.).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchMilestone {
    pub tick: u64,
    pub time_sec: f32,
    pub faction: u8,
    pub kind: String,
    pub message: String,
    pub pos: [f32; 2],
}

/// Per-Bot performance, latency, anti-cheat & stderr diagnostics snapshot (for Bot developers!).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BotDiagnosticsSnapshot {
    pub bot_name: String,
    pub decisions_sent: u64,
    pub responses_received: u64,
    pub skipped_busy_ticks: u64,
    pub parse_errors: u64,
    pub commands_accepted: u64,
    pub commands_rejected: u64,
    pub avg_latency_ms: f64,
    pub p95_latency_ms: f64,
    pub max_latency_ms: f64,
    #[serde(default)]
    pub stderr_tail: Vec<String>,
    #[serde(default)]
    pub error_samples: Vec<String>,
}

/// Live match telemetry accumulator stored on `SimWorld` with near-zero per-tick overhead.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchTelemetry {
    pub unit_counters: [Vec<UnitTypeCounters>; MAX_FACTIONS],
    pub commands_issued: [u64; MAX_FACTIONS],
    pub timeline: Vec<TimelineSample>,
    pub milestones: Vec<MatchMilestone>,
    pub seen_milestones: [u32; MAX_FACTIONS],
    pub last_sample_tick: u64,
}

impl Default for MatchTelemetry {
    fn default() -> Self {
        Self {
            unit_counters: std::array::from_fn(|_| Vec::new()),
            commands_issued: [0; MAX_FACTIONS],
            timeline: Vec::with_capacity(128),
            milestones: Vec::with_capacity(64),
            seen_milestones: [0; MAX_FACTIONS],
            last_sample_tick: 0,
        }
    }
}

const FLAG_FIRST_EXTRACTOR: u32 = 1 << 0;
const FLAG_FIRST_FACTORY: u32 = 1 << 1;
const FLAG_FIRST_COMBAT_UNIT: u32 = 1 << 2;
const FLAG_FIRST_HEAVY_UNIT: u32 = 1 << 3;
const FLAG_FIRST_KILL: u32 = 1 << 4;

impl MatchTelemetry {
    pub fn reset(&mut self, def_count: usize) {
        for f in 0..MAX_FACTIONS {
            self.unit_counters[f].clear();
            self.unit_counters[f].resize_with(def_count, UnitTypeCounters::default);
            self.commands_issued[f] = 0;
            self.seen_milestones[f] = 0;
        }
        self.timeline.clear();
        self.milestones.clear();
        self.last_sample_tick = 0;
    }

    #[inline]
    fn ensure_slot(&mut self, fidx: usize, def_idx: usize) -> Option<&mut UnitTypeCounters> {
        if fidx >= MAX_FACTIONS {
            return None;
        }
        let vec = &mut self.unit_counters[fidx];
        if def_idx >= vec.len() {
            vec.resize_with(def_idx + 1, UnitTypeCounters::default);
        }
        Some(&mut vec[def_idx])
    }

    #[inline]
    pub fn record_command(&mut self, faction: FactionId) {
        let f = faction.0 as usize;
        if f < MAX_FACTIONS {
            self.commands_issued[f] += 1;
        }
    }

    #[inline]
    pub fn record_produced(
        &mut self,
        tick: u64,
        faction: FactionId,
        def_id: UnitDefId,
        def_name: &str,
        display_name: &str,
        cost: f32,
        is_building: bool,
        pos: [f32; 2],
    ) {
        let f = faction.0 as usize;
        if let Some(c) = self.ensure_slot(f, def_id.0 as usize) {
            c.produced += 1;
        }
        if f >= MAX_FACTIONS {
            return;
        }
        if is_building {
            if def_name.contains("extractor")
                && (self.seen_milestones[f] & FLAG_FIRST_EXTRACTOR) == 0
            {
                self.seen_milestones[f] |= FLAG_FIRST_EXTRACTOR;
                self.push_milestone(
                    tick,
                    faction,
                    "first_extractor",
                    format!("建造首座资源采集器 ({display_name})"),
                    pos,
                );
            } else if def_name.contains("factory")
                && (self.seen_milestones[f] & FLAG_FIRST_FACTORY) == 0
            {
                self.seen_milestones[f] |= FLAG_FIRST_FACTORY;
                self.push_milestone(
                    tick,
                    faction,
                    "first_factory",
                    format!("建造首座兵工厂 ({display_name})"),
                    pos,
                );
            }
        } else {
            if (self.seen_milestones[f] & FLAG_FIRST_COMBAT_UNIT) == 0
                && !def_name.contains("engineer")
            {
                self.seen_milestones[f] |= FLAG_FIRST_COMBAT_UNIT;
                self.push_milestone(
                    tick,
                    faction,
                    "first_unit",
                    format!("首支作战单位出厂 ({display_name})"),
                    pos,
                );
            }
            if cost >= 800.0 && (self.seen_milestones[f] & FLAG_FIRST_HEAVY_UNIT) == 0 {
                self.seen_milestones[f] |= FLAG_FIRST_HEAVY_UNIT;
                self.push_milestone(
                    tick,
                    faction,
                    "first_heavy",
                    format!("首台重型/主力单位入列 ({display_name}, ${cost:.0})"),
                    pos,
                );
            }
        }
    }

    #[inline]
    pub fn record_damage(
        &mut self,
        src_faction: FactionId,
        attacker_def: Option<UnitDefId>,
        amount: f64,
    ) {
        if amount <= 0.0 {
            return;
        }
        if let Some(ad) = attacker_def {
            if let Some(c) = self.ensure_slot(src_faction.0 as usize, ad.0 as usize) {
                c.damage_dealt += amount;
            }
        }
    }

    #[inline]
    pub fn record_kill(
        &mut self,
        tick: u64,
        src_faction: FactionId,
        attacker_def: Option<UnitDefId>,
        victim_faction: FactionId,
        victim_def: UnitDefId,
        victim_display: &str,
        victim_is_building: bool,
        victim_cost: f32,
        pos: [f32; 2],
    ) {
        let vf = victim_faction.0 as usize;
        if let Some(c) = self.ensure_slot(vf, victim_def.0 as usize) {
            c.lost += 1;
        }
        let sf = src_faction.0 as usize;
        if let Some(ad) = attacker_def {
            if let Some(c) = self.ensure_slot(sf, ad.0 as usize) {
                c.killed_as_attacker += 1;
            }
        }
        if sf < MAX_FACTIONS && sf != vf && (self.seen_milestones[sf] & FLAG_FIRST_KILL) == 0 {
            self.seen_milestones[sf] |= FLAG_FIRST_KILL;
            self.push_milestone(
                tick,
                src_faction,
                "first_kill",
                format!("拿下首杀（摧毁敌方 {victim_display}）"),
                pos,
            );
        }
        if victim_is_building && victim_cost >= 400.0 {
            self.push_milestone(
                tick,
                victim_faction,
                "structure_lost",
                format!("关键建筑被毁: {victim_display}"),
                pos,
            );
        }
    }

    pub fn push_milestone(
        &mut self,
        tick: u64,
        faction: FactionId,
        kind: &str,
        message: String,
        pos: [f32; 2],
    ) {
        if self.milestones.len() >= 256 {
            return;
        }
        self.milestones.push(MatchMilestone {
            tick,
            time_sec: tick as f32 / 30.0,
            faction: faction.0,
            kind: kind.to_string(),
            message,
            pos,
        });
    }
}

/// Human + Machine readable per-unit-type breakdown row in `MatchReport`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitTypeReportRow {
    pub def_id: String,
    pub display_name: String,
    pub is_building: bool,
    pub unit_cost: f32,
    pub produced: u32,
    pub lost: u32,
    pub killed_as_attacker: u32,
    pub damage_dealt: f64,
    pub value_lost: f64,
}

/// Complete post-match statistics for a single faction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactionReportSummary {
    pub faction_index: u8,
    pub label: String,
    pub controller: String,
    pub team: u8,
    pub color_hex: String,
    pub survived: bool,
    pub eliminated_at_sec: Option<f32>,
    pub units_produced: u32,
    pub units_killed: u32,
    pub units_lost: u32,
    pub buildings_built: u32,
    pub buildings_lost: u32,
    pub kd_ratio: f64,
    pub damage_dealt: f64,
    pub credits_earned: f64,
    pub credits_spent: f64,
    pub final_credits: f32,
    pub final_income_per_sec: f32,
    pub pd_intercepts: u32,
    pub commands_issued: u64,
    pub apm: f64,
    pub unit_breakdown: BTreeMap<String, UnitTypeReportRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot_diagnostics: Option<BotDiagnosticsSnapshot>,
}

/// Full structured match report (`summary.json`) shared across CLI Bot Lab & GUI client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchReport {
    pub format_version: u32,
    pub generated_at_unix: u64,
    pub match_name: String,
    pub map_label: String,
    pub map_seed: u64,
    pub map_size: [usize; 2],
    pub starting_credits: f32,
    pub economy_multiplier: f32,
    pub starting_force: String,
    pub active_mods: Vec<String>,
    pub outcome: String,
    pub winning_team: Option<u8>,
    pub duration_ticks: u64,
    pub duration_sec: f32,
    pub duration_formatted: String,
    pub total_replay_commands: usize,
    pub factions: Vec<FactionReportSummary>,
    pub timeline: Vec<TimelineSample>,
    pub milestones: Vec<MatchMilestone>,
}

/// Paths produced by `export_match_report_pack`.
#[derive(Debug, Clone)]
pub struct ExportedReportPack {
    pub dir: PathBuf,
    pub replay_path: PathBuf,
    pub summary_json_path: PathBuf,
    pub summary_md_path: PathBuf,
    pub html_report_path: PathBuf,
    pub bot_diag_paths: Vec<PathBuf>,
}

impl SimWorld {
    /// Sample current battlefield economy/army/exploration into `self.telemetry.timeline`.
    pub fn sample_telemetry_snapshot(&mut self, registry: &DataRegistry) {
        self.telemetry.last_sample_tick = self.tick;
        let mut active_factions = Vec::new();
        for f in 0..MAX_FACTIONS {
            if self.faction_stats[f].active {
                active_factions.push(f);
            }
        }
        if active_factions.is_empty() {
            return;
        }

        let mut unit_counts = [0u32; MAX_FACTIONS];
        let mut bld_counts = [0u32; MAX_FACTIONS];
        let mut army_values = [0.0f32; MAX_FACTIONS];
        let mut extractors = [0u32; MAX_FACTIONS];

        for idx in 0..self.units.len() {
            if !self.units.alive[idx] {
                continue;
            }
            let f = self.units.faction[idx].0 as usize;
            if f >= MAX_FACTIONS {
                continue;
            }
            let def = registry.get(self.units.def_id[idx]);
            if def.is_building {
                bld_counts[f] += 1;
                if def.income_per_sec > 0.0 && def.id.contains("extractor") {
                    extractors[f] += 1;
                }
            } else {
                unit_counts[f] += 1;
                army_values[f] += def.cost;
            }
        }

        let mut factions = Vec::with_capacity(active_factions.len());
        for f in active_factions {
            let grid = &self.fog.grids[f];
            let explored_pct = if grid.is_empty() {
                0.0
            } else {
                let exp = grid.iter().filter(|&&c| c != FOG_UNEXPLORED).count();
                (exp as f32 / grid.len() as f32) * 100.0
            };
            factions.push(TimelineFactionSample {
                faction: f as u8,
                credits: self.faction_credits[f],
                income_per_sec: self.faction_income[f],
                unit_count: unit_counts[f],
                building_count: bld_counts[f],
                army_value: army_values[f],
                extractors: extractors[f],
                total_damage: self.faction_stats[f].damage_dealt,
                total_kills: self.faction_stats[f].units_killed,
                explored_pct,
            });
        }

        // Avoid duplicate sample at identical tick
        if self
            .telemetry
            .timeline
            .last()
            .is_some_and(|s| s.tick == self.tick)
        {
            if let Some(last) = self.telemetry.timeline.last_mut() {
                last.factions = factions;
            }
            return;
        }
        self.telemetry.timeline.push(TimelineSample {
            tick: self.tick,
            time_sec: self.tick as f32 / 30.0,
            factions,
        });
    }

    /// Build a complete structured `MatchReport` snapshot from the current simulation state.
    pub fn build_match_report(&self, registry: &DataRegistry, match_name: &str) -> MatchReport {
        let dur_sec = self.tick as f32 / 30.0;
        let dur_mins = (dur_sec / 60.0).max(1.0 / 60.0) as f64;
        let mins = (self.tick / 30) / 60;
        let secs = (self.tick / 30) % 60;

        let (outcome_str, winning_team) = match self.match_outcome {
            MatchOutcome::Ongoing => ("ongoing".to_string(), None),
            MatchOutcome::PlayerDefeated => ("player_defeated".to_string(), None),
            MatchOutcome::Draw => ("draw".to_string(), None),
            MatchOutcome::Victory { winning_team } => {
                (format!("victory_team_{}", (b'A' + (winning_team % 10)) as char), Some(winning_team))
            }
        };

        let mut factions = Vec::new();
        for f in 0..MAX_FACTIONS {
            let st = &self.faction_stats[f];
            if !st.active {
                continue;
            }
            let fid = FactionId(f as u8);
            let c = fid.primary_color();
            let color_hex = format!(
                "#{:02X}{:02X}{:02X}",
                (c[0].clamp(0.0, 1.0) * 255.0) as u8,
                (c[1].clamp(0.0, 1.0) * 255.0) as u8,
                (c[2].clamp(0.0, 1.0) * 255.0) as u8
            );

            let bot_diag = self.bots[f].as_ref().and_then(|b| b.diagnostics());
            let controller = if self.human_faction == Some(fid) {
                "Human Player".to_string()
            } else if let Some(b) = self.bots[f].as_ref() {
                b.name().to_string()
            } else if let Some((_, prof, cmd, _)) =
                self.init_config.slot_bots.iter().find(|(sf, _, _, _)| *sf == fid)
            {
                if *prof == BotProfile::ExternalScript && !cmd.trim().is_empty() {
                    cmd.clone()
                } else {
                    prof.display_name().to_string()
                }
            } else {
                "AI / Unassigned".to_string()
            };

            let label = format!("P{} ({})", f + 1, short_controller_label(&controller));
            let mut unit_breakdown = BTreeMap::new();
            for (did_idx, cnt) in self.telemetry.unit_counters[f].iter().enumerate() {
                if cnt.produced == 0
                    && cnt.lost == 0
                    && cnt.killed_as_attacker == 0
                    && cnt.damage_dealt < 0.5
                {
                    continue;
                }
                if did_idx < registry.len() {
                    let def = registry.get(UnitDefId(did_idx as u16));
                    unit_breakdown.insert(
                        def.id.clone(),
                        UnitTypeReportRow {
                            def_id: def.id.clone(),
                            display_name: def.display_name.clone(),
                            is_building: def.is_building,
                            unit_cost: def.cost,
                            produced: cnt.produced,
                            lost: cnt.lost,
                            killed_as_attacker: cnt.killed_as_attacker,
                            damage_dealt: (cnt.damage_dealt * 10.0).round() / 10.0,
                            value_lost: (cnt.lost as f64) * (def.cost as f64),
                        },
                    );
                }
            }

            let kd_ratio = if st.units_lost == 0 {
                st.units_killed as f64
            } else {
                ((st.units_killed as f64 / st.units_lost as f64) * 100.0).round() / 100.0
            };
            let cmds = self.telemetry.commands_issued[f];

            factions.push(FactionReportSummary {
                faction_index: f as u8,
                label,
                controller,
                team: self.faction_teams[f],
                color_hex,
                survived: st.eliminated_at_tick.is_none(),
                eliminated_at_sec: st.eliminated_at_tick.map(|t| t as f32 / 30.0),
                units_produced: st.units_produced,
                units_killed: st.units_killed,
                units_lost: st.units_lost,
                buildings_built: st.buildings_built,
                buildings_lost: st.buildings_lost,
                kd_ratio,
                damage_dealt: (st.damage_dealt * 10.0).round() / 10.0,
                credits_earned: (st.credits_earned * 10.0).round() / 10.0,
                credits_spent: (st.credits_spent * 10.0).round() / 10.0,
                final_credits: self.faction_credits[f],
                final_income_per_sec: self.faction_income[f],
                pd_intercepts: st.pd_intercepts,
                commands_issued: cmds,
                apm: ((cmds as f64 / dur_mins) * 10.0).round() / 10.0,
                unit_breakdown,
                bot_diagnostics: bot_diag,
            });
        }

        // Ensure timeline has a final snapshot even if match ended between 10-second intervals
        let mut timeline = self.telemetry.timeline.clone();
        if timeline.last().map_or(true, |s| s.tick != self.tick) {
            let mut snap_factions = Vec::new();
            for f in 0..MAX_FACTIONS {
                if !self.faction_stats[f].active {
                    continue;
                }
                let mut uc = 0u32;
                let mut bc = 0u32;
                let mut av = 0.0f32;
                let mut ex = 0u32;
                for idx in 0..self.units.len() {
                    if self.units.alive[idx] && self.units.faction[idx].0 as usize == f {
                        let d = registry.get(self.units.def_id[idx]);
                        if d.is_building {
                            bc += 1;
                            if d.income_per_sec > 0.0 && d.id.contains("extractor") {
                                ex += 1;
                            }
                        } else {
                            uc += 1;
                            av += d.cost;
                        }
                    }
                }
                let grid = &self.fog.grids[f];
                let explored_pct = if grid.is_empty() {
                    0.0
                } else {
                    (grid.iter().filter(|&&c| c != FOG_UNEXPLORED).count() as f32
                        / grid.len() as f32)
                        * 100.0
                };
                snap_factions.push(TimelineFactionSample {
                    faction: f as u8,
                    credits: self.faction_credits[f],
                    income_per_sec: self.faction_income[f],
                    unit_count: uc,
                    building_count: bc,
                    army_value: av,
                    extractors: ex,
                    total_damage: self.faction_stats[f].damage_dealt,
                    total_kills: self.faction_stats[f].units_killed,
                    explored_pct,
                });
            }
            timeline.push(TimelineSample {
                tick: self.tick,
                time_sec: dur_sec,
                factions: snap_factions,
            });
        }

        MatchReport {
            format_version: MATCH_REPORT_FORMAT_VERSION,
            generated_at_unix: unix_now(),
            match_name: match_name.to_string(),
            map_label: self.init_config.map_cfg.preset.display_name().to_string(),
            map_seed: self.init_config.map_cfg.seed,
            map_size: [self.map.width, self.map.height],
            starting_credits: self.init_config.starting_credits,
            economy_multiplier: self.economy_multiplier,
            starting_force: format!("{:?}", self.init_config.starting_force),
            active_mods: registry.active_mods.iter().map(|m| m.id.clone()).collect(),
            outcome: outcome_str,
            winning_team,
            duration_ticks: self.tick,
            duration_sec: dur_sec,
            duration_formatted: format!("{mins:02}:{secs:02}"),
            total_replay_commands: self.replay_log.len(),
            factions,
            timeline,
            milestones: self.telemetry.milestones.clone(),
        }
    }
}

/// Export a complete Bot-Developer Match Report Pack into `<base_dir>/<unix>_<safe_name>/`.
///
/// Produces:
/// 1. `replay.ifrep.json` — Deterministic replay loadable directly in Ironfront client
/// 2. `summary.json` — Full machine-readable structured report (for Python / LLM analysis)
/// 3. `summary.md` — Clean Markdown report for humans & AI coding agents
/// 4. `report.html` — Zero-dependency interactive single-file HTML report with SVG curves
/// 5. `bot_diag_p<N>.json` — Separate per-faction Bot diagnostics (latency, skips, stderr tail)
pub fn export_match_report_pack(
    base_dir: &Path,
    world: &SimWorld,
    registry: &DataRegistry,
    match_name: &str,
) -> Result<ExportedReportPack, String> {
    let report = world.build_match_report(registry, match_name);
    let safe = sanitize_name(match_name);
    let folder_name = format!("{}_{}", report.generated_at_unix, safe);
    let dir = base_dir.join(folder_name);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed creating report dir: {e}"))?;

    // 1. Deterministic Replay (`.ifrep.json`)
    let replay_path = dir.join("replay.ifrep.json");
    let replay = world.to_replay_file(match_name);
    let rep_json =
        serde_json::to_string(&replay).map_err(|e| format!("Serialize replay failed: {e}"))?;
    std::fs::write(&replay_path, rep_json).map_err(|e| format!("Write replay failed: {e}"))?;

    // 2. Structured JSON summary (`summary.json`)
    let summary_json_path = dir.join("summary.json");
    let sum_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("Serialize summary.json failed: {e}"))?;
    std::fs::write(&summary_json_path, sum_json)
        .map_err(|e| format!("Write summary.json failed: {e}"))?;

    // 3. Human + LLM Markdown summary (`summary.md`)
    let summary_md_path = dir.join("summary.md");
    let md = render_match_report_markdown(&report);
    std::fs::write(&summary_md_path, md).map_err(|e| format!("Write summary.md failed: {e}"))?;

    // 4. Standalone zero-dependency HTML visual report (`report.html`)
    let html_report_path = dir.join("report.html");
    let html = render_match_report_html(&report);
    std::fs::write(&html_report_path, html)
        .map_err(|e| format!("Write report.html failed: {e}"))?;

    // 5. Private per-faction Bot diagnostics (`bot_diag_p<N>.json`)
    let mut bot_diag_paths = Vec::new();
    for f in &report.factions {
        if let Some(diag) = &f.bot_diagnostics {
            let p = dir.join(format!("bot_diag_p{}.json", f.faction_index + 1));
            if let Ok(djson) = serde_json::to_string_pretty(diag) {
                if std::fs::write(&p, djson).is_ok() {
                    bot_diag_paths.push(p);
                }
            }
        }
    }

    // 6. Quick sharing guide (`README_SHARE.txt`)
    let readme = format!(
        "Ironfront RTS — Match Report Pack ({})\n\
         ============================================================\n\
         1. report.html        : 双击用浏览器打开，直接查看经济/兵力/伤害曲线与分兵种战损\n\
         2. summary.md         : 发给人类或直接喂给 AI (Claude/Codex/GPT) 复盘与调优 Bot\n\
         3. summary.json       : 完整结构化 JSON 遥测数据，供 Python/脚本批量分析\n\
         4. replay.ifrep.json  : 复制到游戏 replays/ 目录，无需对手代码即可 100% 确定性回放\n\
         5. bot_diag_pN.json   : 各阵营 Bot 私有诊断日志（耗时/跳帧/报错 stderr），可单独私发给对应作者\n",
        report.match_name
    );
    let _ = std::fs::write(dir.join("README_SHARE.txt"), readme);

    Ok(ExportedReportPack {
        dir,
        replay_path,
        summary_json_path,
        summary_md_path,
        html_report_path,
        bot_diag_paths,
    })
}


fn short_controller_label(ctrl: &str) -> String {
    let trimmed = ctrl.trim();
    if trimmed.chars().count() <= 24 {
        trimmed.to_string()
    } else {
        let short: String = trimmed.chars().take(22).collect();
        format!("{short}..")
    }
}

fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "ironfront_match".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}


fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
