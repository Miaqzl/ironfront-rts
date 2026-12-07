use std::collections::VecDeque;

use glam::Vec2;
use ironfront_core::{FactionId, FlightState, LayerId, MovementDomain, UnitDefId, UnitId};
use ironfront_data::DataRegistry;
use serde::{Deserialize, Serialize};


pub const AIRBORNE_ALTITUDE_THRESHOLD: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OrderKind {
    #[default]
    Idle,
    Move,
    AttackMove,
    AttackTarget,
    Patrol,
    HoldPosition,
}

/// Independent runtime state for secondary/extra turrets on multi-turret units (weapons 1..N).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ExtraTurretState {
    pub angle: f32,
    pub cooldown: f32,
    pub charge: f32,
    pub barrel_cursor: u8,
    #[serde(default)]
    pub recoil: f32,
}

/// Preserved passenger unit stored inside a friendly transport (survives Save/Load with exact HP/XP/Rank!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredPassenger {
    pub def_id: UnitDefId,
    pub hp: f32,
    pub shield: f32,
    pub xp: f32,
    pub rank: u8,
}

/// Structure-of-Arrays (SoA) storage for 10,000+ units & buildings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UnitStore {
    pub alive: Vec<bool>,
    pub generation: Vec<u32>,
    pub def_id: Vec<UnitDefId>,
    pub faction: Vec<FactionId>,

    pub pos: Vec<Vec2>,
    pub vel: Vec<Vec2>,
    pub heading: Vec<f32>,
    pub turret_angle: Vec<f32>,
    #[serde(default)]
    pub turret_recoil: Vec<f32>,
    #[serde(default)]
    pub hull_recoil: Vec<f32>,
    pub extra_turrets: Vec<Vec<ExtraTurretState>>,
    pub altitude: Vec<f32>,
    pub flight_state: Vec<FlightState>,
    pub anim_phase: Vec<f32>,
    pub barrel_cursor: Vec<u8>,

    pub hp: Vec<f32>,
    pub shield: Vec<f32>,
    pub shield_delay: Vec<f32>,
    pub shield_flash: Vec<f32>,
    /// 1.0 = completed; < 1.0 = under construction by engineers.
    pub build_completion: Vec<f32>,
    /// Combat experience & veterancy rank (0 = Rookie, 1 = Veteran, 2 = Elite, 3 = Heroic).
    pub xp: Vec<f32>,
    pub rank: Vec<u8>,

    pub weapon_cd: Vec<f32>,
    pub weapon_charge: Vec<f32>,
    pub pd_cd: Vec<f32>,
    pub vfx_timer: Vec<f32>,
    /// Active ability cooldown & temporary buff multipliers (V1.0 Modding Engine).
    #[serde(default)]
    pub ability_cd: Vec<f32>,
    #[serde(default)]
    pub buff_timer: Vec<f32>,
    #[serde(default)]
    pub buff_speed_mult: Vec<f32>,
    #[serde(default)]
    pub buff_fire_rate_mult: Vec<f32>,
    #[serde(default)]
    pub buff_armor_bonus: Vec<f32>,

    pub order: Vec<OrderKind>,
    pub move_target: Vec<Vec2>,
    /// Shared group FlowField anchor so formation units reuse ONE flow field while fanning into personal `move_target` slots!
    #[serde(default)]
    pub move_flow_goal: Vec<Vec2>,
    /// Stuck-detection accumulator (seconds spent with minimal displacement while marching).
    #[serde(default)]
    pub stuck_timer: Vec<f32>,
    #[serde(default)]
    pub stuck_anchor: Vec<Vec2>,
    pub patrol_waypoints: Vec<Vec<Vec2>>,
    pub patrol_cursor: Vec<usize>,
    pub attack_target: Vec<UnitId>,

    pub build_queue: Vec<VecDeque<UnitDefId>>,
    pub build_progress: Vec<f32>,
    pub rally_point: Vec<Vec2>,
    /// True ONLY when the player/Bot has explicitly assigned a custom rally point (no default bottom-right line!).
    #[serde(default)]
    pub has_rally_point: Vec<bool>,
    /// Passengers currently carried inside this transport unit.
    #[serde(default)]
    pub cargo: Vec<Vec<StoredPassenger>>,
    /// Friendly transport UnitId this unit is currently moving to board (`UnitId::INVALID` if none).
    #[serde(default)]
    pub load_target: Vec<UnitId>,
    /// Target drop-off/airdrop world position for a transport executing an unload order.
    #[serde(default)]
    pub unload_pos: Vec<Option<Vec2>>,

    free_slots: Vec<u32>,
    pub alive_count: usize,
}

