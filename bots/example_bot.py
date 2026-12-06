#!/usr/bin/env python3
"""
Ironfront RTS — Example External AI Bot (JSON-over-stdin/stdout IPC)

Usage:
  In the game's Skirmish Setup, select "外部脚本 Bot (JSON IPC)" for Blue or Red,
  and enter:  python bots/example_bot.py

Protocol:
  - Engine writes 1 JSON line (BotObservation) to stdin every 15 ticks (2 Hz).
  - Bot writes 1 JSON line (list of SimCommand) to stdout and flushes immediately.
"""
import json
import sys


def decide(obs: dict) -> list:
    cmds = []
    faction = obs["faction"]
    tick = obs["tick"]
    credits = obs["credits"]
    my_units = obs["my_units"]
    enemies = obs["visible_enemies"]

    # 1. Queue tanks / gunboats / interceptors from idle factories
    if credits >= 350:
        for u in my_units:
            if u["is_building"] and u["build_completion"] >= 0.99 and u["build_queue_len"] < 2:
                # Note: def_id indices are deterministic; you can also inspect your own units' def_id
                if u["def_name"] == "land_factory":
                    # Find any tank/trooper def_id or fallback
                    pass

    # 2. Launch coordinated attack waves every 450 ticks
    if tick > 0 and tick % 450 == 0:
        combat_ids = [
            u["id"]
            for u in my_units
            if not u["is_building"]
            and u["def_name"] not in ("combat_engineer", "naval_engineer")
        ]
        if len(combat_ids) >= 5:
            if enemies:
                target = enemies[0]["pos"]
            else:
                target = (
                    [obs["world_width"] * 0.85, obs["world_height"] * 0.85]
                    if faction == 0
                    else [obs["world_width"] * 0.15, obs["world_height"] * 0.15]
                )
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
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            obs = json.loads(line)
            cmds = decide(obs)
        except Exception:
            cmds = []
        sys.stdout.write(json.dumps(cmds) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
