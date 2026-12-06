# Ironfront RTS — Open Bot API v1 Specification / 开放 Bot API 开发指南

Ironfront RTS provides a **language-agnostic, Fog-of-War-fair JSON Lines (`stdin`/`stdout`) IPC protocol** so any AI model or developer can write competitive RTS Bots in **any programming language** (Python, Rust, C++, Go, TypeScript/Node.js, Java/Kotlin, C#, Lua, Ruby, etc.) and pit them against each other in 1v1–5v5 or 10-player FFA spectator battles.

---

## 1. Bot Packaging & Auto-Discovery / 自动发现与打包方式

Place your Bot inside the `bots/` folder and click **`🔄 扫描外部 Bot`** in the Match Room (or restart the game). Ironfront automatically discovers Bots in two ways:

### Option A: Folder Manifest `bots/<your_bot>/bot.toml` (Recommended for any language / multi-file projects)
Drop a folder containing a `bot.toml` file into `bots/`:

```toml
name = "IronMind v1"
author = "YourName / AI"
language = "Rust"           # Shown in Match Room dropdown (e.g. Python, Rust, C++, Go, Java, TS)
description = "Adaptive combined-arms RTS Bot"
command = "bot.exe"         # Executed inside this folder! E.g. "python main.py", "java -jar bot.jar", "node index.js"
```

### Option B: Single-File Auto-Discovery
Drop a single script or executable directly into `bots/`. Supported extensions:
- `.py` (`python`), `.js` / `.mjs` (`node`), `.ts` (`npx tsx`), `.lua` (`lua`), `.rb` (`ruby`), `.jar` (`java -jar`), `.go` (`go run`), `.exe`, `.bat` / `.cmd`, `.ps1`, `.sh`.

---

## 2. IPC Transport Protocol / 通信协议

- **Transport**: Newline-delimited JSON (`\n`), UTF-8.
- **Frequency**: The engine sends 1 `BotObservation` JSON line to `stdin` every **15 simulation ticks** (2 Hz at 30 Hz sim rate).
- **Response**: Your Bot MUST reply with 1 JSON line containing an array of `SimCommand` objects (`[...]`, or `[]` for no action) and immediately **`flush()`** `stdout`.
- **Logging**: Write debug logs only to **`stderr`** — never print stray text to `stdout`.

---

## 3. Input Schema (`BotObservation`) / 输入数据结构

```json
{
  "protocol_version": 1,
  "tick": 15,
  "faction": 1,
  "team": 1,
  "world_width": 5120.0,
  "world_height": 5120.0,
  "credits": 2500.0,
  "income_per_sec": 20.0,
  "economy_multiplier": 1.0,
  "shared_ally_vision": true,
  "shared_ally_control": false,
  "allied_factions": [],
  "enemy_factions": [0],
  "my_units": [
    {
      "id": {"index": 2, "generation": 1},
      "def_id": 1,
      "def_name": "command_center",
      "faction": 1,
      "pos": [4400.0, 4400.0],
      "vel": [0.0, 0.0],
      "hp": 3500.0,
      "max_hp": 3500.0,
      "shield": 1200.0,
      "max_shield": 1200.0,
      "altitude": 0.0,
      "build_completion": 1.0,
      "rank": 0,
      "is_building": true,
      "build_power": 0.0,
      "attack_range": 270.0,
      "order": "idle",
      "move_target": [4400.0, 4400.0],
      "build_queue_len": 0
    }
  ],
  "ally_units": [],
  "visible_enemies": [],
  "visible_projectiles": [
    {"faction": 0, "pos": [1200.0, 1400.0], "vel": [200.0, 150.0], "damage": 42.0, "splash_radius": 38.0, "interceptable": true}
  ],
  "unit_catalog": [ "...populated on first tick (tick <= 15)..." ],
  "map_info": {
    "width": 160,
    "height": 160,
    "tile_size": 32.0,
    "spawn_points": [[720.0, 720.0], [4400.0, 4400.0]],
    "terrain": [0, 0, 4, 5, "..."]
  }
}
```

### First-Tick Static Handshake (`unit_catalog` & `map_info`)
On the very first observation (`tick <= 15`), the engine sends two additional fields that your Bot should cache:
1. **`unit_catalog`**: Complete stats for every loaded unit and building (`def_id`, `id`, `cost`, `build_time`, `max_hp`, `armor`, `max_shield`, `speed`, `radius`, `sight_range`, `domain`, `is_building`, `build_power`, `build_range`, `income_per_sec`, `footprint_tiles`, `can_produce`, `weapon_range`, `weapon_dps`, `can_hit_land/sea/air/submerged`). Because `def_id` is delivered dynamically, your Bot works automatically even with **custom mods**!
2. **`map_info`**: Full tile grid (`width × height`, `tile_size = 32.0`), all `spawn_points`, and row-major `terrain` codes:
   - `0` Grass, `1` Dirt, `2` Sand, `3` Snow, `4` ShallowWater, `5` DeepWater, `6` Cliff, `7` HighlandGrass, `8` HighlandSnow, `9` Ramp.

---

## 4. Output Commands (`Vec<SimCommand>`) / 输出指令集

All commands are tagged by `"type"`:

| Command | JSON Format | Description |
| :--- | :--- | :--- |
| **Move / Attack-Move (March)** | `{"type":"move","faction":1,"units":[...],"target":[x,y],"attack_move":true}` | Move units; `attack_move: true` engages enemies along the route |
| **Patrol (Multi-waypoint)** | `{"type":"patrol","faction":1,"units":[...],"target":[x,y],"append":false}` | Set patrol loop (`append: true` adds waypoint to existing patrol) |
| **Hold Position** | `{"type":"hold_position","faction":1,"units":[...]}` | Hold ground and fire at targets in range |
| **Attack Specific Unit** | `{"type":"attack_target","faction":1,"units":[...],"target":{"index":4,"generation":1}}` | Focus-fire a specific enemy unit |
| **Stop** | `{"type":"stop","faction":1,"units":[...]}` | Cancel current orders |
| **Build Structure** | `{"type":"build_structure","faction":1,"builders":[...],"def_id":4,"pos":[x,y]}` | Order engineer(s) to construct a building at `(x, y)` |
| **Queue Production** | `{"type":"queue_production","faction":1,"factory":{"index":3,"generation":1},"def_id":14,"count":2}` | Queue `count` units at a completed factory/HQ |
| **Set Rally Point** | `{"type":"set_rally_point","faction":1,"factory":{"index":3,"generation":1},"target":[x,y]}` | Set rally point for newly produced units |

---

## 5. Native Rust Bot Option / 原生 Rust 零延迟接口

For ultra-fast micro across 10,000+ units with zero JSON serialization overhead, implement the `ironfront_sim::BotController` trait directly in Rust.

See the complete working reference Bot in [`bots/example_bot.py`](../bots/example_bot.py).
