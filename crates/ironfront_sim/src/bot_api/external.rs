use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ironfront_core::SimCommand;
use ironfront_data::DataRegistry;
use serde::{Deserialize, Serialize};

use crate::report::BotDiagnosticsSnapshot;

use super::{BotController, BotObservation};

/// Manifest schema for folder-based Bots (`bots/<bot_folder>/bot.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotManifest {
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub description: String,
    /// Launch command executed inside the Bot folder (e.g. "python main.py", "bot.exe", "java -jar bot.jar").
    pub command: String,
}

/// Auto-discovered external Bot entry (either from `bots/<dir>/bot.toml` or a single script/binary in `bots/`).
#[derive(Debug, Clone)]
pub struct DiscoveredBot {
    pub display_name: String,
    pub author: String,
    pub language: String,
    pub command: String,
    pub working_dir: Option<PathBuf>,
}

/// Automatically discovers all external Bots in `bots/` — supports BOTH:
/// 1. Folder manifests: `bots/<any_bot>/bot.toml` (supports ANY language, compiled binaries, weights, deps!)
/// 2. Single files: `.py`, `.js`, `.mjs`, `.ts`, `.lua`, `.rb`, `.jar`, `.go`, `.exe`, `.bat`, `.cmd`, `.ps1`, `.sh`
pub fn discover_external_bots() -> Vec<DiscoveredBot> {
    let mut out = Vec::new();
    let candidates = [
        PathBuf::from("bots"),
        PathBuf::from("../bots"),
        PathBuf::from("../../bots"),
    ];
    let Some(dir) = candidates.into_iter().find(|p| p.is_dir()) else {
        return out;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let manifest_path = path.join("bot.toml");
            if manifest_path.is_file() {
                if let Ok(raw) = std::fs::read_to_string(&manifest_path) {
                    if let Ok(m) = toml::from_str::<BotManifest>(&raw) {
                        out.push(DiscoveredBot {
                            display_name: m.name,
                            author: m.author,
                            language: m.language,
                            command: m.command,
                            working_dir: Some(path),
                        });
                    }
                }
            }
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let path_str = path.to_string_lossy().replace('\\', "/");
        let (lang, cmd) = match ext.as_str() {
            "py" => ("Python", format!("python {path_str}")),
            "js" | "mjs" => ("Node.js", format!("node {path_str}")),
            "ts" => ("TypeScript", format!("npx tsx {path_str}")),
            "lua" => ("Lua", format!("lua {path_str}")),
            "rb" => ("Ruby", format!("ruby {path_str}")),
            "jar" => ("Java/JVM", format!("java -jar {path_str}")),
            "go" => ("Go", format!("go run {path_str}")),
            "exe" => ("Native", path_str.clone()),
            "bat" | "cmd" => ("Batch", path_str.clone()),
            "ps1" => (
                "PowerShell",
                format!("powershell -ExecutionPolicy Bypass -File {path_str}"),
            ),
            "sh" => ("Shell", format!("bash {path_str}")),
            _ => continue,
        };
        out.push(DiscoveredBot {
            display_name: fname.to_string(),
            author: String::new(),
            language: lang.to_string(),
            command: cmd,
            working_dir: None,
        });
    }
    out.sort_by(|a, b| a.display_name.cmp(&b.display_name));
    out
}


// ============================================================================
// Async Non-Blocking External Process JSON IPC Bot (Any Language / LLM Agent!)
// Runs stdin/stdout I/O on a dedicated worker thread so a slow or hung Bot
// NEVER freezes the main 60 FPS game loop!
// ============================================================================

#[derive(Default)]
struct ExternalBotTelemetry {
    decisions_sent: u64,
    responses_received: u64,
    skipped_busy_ticks: u64,
    parse_errors: u64,
    commands_accepted: u64,
    commands_rejected: u64,
    latencies_ms: Vec<f64>,
    stderr_tail: VecDeque<String>,
    error_samples: VecDeque<String>,
}

pub struct ExternalProcessBot {
    label: String,
    req_tx: Option<std::sync::mpsc::SyncSender<String>>,
    resp_rx: std::sync::mpsc::Receiver<Vec<SimCommand>>,
    in_flight: Arc<std::sync::atomic::AtomicBool>,
    child_handle: Arc<Mutex<Option<Child>>>,
    telemetry: Arc<Mutex<ExternalBotTelemetry>>,
    tick_stride: u64,
    last_sent: u64,
}

