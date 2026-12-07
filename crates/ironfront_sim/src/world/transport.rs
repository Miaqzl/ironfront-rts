use glam::Vec2;
use ironfront_core::{MovementDomain, UnitId};
use ironfront_data::DataRegistry;

use crate::events::VfxEvent;

use super::{OrderKind, SimWorld, StoredPassenger};

impl SimWorld {
    /// Process transport boarding (units marching into friendly transports) & beach/airdrop unloading!
    pub(super) fn update_transports(&mut self, registry: &DataRegistry) {
        let len = self.units.len();
        if self.units.load_target.len() < len {
            return;
        }
        // 1. Boarding pass: units pursuing a friendly transport board once within reach!
        let mut to_board: Vec<(usize, usize)> = Vec::new();
        for idx in 0..len {
            if !self.units.alive[idx] {
                continue;
            }
            let target_id = self.units.load_target[idx];
            if target_id == UnitId::INVALID {
                continue;
            }
            let Some(tidx) = self.units.resolve(target_id) else {
                self.units.load_target[idx] = UnitId::INVALID;
                if self.units.order[idx] == OrderKind::Move {
                    self.units.order[idx] = OrderKind::Idle;
                }
                continue;
            };
            let tdef = registry.get(self.units.def_id[tidx]);
            let udef = registry.get(self.units.def_id[idx]);
            let u_size = udef.effective_transport_size();
            let used = self.units.used_cargo_slots(tidx, registry);
            if !self.is_ally(self.units.faction[idx], self.units.faction[tidx])
                || u_size == 0
                || used.saturating_add(u_size) > tdef.transport_capacity
            {
                self.units.load_target[idx] = UnitId::INVALID;
                if self.units.order[idx] == OrderKind::Move {
                    self.units.order[idx] = OrderKind::Idle;
                }
                continue;
            }
            let tpos = self.units.pos[tidx];
            // Keep chasing moving transports smoothly
            self.units.move_target[idx] = tpos;
            if idx < self.units.move_flow_goal.len() {
                self.units.move_flow_goal[idx] = tpos;
            }
            let reach = tdef.radius + udef.radius + 36.0;
            if self.units.pos[idx].distance_squared(tpos) <= reach * reach {
                to_board.push((idx, tidx));
            }
        }

        for (uidx, tidx) in to_board {
            if !self.units.alive[uidx] || !self.units.alive[tidx] {
                continue;
            }
            let tdef = registry.get(self.units.def_id[tidx]);
            let udef = registry.get(self.units.def_id[uidx]);
            let u_size = udef.effective_transport_size();
            let used = self.units.used_cargo_slots(tidx, registry);
            if u_size == 0 || used.saturating_add(u_size) > tdef.transport_capacity {
                self.units.load_target[uidx] = UnitId::INVALID;
                self.units.order[uidx] = OrderKind::Idle;
                continue;
            }
            let passenger = StoredPassenger {
                def_id: self.units.def_id[uidx],
                hp: self.units.hp[uidx],
                shield: self.units.shield[uidx],
                xp: self.units.xp[uidx],
                rank: self.units.rank[uidx],
            };
            let upos = self.units.pos[uidx];
            let tpos = self.units.pos[tidx];
            self.units.cargo[tidx].push(passenger);
            self.units.despawn(uidx);
            if self.vfx_events.len() < 7500 {
                self.vfx_events.push(VfxEvent::NanoBeam {
                    from: tpos,
                    to: upos,
                    is_repair: true,
                });
            }
        }

        // 2. Unloading pass: transports arriving at their drop-off/beach/airdrop zone deploy all passengers!
        let mut to_unload: Vec<(usize, Vec2)> = Vec::new();
        for tidx in 0..self.units.len() {
            if !self.units.alive[tidx] || tidx >= self.units.unload_pos.len() {
                continue;
            }
            let Some(drop_pt) = self.units.unload_pos[tidx] else {
                continue;
            };
            if self.units.cargo[tidx].is_empty() {
                self.units.unload_pos[tidx] = None;
                continue;
            }
            let tdef = registry.get(self.units.def_id[tidx]);
            let reach = tdef.radius + 48.0;
            if self.units.pos[tidx].distance_squared(drop_pt) <= reach * reach {
                to_unload.push((tidx, drop_pt));
            }
        }

        for (tidx, drop_pt) in to_unload {
            if !self.units.alive[tidx] || self.units.cargo[tidx].is_empty() {
                continue;
            }
            // Locate nearest dry land drop zone (allows hovercraft on shoreline to unload cleanly onto beach!)
            let land_anchor = self.map.find_nearest_passable(drop_pt, MovementDomain::Land);
            if land_anchor.distance(drop_pt) > 128.0
                || !self.map.terrain_at_world(land_anchor).is_passable(MovementDomain::Land)
            {
                // Middle of deep ocean — abort drop safely without drowning passengers!
                self.units.unload_pos[tidx] = None;
                continue;
            }
            let faction = self.units.faction[tidx];
            let heading = self.units.heading[tidx];
            let passengers = std::mem::take(&mut self.units.cargo[tidx]);
            self.units.unload_pos[tidx] = None;
            self.units.order[tidx] = OrderKind::Idle;

            let total = passengers.len().max(1);
            for (i, p) in passengers.into_iter().enumerate() {
                let pdef = registry.get(p.def_id);
                let ang = heading + (i as f32 / total as f32) * std::f32::consts::TAU;
                let ring_r = if total == 1 {
                    0.0
                } else {
                    (pdef.radius * 1.9 + 10.0).min(46.0)
                };
                let desired = land_anchor + Vec2::new(ang.cos(), ang.sin()) * ring_r;
                let spawn_pos =
                    self.nav_occ
                        .find_nearest_passable(&self.map, desired, pdef.domain);
                let uid = self.units.spawn(p.def_id, registry, faction, spawn_pos, heading);
                let nidx = uid.index as usize;
                self.units.hp[nidx] = p.hp.max(1.0);
                self.units.shield[nidx] = p.shield;
                self.units.xp[nidx] = p.xp;
                self.units.rank[nidx] = p.rank;
                // Tactile touchdown dust / beach splash puff when passengers deploy!
                if self.vfx_events.len() < 7500 {
                    let terr = self.map.terrain_at_world(spawn_pos);
                    self.vfx_events.push(VfxEvent::MovementTrail {
                        pos: spawn_pos,
                        heading,
                        vfx_kind: ironfront_data::MovementVfxKind::RotorWash,
                        terrain: terr,
                        size: pdef.visual_size * 0.85,
                    });
                }
            }
        }
    }
}
