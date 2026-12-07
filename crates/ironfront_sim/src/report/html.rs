use std::fmt::Write as _;

use super::{MatchReport, TimelineFactionSample, UnitTypeReportRow};
/// Render a standalone, zero-dependency single-file HTML visual report with embedded SVG curves!
pub fn render_match_report_html(report: &MatchReport) -> String {
    let mut html = String::with_capacity(16_384);
    let title = escape_html(&report.match_name);
    let map_label = escape_html(&report.map_label);
    let outcome = escape_html(&report.outcome);

    let svg_army = render_svg_chart(report, "存活兵力总价值 ($)", |fs| fs.army_value as f64);
    let svg_income = render_svg_chart(report, "经济产出速率 ($/秒)", |fs| fs.income_per_sec as f64);
    let svg_damage = render_svg_chart(report, "累计造成伤害", |fs| fs.total_damage);
    let svg_explore = render_svg_chart(report, "地图探索覆盖率 (%)", |fs| fs.explored_pct as f64);

    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>Ironfront RTS 战报 — {title}</title>
<style>
  :root {{
    --bg: #111511; --panel: #191f18; --card: #21291f; --border: #3c4738;
    --text: #dce3d5; --muted: #93a18a; --accent: #66f07a; --amber: #f2c244; --red: #f2564a;
  }}
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; padding: 24px; background: var(--bg); color: var(--text); font-family: "Segoe UI", "Microsoft YaHei", system-ui, sans-serif; line-height: 1.5; }}
  .wrap {{ max-width: 1280px; margin: 0 auto; }}
  header {{ background: var(--panel); border: 1px solid var(--border); border-left: 4px solid var(--accent); padding: 18px 22px; margin-bottom: 18px; }}
  h1 {{ margin: 0 0 6px 0; font-size: 22px; letter-spacing: 0.5px; color: #f0f5ea; }}
  .meta {{ color: var(--muted); font-size: 13px; display: flex; flex-wrap: wrap; gap: 16px; }}
  .meta b {{ color: var(--text); }}
  h2 {{ margin: 24px 0 10px 0; font-size: 16px; color: var(--amber); text-transform: uppercase; letter-spacing: 0.6px; border-bottom: 1px solid var(--border); padding-bottom: 6px; }}
  .charts {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(540px, 1fr)); gap: 16px; }}
  .chart-card {{ background: var(--panel); border: 1px solid var(--border); padding: 14px; }}
  .chart-title {{ font-size: 13px; font-weight: 700; color: var(--text); margin-bottom: 8px; display: flex; justify-content: space-between; align-items: center; }}
  .legend {{ display: flex; flex-wrap: wrap; gap: 12px; font-size: 12px; margin-bottom: 8px; }}
  .legend-item {{ display: inline-flex; align-items: center; gap: 5px; color: var(--muted); }}
  .dot {{ width: 10px; height: 10px; display: inline-block; border-radius: 2px; }}
  table {{ width: 100%; border-collapse: collapse; background: var(--panel); border: 1px solid var(--border); font-size: 13px; margin-bottom: 14px; }}
  th, td {{ padding: 8px 10px; border-bottom: 1px solid #283126; text-align: right; }}
  th {{ background: #141913; color: var(--muted); font-weight: 600; }}
  th:first-child, td:first-child, th:nth-child(2), td:nth-child(2), th:nth-child(3), td:nth-child(3) {{ text-align: left; }}
  tr:hover td {{ background: #20281e; }}
  .pill {{ display: inline-block; padding: 2px 7px; font-size: 11px; border-radius: 3px; font-weight: 600; }}
  .pill-ok {{ background: rgba(102,240,122,0.16); color: var(--accent); }}
  .pill-dead {{ background: rgba(242,86,74,0.16); color: var(--red); }}
  .grid-2 {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(460px, 1fr)); gap: 16px; }}
  .box {{ background: var(--panel); border: 1px solid var(--border); padding: 14px; }}
  .milestones {{ max-height: 320px; overflow-y: auto; font-size: 13px; }}
  .ms-row {{ padding: 5px 0; border-bottom: 1px dashed #293227; display: flex; gap: 10px; }}
  .ms-time {{ color: var(--amber); font-family: monospace; min-width: 48px; }}
  pre {{ background: #0e120e; border: 1px solid #2a3327; padding: 10px; overflow-x: auto; font-size: 12px; color: #b9c9b2; max-height: 180px; }}
  footer {{ margin-top: 28px; color: var(--muted); font-size: 12px; text-align: center; }}
</style>
</head>
<body>
<div class="wrap">
<header>
  <h1>IRONFRONT RTS 战后分析报告 — {title}</h1>
  <div class="meta">
    <span>结果: <b>{outcome}</b></span>
    <span>时长: <b>{}</b> ({} ticks)</span>
    <span>地图: <b>{map_label}</b> ({}×{}, Seed {})</span>
    <span>资金/倍率: <b>${:.0} / {:.2}x</b></span>
    <span>指令数: <b>{}</b></span>
  </div>
</header>
"#,
        report.duration_formatted,
        report.duration_ticks,
        report.map_size[0],
        report.map_size[1],
        report.map_seed,
        report.starting_credits,
        report.economy_multiplier,
        report.total_replay_commands
    );

    // Macro table
    let _ = writeln!(html, "<h2>1. 阵营宏观战绩</h2>");
    let _ = writeln!(
        html,
        "<table><thead><tr><th>阵营</th><th>队伍</th><th>控制器 / Bot</th><th>状态</th><th>生产</th><th>击杀</th><th>战损(兵/建)</th><th>K/D</th><th>总伤害</th><th>总收入</th><th>末期收入/s</th><th>点防</th><th>APM</th></tr></thead><tbody>"
    );
    for f in &report.factions {
        let team_ch = (b'A' + (f.team % 10)) as char;
        let status = if let Some(sec) = f.eliminated_at_sec {
            format!(
                "<span class='pill pill-dead'>阵亡 {:02}:{:02}</span>",
                (sec as u64) / 60,
                (sec as u64) % 60
            )
        } else {
            "<span class='pill pill-ok'>存活</span>".to_string()
        };
        let _ = writeln!(
            html,
            "<tr><td><span class='dot' style='background:{}'></span> P{}</td><td>队 {}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}/{}</td><td>{:.2}</td><td>{:.0}</td><td>${:.0}</td><td>+${:.1}/s</td><td>{}</td><td>{:.1}</td></tr>",
            f.color_hex,
            f.faction_index + 1,
            team_ch,
            escape_html(&f.controller),
            status,
            f.units_produced,
            f.units_killed,
            f.units_lost,
            f.buildings_lost,
            f.kd_ratio,
            f.damage_dealt,
            f.credits_earned,
            f.final_income_per_sec,
            f.pd_intercepts,
            f.apm
        );
    }
    let _ = writeln!(html, "</tbody></table>");

    // Charts
    let _ = writeln!(html, "<h2>2. 战局核心曲线 (10s 采样)</h2>");
    let _ = writeln!(html, "<div class='legend'>");
    for f in &report.factions {
        let _ = writeln!(
            html,
            "<span class='legend-item'><span class='dot' style='background:{}'></span>{}</span>",
            f.color_hex,
            escape_html(&f.label)
        );
    }
    let _ = writeln!(html, "</div>");
    let _ = writeln!(
        html,
        "<div class='charts'>{svg_army}{svg_income}{svg_damage}{svg_explore}</div>"
    );

    // Per-unit breakdown
    let _ = writeln!(html, "<h2>3. 分兵种战损与输出效率</h2><div class='grid-2'>");
    for f in &report.factions {
        let _ = writeln!(
            html,
            "<div class='box'><div class='chart-title'><span><span class='dot' style='background:{}'></span> {}</span></div>",
            f.color_hex,
            escape_html(&f.label)
        );
        if f.unit_breakdown.is_empty() {
            let _ = writeln!(html, "<div style='color:var(--muted);font-size:13px;'>无生产或战斗数据</div>");
        } else {
            let _ = writeln!(
                html,
                "<table><thead><tr><th>兵种</th><th>生产</th><th>阵亡</th><th>击杀</th><th>总伤害</th><th>损毁经济</th></tr></thead><tbody>"
            );
            let mut rows: Vec<&UnitTypeReportRow> = f.unit_breakdown.values().collect();
            rows.sort_by(|a, b| {
                b.damage_dealt
                    .partial_cmp(&a.damage_dealt)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| b.produced.cmp(&a.produced))
            });
            for r in rows {
                let _ = writeln!(
                    html,
                    "<tr><td>{} <span style='color:var(--muted);font-size:11px'>({})</span></td><td>{}</td><td>{}</td><td>{}</td><td>{:.0}</td><td>${:.0}</td></tr>",
                    escape_html(&r.display_name),
                    escape_html(&r.def_id),
                    r.produced,
                    r.lost,
                    r.killed_as_attacker,
                    r.damage_dealt,
                    r.value_lost
                );
            }
            let _ = writeln!(html, "</tbody></table>");
        }
        let _ = writeln!(html, "</div>");
    }
    let _ = writeln!(html, "</div>");

    // Milestones + Bot diagnostics
    let _ = writeln!(html, "<h2>4. 关键战局里程碑 & Bot 性能诊断</h2><div class='grid-2'>");
    let _ = writeln!(html, "<div class='box'><div class='chart-title'>关键事件时间线</div><div class='milestones'>");
    if report.milestones.is_empty() {
        let _ = writeln!(html, "<div style='color:var(--muted)'>无关键里程碑记录</div>");
    } else {
        for m in &report.milestones {
            let sec = m.time_sec as u64;
            let _ = writeln!(
                html,
                "<div class='ms-row'><span class='ms-time'>{:02}:{:02}</span><span><b>P{}</b> {}</span></div>",
                sec / 60,
                sec % 60,
                m.faction + 1,
                escape_html(&m.message)
            );
        }
    }
    let _ = writeln!(html, "</div></div>");

    let _ = writeln!(html, "<div class='box'><div class='chart-title'>Bot 运行诊断 (延迟 / 跳帧 / 报错)</div>");
    let mut any_diag = false;
    for f in &report.factions {
        if let Some(d) = &f.bot_diagnostics {
            any_diag = true;
            let _ = writeln!(
                html,
                "<div style='margin-bottom:12px;border-bottom:1px solid #283126;padding-bottom:8px;font-size:13px;'>\
                 <b>P{} — {}</b><br>\
                 <span style='color:var(--muted)'>请求 {} / 响应 {} / 忙跳过 {} / 解析错 {} / 指令通过 {} (拦截 {})</span><br>\
                 <span style='color:var(--accent)'>延迟 Avg {:.1}ms · P95 {:.1}ms · Max {:.1}ms</span>",
                f.faction_index + 1,
                escape_html(&d.bot_name),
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
            if !d.stderr_tail.is_empty() {
                let tail = d.stderr_tail.join("\n");
                let _ = writeln!(html, "<pre>{}</pre>", escape_html(&tail));
            }
            let _ = writeln!(html, "</div>");
        }
    }
    if !any_diag {
        let _ = writeln!(html, "<div style='color:var(--muted);font-size:13px;'>本局未启用外部或带诊断的 Bot。</div>");
    }
    let _ = writeln!(html, "</div></div>");

    let _ = writeln!(
        html,
        "<footer>Generated by Ironfront RTS V1.0 Match Telemetry Engine · 可与同目录 replay.ifrep.json / summary.json / summary.md 一起分发给 Bot 开发者</footer>\
         </div></body></html>"
    );
    html
}

fn render_svg_chart<F>(report: &MatchReport, title: &str, extractor: F) -> String
where
    F: Fn(&TimelineFactionSample) -> f64,
{
    let w = 540.0f64;
    let h = 210.0f64;
    let pad_l = 50.0f64;
    let pad_r = 14.0f64;
    let pad_t = 12.0f64;
    let pad_b = 26.0f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let max_t = report
        .timeline
        .last()
        .map_or(1.0, |s| (s.time_sec as f64).max(1.0));
    let mut max_v = 1.0f64;
    for s in &report.timeline {
        for fs in &s.factions {
            let v = extractor(fs);
            if v > max_v {
                max_v = v;
            }
        }
    }
    // Slight 10% headroom
    max_v *= 1.1;

    let mut out = String::with_capacity(2048);
    let _ = write!(
        out,
        "<div class='chart-card'><div class='chart-title'><span>{}</span><span style='color:var(--muted);font-size:11px'>峰值 {:.0}</span></div>\
         <svg viewBox='0 0 {w} {h}' width='100%' height='auto' xmlns='http://www.w3.org/2000/svg'>\
         <rect x='{pad_l}' y='{pad_t}' width='{plot_w}' height='{plot_h}' fill='#121612' stroke='#2b3428'/>",
        escape_html(title),
        max_v / 1.1
    );

    // Horizontal grid lines
    for step in 0..=4 {
        let frac = step as f64 / 4.0;
        let y = pad_t + plot_h * (1.0 - frac);
        let val = max_v * frac;
        let _ = write!(
            out,
            "<line x1='{pad_l}' y1='{y:.1}' x2='{:.1}' y2='{y:.1}' stroke='#242c22' stroke-dasharray='3,3'/>\
             <text x='{:.1}' y='{:.1}' fill='#86947e' font-size='10' text-anchor='end'>{:.0}</text>",
            pad_l + plot_w,
            pad_l - 6.0,
            y + 3.0,
            val
        );
    }

    // X-axis time ticks
    for step in 0..=4 {
        let frac = step as f64 / 4.0;
        let x = pad_l + plot_w * frac;
        let sec = (max_t * frac) as u64;
        let _ = write!(
            out,
            "<text x='{x:.1}' y='{:.1}' fill='#86947e' font-size='10' text-anchor='middle'>{:02}:{:02}</text>",
            h - 6.0,
            sec / 60,
            sec % 60
        );
    }

    // Series polylines
    for f in &report.factions {
        let mut pts = String::new();
        for s in &report.timeline {
            if let Some(fs) = s.factions.iter().find(|x| x.faction == f.faction_index) {
                let x = pad_l + (s.time_sec as f64 / max_t).clamp(0.0, 1.0) * plot_w;
                let y = pad_t + (1.0 - (extractor(fs) / max_v).clamp(0.0, 1.0)) * plot_h;
                let _ = write!(pts, "{x:.1},{y:.1} ");
            }
        }
        if !pts.is_empty() {
            let _ = write!(
                out,
                "<polyline fill='none' stroke='{}' stroke-width='2.2' stroke-linejoin='round' points='{pts}'/>",
                f.color_hex
            );
        }
    }

    let _ = write!(out, "</svg></div>");
    out
}


fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

