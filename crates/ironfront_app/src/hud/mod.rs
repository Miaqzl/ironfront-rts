mod command_bar;
mod minimap;
mod mod_panels;
mod palette;
mod top_bar;

use std::collections::VecDeque;

use glam::Vec2;
use ironfront_core::{FactionId, UnitDefId, UnitId};
use ironfront_data::{DataRegistry, UserSettings};
use ironfront_render::Camera2D;
use ironfront_sim::{BattleAlert, BattleAlertKind, ModCustomAlert, SimWorld};

use palette::HudPalette;
pub enum HudAction {
    TogglePause,
    OpenMenu,
    OpenBattleReport,
    ToggleMountGizmos,
    HotReloadAssets,
    SetSpeed(f32),
    CycleFogPerspective,
    ArmPatrol,
    HoldPosition,
    ArmAttackMove,
    StopUnits,
    /// Unload carried passengers from selected transports immediately in-place.
    UnloadTransportHere,
    /// Arm targeted airdrop / beach-landing unload cursor for selected transports.
    ArmUnloadTarget,
    /// Load-balanced multi-factory production queue (distributes across ALL selected capable factories!).
    QueueUnitMulti {
        def_id: UnitDefId,
        count: u16,
    },
    /// Cancel 1 queued unit across selected factories and refund 100% cost!
    CancelUnitMulti {
        def_id: UnitDefId,
    },
    /// Sell / reclaim all selected controllable buildings for 75% refund (100% if blueprint).
    SellSelectedBuildings,
    /// Jump camera directly to a world coordinate (e.g. clicking a battlefield alert).
    JumpCameraTo(Vec2),
    /// Cast a data-driven or scripted unit active ability (`[[abilities]]`).
    CastAbility {
        ability_id: String,
        point_target: bool,
    },
    /// Trigger a declarative Mod custom UI button action (`ui/panels/*.toml` -> Rhai `on_ui_action`).
    ModUiAction {
        panel_id: String,
        action_id: String,
        point_target: bool,
    },
    StartPlaceBuilding(UnitDefId),
    SpawnStressWave(usize),
    ResetBattle,
}

#[derive(Debug, Clone)]
pub struct HudAlertEntry {
    pub kind: BattleAlertKind,
    pub pos: Vec2,
    pub message: String,
    pub age: f32,
    pub max_age: f32,
}

#[derive(Default)]
pub struct HudState {
    pub minimap_tex: Option<egui::TextureHandle>,
    pub show_debug_drawer: bool,
    pub show_mount_gizmos: bool,
    pub alerts: VecDeque<HudAlertEntry>,
    pub last_alert_pos: Option<Vec2>,
}

impl HudState {
    pub fn ingest_custom_alerts(
        &mut self,
        custom_alerts: &[ModCustomAlert],
        player_faction: FactionId,
    ) {
        for ca in custom_alerts {
            if ca.faction != player_faction {
                continue;
            }
            self.last_alert_pos = Some(ca.pos);
            self.alerts.push_back(HudAlertEntry {
                kind: BattleAlertKind::BuildingCompleted,
                pos: ca.pos,
                message: ca.message.clone(),
                age: 0.0,
                max_age: 7.0,
            });
            while self.alerts.len() > 6 {
                self.alerts.pop_front();
            }
        }
    }

    pub fn ingest_alerts(
        &mut self,
        sim_alerts: &[BattleAlert],
        registry: &DataRegistry,
        player_faction: FactionId,
        dt: f32,
    ) {
        for a in &mut self.alerts {
            a.age += dt;
        }
        while self.alerts.front().is_some_and(|a| a.age >= a.max_age) {
            self.alerts.pop_front();
        }
        for &ev in sim_alerts {
            if ev.faction != player_faction {
                continue;
            }
            let def = registry.get(ev.def_id);
            let (msg, max_age) = match ev.kind {
                BattleAlertKind::UnderAttack => (
                    format!("⚠ 警报: {} 遭遇敌军攻击!", def.display_name),
                    7.0,
                ),
                BattleAlertKind::StructureLost => (
                    format!("✖ 战损: {} 已被摧毁!", def.display_name),
                    8.0,
                ),
                BattleAlertKind::BuildingCompleted => (
                    format!("✔ 建造完工: {}", def.display_name),
                    5.5,
                ),
                BattleAlertKind::UnitProduced => (
                    format!("✔ 单位已生产: {} (x1)", def.display_name),
                    4.5,
                ),
            };
            if matches!(
                ev.kind,
                BattleAlertKind::UnderAttack | BattleAlertKind::StructureLost
            ) || self.last_alert_pos.is_none()
            {
                self.last_alert_pos = Some(ev.pos);
            }
            // Merge rapid identical UnitProduced messages into `(xN)` like Rusted Warfare!
            if ev.kind == BattleAlertKind::UnitProduced {
                if let Some(last) = self.alerts.back_mut() {
                    let prefix = format!("✔ 单位已生产: {} (x", def.display_name);
                    if last.kind == BattleAlertKind::UnitProduced
                        && last.age < 2.5
                        && last.message.starts_with(&prefix)
                    {
                        let n: u32 = last.message[prefix.len()..]
                            .trim_end_matches(')')
                            .parse()
                            .unwrap_or(1);
                        last.message = format!("{prefix}{})", n + 1);
                        last.age = 0.0;
                        last.pos = ev.pos;
                        continue;
                    }
                }
            }
            self.alerts.push_back(HudAlertEntry {
                kind: ev.kind,
                pos: ev.pos,
                message: msg,
                age: 0.0,
                max_age,
            });
            while self.alerts.len() > 6 {
                self.alerts.pop_front();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_hud(
    ctx: &egui::Context,
    world: &SimWorld,
    registry: &DataRegistry,
    camera: &mut Camera2D,
    selected: &[UnitId],
    placing_building: Option<UnitDefId>,
    fog_perspective: Option<FactionId>,
    settings: &UserSettings,
    paused: bool,
    sim_speed: f32,
    fps: f32,
    state: &mut HudState,
    actions: &mut Vec<HudAction>,
) {
    let pal = HudPalette::from_theme(&registry.ui_theme);
    let local_faction = world.human_faction.unwrap_or(FactionId::PLAYER);

    top_bar::draw_top_and_resource_bars(
        ctx,
        world,
        registry,
        selected,
        fog_perspective,
        settings,
        paused,
        sim_speed,
        fps,
        local_faction,
        &pal,
        state,
        actions,
    );

    mod_panels::draw_mod_panels_and_toasts(ctx, world, registry, &pal, actions);

    minimap::draw_minimap(
        ctx,
        world,
        camera,
        fog_perspective,
        settings,
        &pal,
        state,
    );

    command_bar::draw_command_panel(
        ctx,
        world,
        registry,
        selected,
        placing_building,
        settings,
        local_faction,
        &pal,
        actions,
    );
}