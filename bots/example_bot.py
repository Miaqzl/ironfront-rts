#!/usr/bin/env python3
"""
Ironfront RTS — Reference External AI Bot (Bot API Protocol v1)

Auto-discovered by the game from `bots/`!
Demonstrates:
  - Caching `unit_catalog` & `map_info` on the first tick (works with ANY mod!)
  - Building Resource Extractors & a Land Factory from scratch (Standard Base opening)
  - Training mixed tank/infantry/artillery armies
  - Launching coordinated Attack-Move waves toward enemy spawns & spotted targets
"""
import json
import math
import sys


class ReferenceBot:
    def __init__(self):
        self.catalog_by_name = {}
        self.spawn_points = []
        self.last_build_tick = -999
        self.last_wave_tick = 0

    def decide(self, obs: dict) -> list:
        cmds = []
        faction = obs["faction"]
        tick = obs["tick"]
        credits = obs["credits"]
        my_units = obs["my_units"]
        enemies = obs["visible_enemies"]

        # Cache static catalog & map spawn points sent on first observation
        if obs.get("unit_catalog"):
            self.catalog_by_name = {u["id"]: u for u in obs["unit_catalog"]}
        if obs.get("map_info"):
            self.spawn_points = obs["map_info"].get("spawn_points", [])

        hq = next((u for u in my_units if u["def_name"] == "command_center"), None)
        engineers = [u for u in my_units if u["build_power"] > 0.0]

        # 1. Economy & Factory Expansion (using cached catalog def_ids)
        if hq and engineers and tick - self.last_build_tick >= 120:
            extractors = [u for u in my_units if u["def_name"] == "resource_extractor"]
            factories = [u for u in my_units if u["def_name"] == "land_factory"]

            want = None
            if len(extractors) < 2:
                want = "resource_extractor"
            elif len(factories) < 1:
                want = "land_factory"
            elif len(extractors) < 4:
                want = "resource_extractor"
            elif len(factories) < 2 and credits >= 900:
                want = "land_factory"

            if want and want in self.catalog_by_name:
                bdef = self.catalog_by_name[want]
                if credits >= bdef["cost"]:
                    self.last_build_tick = tick
                    idx = len(extractors) + len(factories)
                    angle = idx * 1.15
                    dist = 135.0 + (idx % 3) * 45.0
                    pos = [
                        hq["pos"][0] + math.cos(angle) * dist,
                        hq["pos"][1] + math.sin(angle) * dist,
                    ]
                    cmds.append(
                        {
                            "type": "build_structure",
                            "faction": faction,
                            "builders": [e["id"] for e in engineers],
                            "def_id": bdef["def_id"],
                            "pos": pos,
                        }
                    )
                    credits -= bdef["cost"]

        # 2. Train an extra engineer from HQ if we only have 1
        if hq and len(engineers) < 2 and hq["build_queue_len"] == 0:
            eng_def = self.catalog_by_name.get("combat_engineer")
            if eng_def and credits >= eng_def["cost"]:
                cmds.append(
                    {
                        "type": "queue_production",
                        "faction": faction,
                        "factory": hq["id"],
                        "def_id": eng_def["def_id"],
                        "count": 1,
                    }
                )
                credits -= eng_def["cost"]

        # 3. Queue combat units from completed factories
        roster = ["shock_trooper", "main_battle_tank", "main_battle_tank", "rocket_artillery"]
        for i, u in enumerate(my_units):
            if (
                u["def_name"] == "land_factory"
                and u["build_completion"] >= 0.99
                and u["build_queue_len"] < 2
            ):
                pick_name = roster[((tick // 30) + i) % len(roster)]
                pdef = self.catalog_by_name.get(pick_name)
                if pdef and credits >= pdef["cost"]:
                    cmds.append(
                        {
                            "type": "queue_production",
                            "faction": faction,
                            "factory": u["id"],
                            "def_id": pdef["def_id"],
                            "count": 1,
                        }
                    )
                    credits -= pdef["cost"]

        # 4. Launch coordinated Attack-Move waves every 360 ticks
        if tick - self.last_wave_tick >= 360:
            combat_ids = [
                u["id"]
                for u in my_units
                if not u["is_building"] and u["build_power"] <= 0.0
            ]
            if len(combat_ids) >= 5:
                self.last_wave_tick = tick
                if enemies:
                    target = enemies[0]["pos"]
                elif self.spawn_points and hq:
                    # Pick farthest spawn point from our HQ
                    target = max(
                        self.spawn_points,
                        key=lambda sp: (sp[0] - hq["pos"][0]) ** 2 + (sp[1] - hq["pos"][1]) ** 2,
                    )
                else:
                    target = [obs["world_width"] * 0.5, obs["world_height"] * 0.5]
                cmds.append(
                    {
                        "type": "move",
                        "faction": faction,
                        "units": combat_ids,
                        "target": target,
                        "attack_move": True,
                    }
                )

        return cmds


def main():
    bot = ReferenceBot()
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            obs = json.loads(line)
            cmds = bot.decide(obs)
        except Exception as exc:
            sys.stderr.write(f"[example_bot] error: {exc}\n")
            cmds = []
        sys.stdout.write(json.dumps(cmds) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