impl ExternalProcessBot {
    pub fn spawn(command_line: &str) -> Result<Self, String> {
        Self::spawn_in_dir(command_line, None)
    }

    pub fn spawn_in_dir(command_line: &str, working_dir: Option<&Path>) -> Result<Self, String> {
        let parts: Vec<&str> = command_line.split_whitespace().collect();
        if parts.is_empty() {
            return Err("Empty bot command".into());
        }
        let mut cmd = Command::new(parts[0]);
        cmd.args(&parts[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = working_dir {
            cmd.current_dir(dir);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning external bot '{}': {e}", command_line))?;

        let mut stdin: ChildStdin = child.stdin.take().ok_or("Missing child stdin")?;
        let mut stdout: BufReader<ChildStdout> =
            BufReader::new(child.stdout.take().ok_or("Missing child stdout")?);
        let stderr_pipe = child.stderr.take();
        let child_handle = Arc::new(Mutex::new(Some(child)));
        let in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let in_flight_bg = in_flight.clone();
        let telemetry = Arc::new(Mutex::new(ExternalBotTelemetry::default()));
        let telemetry_bg = telemetry.clone();

        let (req_tx, req_rx) = std::sync::mpsc::sync_channel::<String>(1);
        let (resp_tx, resp_rx) = std::sync::mpsc::channel::<Vec<SimCommand>>();
        let label = command_line.to_string();
        let thread_label = label.clone();

        // Capture bot stderr into a bounded 80-line ring buffer (for post-match bot_diag_pN.json!)
        if let Some(stderr) = stderr_pipe {
            let tel_err = telemetry.clone();
            let err_label = label.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line) {
                    if n == 0 {
                        break;
                    }
                    let trimmed = line.trim_end().to_string();
                    if !trimmed.is_empty() {
                        log::debug!("[Bot stderr {err_label}] {trimmed}");
                        if let Ok(mut t) = tel_err.lock() {
                            if t.stderr_tail.len() >= 80 {
                                t.stderr_tail.pop_front();
                            }
                            t.stderr_tail.push_back(trimmed);
                        }
                    }
                    line.clear();
                }
            });
        }

        std::thread::spawn(move || {
            let mut line_buf = String::new();
            while let Ok(obs_json) = req_rx.recv() {
                let t0 = Instant::now();
                if writeln!(stdin, "{obs_json}").is_err() || stdin.flush().is_err() {
                    in_flight_bg.store(false, std::sync::atomic::Ordering::Release);
                    break;
                }
                line_buf.clear();
                match stdout.read_line(&mut line_buf) {
                    Ok(0) | Err(_) => {
                        in_flight_bg.store(false, std::sync::atomic::Ordering::Release);
                        break;
                    }
                    Ok(_) => {
                        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
                        match serde_json::from_str::<Vec<SimCommand>>(line_buf.trim()) {
                            Ok(cmds) => {
                                if let Ok(mut t) = telemetry_bg.lock() {
                                    t.responses_received += 1;
                                    if t.latencies_ms.len() < 8192 {
                                        t.latencies_ms.push(elapsed_ms);
                                    }
                                }
                                let _ = resp_tx.send(cmds);
                            }
                            Err(e) => {
                                if let Ok(mut t) = telemetry_bg.lock() {
                                    t.parse_errors += 1;
                                    if t.error_samples.len() >= 10 {
                                        t.error_samples.pop_front();
                                    }
                                    let preview: String = line_buf.trim().chars().take(160).collect();
                                    t.error_samples.push_back(format!("{e} | raw='{preview}'"));
                                }
                            }
                        }
                    }
                }
                in_flight_bg.store(false, std::sync::atomic::Ordering::Release);
            }
            log::info!("ExternalProcessBot worker exited: {thread_label}");
        });

        log::info!(
            "Spawned async ExternalProcessBot: {} (cwd={:?})",
            command_line,
            working_dir
        );
        Ok(Self {
            label,
            req_tx: Some(req_tx),
            resp_rx,
            in_flight,
            child_handle,
            telemetry,
            tick_stride: 15,
            last_sent: 0,
        })
    }
}

impl Drop for ExternalProcessBot {
    fn drop(&mut self) {
        self.req_tx.take();
        if let Ok(mut guard) = self.child_handle.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
            }
        }
    }
}

