# Ironfront RTS — 开放 Bot API 开发指南

Ironfront RTS 的核心仿真层（`ironfront_sim`）是纯无头确定性架构，支持 **任意编程语言或大模型 AI 编写自定义 Bot** 接入对战与观战！

## 接入方式

### 方式一：外部进程 JSON IPC（Python / Node.js / C++ / Go / LLM Agent）
在游戏主界面「遭遇战 / Bot 对战观战设置」中，将蓝方或红方控制者选为 **「外部脚本 Bot (JSON IPC)」**，填入启动命令（例如 `python bots/example_bot.py`）。

- **输入协议（`stdin`）**：引擎每 15 tick（约 2 次/秒）向你的进程写入 1 行受战争迷雾过滤的公平 `BotObservation` JSON：
  ```json
  {
    "tick": 150,
    "faction": 1,
    "world_width": 5120.0,
    "world_height": 5120.0,
    "credits": 2840.0,
    "income_per_sec": 61.0,
    "my_units": [
      {"id": {"index": 0, "generation": 1}, "def_id": 5, "def_name": "command_center", "faction": 1, "pos": [4400.0, 4400.0], "hp": 3500.0, "max_hp": 3500.0, "shield": 1200.0, "build_completion": 1.0, "rank": 0, "is_building": true, "build_queue_len": 0}
    ],
    "visible_enemies": []
  }
  ```
- **输出协议（`stdout`）**：你的 Bot 返回 1 行 `SimCommand` JSON 数组并立刻 `flush()`：
  - 移动 / 攻击移动：`{"type":"move","faction":1,"units":[{"index":12,"generation":1}],"target":[1200.0,1200.0],"attack_move":true}`
  - 巡逻：`{"type":"patrol","faction":1,"units":[...],"target":[2500.0,2500.0]}`
  - 原地警戒：`{"type":"hold_position","faction":1,"units":[...]}`
  - 集火目标：`{"type":"attack_target","faction":1,"units":[...],"target":{"index":4,"generation":1}}`
  - 建造建筑：`{"type":"build_structure","faction":1,"builders":[...],"def_id":20,"pos":[4200.0,4300.0]}`
  - 工厂队列：`{"type":"queue_production","faction":1,"factory":{"index":3,"generation":1},"def_id":14,"count":2}`

完整示例见仓库根目录 [bots/example_bot.py](file:///e:/Rust%20projects/ironfront/bots/example_bot.py)。

### 方式二：原生 Rust `BotController` Trait（零延迟万级单位微操）
直接实现 `ironfront_sim::BotController` Trait，即可在同进程零序列化开销下以微秒级速度操控上万单位。
