use std::fmt::Write as _;

use super::{MatchReport, UnitTypeReportRow};
/// Render a crisp Markdown battle report optimized for both human reading and LLM Bot-tuning workflows.
pub fn render_match_report_markdown(report: &MatchReport) -> String {
    let mut s = String::with_capacity(4096);
    let _ = writeln!(s, "# Ironfront RTS 对局战报 — {}", report.match_name);
    let _ = writeln!(s);
    let _ = writeln!(
        s,
        "- **结果**: `{}` | **时长**: `{}` ({} ticks)",
        report.outcome, report.duration_formatted, report.duration_ticks
    );
    let _ = writeln!(
        s,
        "- **地图**: {} (`{}x{}`, Seed `{}`) | **开局资金**: `${:.0}` | **经济倍率**: `{:.2}x` | **开局编队**: `{}`",
        report.map_label,
        report.map_size[0],
        report.map_size[1],
        report.map_seed,
        report.starting_credits,
        report.economy_multiplier,
        report.starting_force
    );
    if !report.active_mods.is_empty() {
        let _ = writeln!(s, "- **启用 Mod**: `{}`", report.active_mods.join(", "));
    }
    let _ = writeln!(s);

    // 1. Macro scoreboard
    let _ = writeln!(s, "## 1. 宏观战绩总览");
    let _ = writeln!(s);
    let _ = writeln!(
        s,
        "| 阵营 | 队伍 | 控制器 / Bot | 状态 | 生产 | 击杀 | 战损(兵/建) | K/D | 造成伤害 | 累计收入 | 累计花费 | 末期收入/s | APM |"
    );
    let _ = writeln!(
        s,
        "|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    );
    for f in &report.factions {
        let team_ch = (b'A' + (f.team % 10)) as char;
        let status = if let Some(sec) = f.eliminated_at_sec {
            let m = (sec as u64) / 60;
            let r = (sec as u64) % 60;
            format!("阵亡 {m:02}:{r:02}")
        } else {
            "存活".to_string()
        };
        let _ = writeln!(
            s,
            "| P{} | 队 {} | `{}` | {} | {} | {} | {}/{} | {:.2} | {:.0} | ${:.0} | ${:.0} | +${:.1}/s | {:.1} |",
            f.faction_index + 1,
            team_ch,
            f.controller.replace('|', "/"),
            status,
            f.units_produced,
            f.units_killed,
            f.units_lost,
            f.buildings_lost,
            f.kd_ratio,
            f.damage_dealt,
            f.credits_earned,
            f.credits_spent,
            f.final_income_per_sec,
            f.apm
        );
    }
    let _ = writeln!(s);

    // 2. Per-unit-type breakdown
    let _ = writeln!(s, "## 2. 分兵种生产与战损统计");
    for f in &report.factions {
        let _ = writeln!(s, "\n### {}", f.label);
        if f.unit_breakdown.is_empty() {
            let _ = writeln!(s, "_无生产或战斗记录_");
            continue;
        }
        let _ = writeln!(
            s,
            "| 兵种 ID | 名称 | 单价 | 生产 | 阵亡 | 击杀 | 造成伤害 | 损失经济 |"
        );
        let _ = writeln!(s, "|---|---|---:|---:|---:|---:|---:|---:|");
        let mut rows: Vec<&UnitTypeReportRow> = f.unit_breakdown.values().collect();
        rows.sort_by(|a, b| {
            b.damage_dealt
                .partial_cmp(&a.damage_dealt)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.produced.cmp(&a.produced))
        });
        for r in rows {
            let _ = writeln!(
                s,
                "| `{}` | {} | ${:.0} | {} | {} | {} | {:.0} | ${:.0} |",
                r.def_id,
                r.display_name,
                r.unit_cost,
                r.produced,
                r.lost,
                r.killed_as_attacker,
                r.damage_dealt,
                r.value_lost
            );
        }
    }
    let _ = writeln!(s);

    // 3. Timeline summary table (sampled at ~30s intervals so Markdown stays concise for LLMs)
    let _ = writeln!(s, "## 3. 经济与战力时间轴（关键节点）");
    let _ = writeln!(s);
    if !report.timeline.is_empty() {
        let stride = (report.timeline.len() / 18).max(1);
        let _ = write!(s, "| 时间 |");
        for f in &report.factions {
            let _ = write!(s, " P{} 收入/兵力值/单位 |", f.faction_index + 1);
        }
        let _ = writeln!(s);
        let _ = write!(s, "|---|");
        for _ in &report.factions {
            let _ = write!(s, "---|");
        }
        let _ = writeln!(s);

        for (i, sample) in report.timeline.iter().enumerate() {
            if i != 0 && i + 1 != report.timeline.len() && i % stride != 0 {
                continue;
            }
            let sec = sample.time_sec as u64;
            let _ = write!(s, "| {:02}:{:02} |", sec / 60, sec % 60);
            for f in &report.factions {
                if let Some(fs) = sample
                    .factions
                    .iter()
                    .find(|x| x.faction == f.faction_index)
                {
                    let _ = write!(
                        s,
                        " +${:.0}/s · ${:.0} · {}兵 ({:.0}%图) |",
                        fs.income_per_sec, fs.army_value, fs.unit_count, fs.explored_pct
                    );
                } else {
                    let _ = write!(s, " - |");
                }
            }
            let _ = writeln!(s);
        }
    }
    let _ = writeln!(s);

    // 4. Key milestones
    if !report.milestones.is_empty() {
        let _ = writeln!(s, "## 4. 关键战局里程碑");
        let _ = writeln!(s);
        for m in report.milestones.iter().take(48) {
            let sec = m.time_sec as u64;
            let _ = writeln!(
                s,
                "- `{:02}:{:02}` **P{}** `[{}]` {}",
                sec / 60,
                sec % 60,
                m.faction + 1,
                m.kind,
                m.message
            );
        }
        let _ = writeln!(s);
    }

    // 5. Bot diagnostics summary
    let has_diag = report.factions.iter().any(|f| f.bot_diagnostics.is_some());
    if has_diag {
        let _ = writeln!(s, "## 5. Bot 运行诊断（耗时 / 跳帧 / 指令合规）");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| 阵营 | Bot | 请求数 | 响应数 | 忙跳过 | 解析错 | 通过指令 | 拦截指令 | 平均耗时 | P95 耗时 | 最大耗时 |"
        );
        let _ = writeln!(
            s,
            "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
        );
        for f in &report.factions {
            if let Some(d) = &f.bot_diagnostics {
                let _ = writeln!(
                    s,
                    "| P{} | `{}` | {} | {} | {} | {} | {} | {} | {:.1}ms | {:.1}ms | {:.1}ms |",
                    f.faction_index + 1,
                    d.bot_name.replace('|', "/"),
                    d.decisions_sent,
                    d.responses_received,
                    d.skipped_busy_ticks,
                    d.parse_errors,
                    d.commands_accepted,
                    d.commands_rejected,
                    d.avg_latency_ms,
                    d.p95_latency_ms,
                    d.max_latency_ms
                );
            }
        }
    }

    s
}