impl BotController for ExternalProcessBot {
    fn name(&self) -> &str {
        &self.label
    }

    fn diagnostics(&self) -> Option<BotDiagnosticsSnapshot> {
        let t = self.telemetry.lock().ok()?;
        let (avg_ms, p95_ms, max_ms) = if t.latencies_ms.is_empty() {
            (0.0, 0.0, 0.0)
        } else {
            let sum: f64 = t.latencies_ms.iter().sum();
            let avg = sum / t.latencies_ms.len() as f64;
            let mut sorted = t.latencies_ms.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let p95_idx = ((sorted.len() as f64 * 0.95).ceil() as usize)
                .saturating_sub(1)
                .min(sorted.len() - 1);
            let max = *sorted.last().unwrap_or(&0.0);
            (avg, sorted[p95_idx], max)
        };
        Some(BotDiagnosticsSnapshot {
            bot_name: self.label.clone(),
            decisions_sent: t.decisions_sent,
            responses_received: t.responses_received,
            skipped_busy_ticks: t.skipped_busy_ticks,
            parse_errors: t.parse_errors,
            commands_accepted: t.commands_accepted,
            commands_rejected: t.commands_rejected,
            avg_latency_ms: (avg_ms * 100.0).round() / 100.0,
            p95_latency_ms: (p95_ms * 100.0).round() / 100.0,
            max_latency_ms: (max_ms * 100.0).round() / 100.0,
            stderr_tail: t.stderr_tail.iter().cloned().collect(),
            error_samples: t.error_samples.iter().cloned().collect(),
        })
    }

    fn decide(
        &mut self,
        obs: &BotObservation,
        _registry: &DataRegistry,
        out_cmds: &mut Vec<SimCommand>,
    ) {
        // 1. Non-blocking drain of any completed command batches from the worker thread
        //    with strict anti-cheat sanitization (blocks debug commands & faction spoofing!).
        let mut accepted = 0u64;
        let mut rejected = 0u64;
        while let Ok(cmds) = self.resp_rx.try_recv() {
            for cmd in cmds {
                let allowed = match &cmd {
                    SimCommand::SpawnStressArmy { .. } => false,
                    SimCommand::Move { faction, .. }
                    | SimCommand::Patrol { faction, .. }
                    | SimCommand::HoldPosition { faction, .. }
                    | SimCommand::AttackTarget { faction, .. }
                    | SimCommand::Stop { faction, .. }
                    | SimCommand::BuildStructure { faction, .. }
                    | SimCommand::QueueProduction { faction, .. }
                    | SimCommand::CancelProduction { faction, .. }
                    | SimCommand::SellBuilding { faction, .. }
                    | SimCommand::CastAbility { faction, .. }
                    | SimCommand::ModUiAction { faction, .. }
                    | SimCommand::SetRallyPoint { faction, .. }
                    | SimCommand::LoadIntoTransport { faction, .. }
                    | SimCommand::UnloadTransport { faction, .. } => *faction == obs.faction,
                };
                if allowed {
                    accepted += 1;
                    out_cmds.push(cmd);
                } else {
                    rejected += 1;
                }
            }
        }
        if accepted > 0 || rejected > 0 {
            if let Ok(mut t) = self.telemetry.lock() {
                t.commands_accepted += accepted;
                t.commands_rejected += rejected;
            }
        }

        // 2. If worker is idle & stride reached, dispatch latest observation asynchronously
        if obs.tick.saturating_sub(self.last_sent) < self.tick_stride {
            return;
        }
        if self.in_flight.load(std::sync::atomic::Ordering::Acquire) {
            // Bot is still thinking — skip without blocking main loop!
            if let Ok(mut t) = self.telemetry.lock() {
                t.skipped_busy_ticks += 1;
            }
            return;
        }
        self.last_sent = obs.tick;

        if let Some(tx) = &self.req_tx {
            if let Ok(json_line) = serde_json::to_string(obs) {
                self.in_flight
                    .store(true, std::sync::atomic::Ordering::Release);
                if tx.try_send(json_line).is_err() {
                    self.in_flight
                        .store(false, std::sync::atomic::Ordering::Release);
                } else if let Ok(mut t) = self.telemetry.lock() {
                    t.decisions_sent += 1;
                }
            }
        }
    }
}