impl UnitStore {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            alive: Vec::with_capacity(cap),
            generation: Vec::with_capacity(cap),
            def_id: Vec::with_capacity(cap),
            faction: Vec::with_capacity(cap),
            pos: Vec::with_capacity(cap),
            vel: Vec::with_capacity(cap),
            heading: Vec::with_capacity(cap),
            turret_angle: Vec::with_capacity(cap),
            turret_recoil: Vec::with_capacity(cap),
            hull_recoil: Vec::with_capacity(cap),
            extra_turrets: Vec::with_capacity(cap),
            altitude: Vec::with_capacity(cap),
            flight_state: Vec::with_capacity(cap),
            anim_phase: Vec::with_capacity(cap),
            barrel_cursor: Vec::with_capacity(cap),
            hp: Vec::with_capacity(cap),
            shield: Vec::with_capacity(cap),
            shield_delay: Vec::with_capacity(cap),
            shield_flash: Vec::with_capacity(cap),
            build_completion: Vec::with_capacity(cap),
            xp: Vec::with_capacity(cap),
            rank: Vec::with_capacity(cap),
            weapon_cd: Vec::with_capacity(cap),
            weapon_charge: Vec::with_capacity(cap),
            pd_cd: Vec::with_capacity(cap),
            vfx_timer: Vec::with_capacity(cap),
            ability_cd: Vec::with_capacity(cap),
            buff_timer: Vec::with_capacity(cap),
            buff_speed_mult: Vec::with_capacity(cap),
            buff_fire_rate_mult: Vec::with_capacity(cap),
            buff_armor_bonus: Vec::with_capacity(cap),
            order: Vec::with_capacity(cap),
            move_target: Vec::with_capacity(cap),
            move_flow_goal: Vec::with_capacity(cap),
            stuck_timer: Vec::with_capacity(cap),
            stuck_anchor: Vec::with_capacity(cap),
            patrol_waypoints: Vec::with_capacity(cap),
            patrol_cursor: Vec::with_capacity(cap),
            attack_target: Vec::with_capacity(cap),
            build_queue: Vec::with_capacity(cap),
            build_progress: Vec::with_capacity(cap),
            rally_point: Vec::with_capacity(cap),
            has_rally_point: Vec::with_capacity(cap),
            cargo: Vec::with_capacity(cap),
            load_target: Vec::with_capacity(cap),
            unload_pos: Vec::with_capacity(cap),
            free_slots: Vec::new(),
            alive_count: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.alive.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.alive_count == 0
    }

    #[inline]
    pub fn unit_id(&self, idx: usize) -> UnitId {
        UnitId {
            index: idx as u32,
            generation: self.generation[idx],
        }
    }

    #[inline]
    pub fn resolve(&self, id: UnitId) -> Option<usize> {
        let idx = id.index as usize;
        if idx < self.alive.len() && self.alive[idx] && self.generation[idx] == id.generation {
            Some(idx)
        } else {
            None
        }
    }

    #[inline]
    pub fn used_cargo_slots(&self, idx: usize, registry: &DataRegistry) -> u8 {
        self.cargo
            .get(idx)
            .map(|list| {
                list.iter()
                    .map(|p| registry.get(p.def_id).effective_transport_size().max(1))
                    .fold(0u8, |acc, s| acc.saturating_add(s))
            })
            .unwrap_or(0)
    }

    #[inline]
    pub fn effective_max_hp(
        &self,
        idx: usize,
        def: &ironfront_data::UnitDef,
        registry: &DataRegistry,
    ) -> f32 {
        def.max_hp
            * (1.0 + self.rank[idx] as f32 * registry.rules.veterancy.hp_bonus_per_rank.max(0.0))
    }

    #[inline]
    pub fn effective_layer(&self, idx: usize, def: &ironfront_data::UnitDef) -> LayerId {
        if def.domain == MovementDomain::Air {
            if self.altitude[idx] < AIRBORNE_ALTITUDE_THRESHOLD {
                LayerId::SURFACE
            } else {
                def.default_layer()
            }
        } else {
            def.default_layer()
        }
    }

    /// Continuous vertical world height `z` across all 4 battle strata:
    /// - Submerged submarines: `-12.0`
    /// - Surface water / Tier-1 land: `0.0`
    /// - Highland Tier-2 / Peak Tier-3: `+16.0` / `+32.0`
    /// - Airborne aircraft (Low VTOL / High Jet): `ground_z + altitude` (`+18.0 .. +72.0`)
    #[inline]
    pub fn effective_z(
        &self,
        idx: usize,
        def: &ironfront_data::UnitDef,
        map: &crate::map::GameMap,
    ) -> f32 {
        if def.is_submersible {
            return -12.0;
        }
        let tier = map.tier_at_world(self.pos[idx]);
        let ground_z = (tier.saturating_sub(1) as f32) * 16.0;
        if def.domain == MovementDomain::Air {
            ground_z + self.altitude[idx]
        } else {
            ground_z
        }
    }

    pub fn spawn(
        &mut self,
        def_id: UnitDefId,
        registry: &DataRegistry,
        faction: FactionId,
        pos: Vec2,
        heading: f32,
    ) -> UnitId {
        self.spawn_with_completion(def_id, registry, faction, pos, heading, 1.0)
    }

    pub fn spawn_with_completion(
        &mut self,
        def_id: UnitDefId,
        registry: &DataRegistry,
        faction: FactionId,
        pos: Vec2,
        heading: f32,
        completion: f32,
    ) -> UnitId {
        let def = registry.get(def_id);
        // Buildings are ALWAYS aligned upright (0.0 rad) on the tactical grid — never rotated 45°!
        let heading = if def.is_building { 0.0 } else { heading };
        let comp = completion.clamp(0.05, 1.0);
        let max_shield = if comp >= 0.99 {
            def.shield.as_ref().map_or(0.0, |s| s.max_shield)
        } else {
            0.0
        };
        let rally = pos + Vec2::new(def.radius + 26.0, 0.0);

        if let Some(slot) = self.free_slots.pop() {
            let idx = slot as usize;
            self.alive[idx] = true;
            self.generation[idx] = self.generation[idx].wrapping_add(1);
            self.def_id[idx] = def_id;
            self.faction[idx] = faction;
            self.pos[idx] = pos;
            self.vel[idx] = Vec2::ZERO;
            self.heading[idx] = heading;
            self.turret_angle[idx] = heading;
            if idx < self.turret_recoil.len() {
                self.turret_recoil[idx] = 0.0;
                self.hull_recoil[idx] = 0.0;
            }
            self.extra_turrets[idx].clear();
            for _ in 1..def.weapons.len() {
                self.extra_turrets[idx].push(ExtraTurretState {
                    angle: heading,
                    cooldown: 0.0,
                    charge: 0.0,
                    barrel_cursor: 0,
                    recoil: 0.0,
                });
            }
            self.altitude[idx] = 0.0;
            self.flight_state[idx] = FlightState::Grounded;
            self.anim_phase[idx] = 0.0;
            self.barrel_cursor[idx] = 0;
            self.hp[idx] = def.max_hp * comp;
            self.shield[idx] = max_shield;
            self.shield_delay[idx] = 0.0;
            self.shield_flash[idx] = 0.0;
            self.build_completion[idx] = comp;
            self.xp[idx] = 0.0;
            self.rank[idx] = 0;
            self.weapon_cd[idx] = 0.0;
            self.weapon_charge[idx] = 0.0;
            self.pd_cd[idx] = 0.0;
            self.vfx_timer[idx] = 0.0;
            if idx < self.ability_cd.len() {
                self.ability_cd[idx] = 0.0;
                self.buff_timer[idx] = 0.0;
                self.buff_speed_mult[idx] = 1.0;
                self.buff_fire_rate_mult[idx] = 1.0;
                self.buff_armor_bonus[idx] = 0.0;
            }
            self.order[idx] = OrderKind::Idle;
            self.move_target[idx] = pos;
            if idx < self.move_flow_goal.len() {
                self.move_flow_goal[idx] = pos;
                self.stuck_timer[idx] = 0.0;
                self.stuck_anchor[idx] = pos;
            }
            self.patrol_waypoints[idx].clear();
            self.patrol_cursor[idx] = 0;
            self.attack_target[idx] = UnitId::INVALID;
            self.build_queue[idx].clear();
            self.build_progress[idx] = 0.0;
            self.rally_point[idx] = rally;
            if idx < self.has_rally_point.len() {
                self.has_rally_point[idx] = false;
            }
            if idx < self.cargo.len() {
                self.cargo[idx].clear();
                self.load_target[idx] = UnitId::INVALID;
                self.unload_pos[idx] = None;
            }
            self.alive_count += 1;
            self.unit_id(idx)
        } else {
            let idx = self.alive.len();
            self.alive.push(true);
            self.generation.push(1);
            self.def_id.push(def_id);
            self.faction.push(faction);
            self.pos.push(pos);
            self.vel.push(Vec2::ZERO);
            self.heading.push(heading);
            self.turret_angle.push(heading);
            self.turret_recoil.push(0.0);
            self.hull_recoil.push(0.0);
            let mut extras = Vec::new();
            for _ in 1..def.weapons.len() {
                extras.push(ExtraTurretState {
                    angle: heading,
                    cooldown: 0.0,
                    charge: 0.0,
                    barrel_cursor: 0,
                    recoil: 0.0,
                });
            }
            self.extra_turrets.push(extras);
            self.altitude.push(0.0);
            self.flight_state.push(FlightState::Grounded);
            self.anim_phase.push(0.0);
            self.barrel_cursor.push(0);
            self.hp.push(def.max_hp * comp);
            self.shield.push(max_shield);
            self.shield_delay.push(0.0);
            self.shield_flash.push(0.0);
            self.build_completion.push(comp);
            self.xp.push(0.0);
            self.rank.push(0);
            self.weapon_cd.push(0.0);
            self.weapon_charge.push(0.0);
            self.pd_cd.push(0.0);
            self.vfx_timer.push(0.0);
            self.ability_cd.push(0.0);
            self.buff_timer.push(0.0);
            self.buff_speed_mult.push(1.0);
            self.buff_fire_rate_mult.push(1.0);
            self.buff_armor_bonus.push(0.0);
            self.order.push(OrderKind::Idle);
            self.move_target.push(pos);
            self.move_flow_goal.push(pos);
            self.stuck_timer.push(0.0);
            self.stuck_anchor.push(pos);
            self.patrol_waypoints.push(Vec::new());
            self.patrol_cursor.push(0);
            self.attack_target.push(UnitId::INVALID);
            self.build_queue.push(VecDeque::new());
            self.build_progress.push(0.0);
            self.rally_point.push(rally);
            self.has_rally_point.push(false);
            self.cargo.push(Vec::new());
            self.load_target.push(UnitId::INVALID);
            self.unload_pos.push(None);
            self.alive_count += 1;
            self.unit_id(idx)
        }
    }

    pub fn despawn(&mut self, idx: usize) {
        if self.alive[idx] {
            self.alive[idx] = false;
            if idx < self.cargo.len() {
                self.cargo[idx].clear();
                self.load_target[idx] = UnitId::INVALID;
                self.unload_pos[idx] = None;
            }
            self.alive_count = self.alive_count.saturating_sub(1);
            self.free_slots.push(idx as u32);
        }
    }
}
