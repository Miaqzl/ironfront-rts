# IRONFRONT RTS

[English](#english) | [中文](#中文)

---

<a name="english"></a>
## English

**IRONFRONT RTS** is a high-performance 2D real-time strategy (RTS) engine and game written in **Rust + wgpu**, inspired by *Rusted Warfare* and engineered from the ground up to simulate **10,000+ units smoothly** while exposing an **open JSON Bot API** for AI-vs-AI and Human-vs-AI battles.

### Key Features

- **10,000+ Unit Performance Architecture**
  - Headless, rendering-decoupled Structure-of-Arrays (SoA) simulation (`ironfront_sim`), zero-allocation flat Spatial Hash Grids, Rayon parallel steering/targeting, and domain-aware Flow Field pathfinding.
  - Verified Release benchmark: **~4.1 ms/tick** at 10,000 active units with projectiles and point-defense interceptions.
  - GPU-instanced `wgpu` rendering (`ironfront_render`) with bilinear GPU Fog of War, 3-tier organic heightfield terrain, and VSync / background power throttling.
- **Open Bot API (AI vs AI & Human vs AI)**
  - Supports up to **10 factions** (1v1 through 5v5, custom `X vs Y`, 10-player FFA, or pure Bot-vs-Bot spectator mode).
  - External Bots communicate via a clean JSON-lines protocol over `stdin` / `stdout` — write a Bot in Python, Rust, Node.js, or any language (see [`docs/BOT_API.md`](docs/BOT_API.md) and [`bots/example_bot.py`](bots/example_bot.py)).
- **Deep RTS Combat & Moddable Data-Driven Design**
  - All units, buildings, turrets, and weapons are defined in TOML under `assets/units/` and `assets/buildings/`.
  - **Multi-turret & custom staggered multi-barrel firing** (`mount_offset`, `render_order`, `barrel_fire_order`, `barrel_delay`, `turret_fixed`, `firing_arc_deg`).
  - **Rich projectile mechanics**: Area splash damage, weapon charge-up (`charge_time`), shield penetration (`shield_pierce`), Point Defense mid-air interception (and uninterceptable railguns), parabolic ballistic arcs (`ballistic_arc`), and mortar scatter (`inaccuracy_radius`).
  - **Altitude & Flight States**: Fixed-wing jets vs VTOL hovercraft takeoff/cruise/landing layers, submarines, shields, unit mass physics, veterancy XP/ranks, and stand-off engineer construction/repair beams.
  - **Configurable Building Grid Footprints**: Supports `footprint_tiles = [W, H]` (e.g. `2x2`, `3x2`, `4x2`, `3x3`) with OCD alignment grid snapping and overlap validation.
- **Custom Match Room & Post-Match Battle Report**
  - Full-screen Match Room with live map preview + numbered `1–10` spawn pins, 6 official maps + 6 procedural custom-seed terrain archetypes, economy multiplier (`0.5x–5x`), starting force presets, shared ally vision & shared ally control toggles, defeat/victory detection, continue-spectating mode, and per-faction post-match statistics.

### Workspace Structure

```text
ironfront/
├── assets/
│   ├── units/          # Land, Sea, Air, Builder unit TOML definitions
│   ├── buildings/      # HQ, Factories, Extractors, Turrets TOML definitions
│   ├── sprites/custom/ # Resolution-independent custom PNG sprites
│   └── audio/          # External WAV/OGG/MP3 sound effects (drop-in)
├── bots/               # Example external AI Bot (Python)
├── docs/               # Bot API specification & art/audio prompts
└── crates/
    ├── ironfront_core   # Math, IDs, Terrain, Map presets, SimCommand protocol
    ├── ironfront_data   # TOML data schemas, registry, user settings
    ├── ironfront_sim    # Headless SoA simulation, flow fields, FoW, Bots
    ├── ironfront_assets # Dynamic shelf sprite atlas packer
    ├── ironfront_audio  # External audio loader & spatial playback (rodio)
    ├── ironfront_render # wgpu instanced 2D renderer, WGSL shaders, VFX
    └── ironfront_app    # Windowing (winit), HUD & Match Room UI (egui)
```

### Quick Start

**Prerequisites**: Rust toolchain (stable, 1.80+).

```bash
# Run the game in Release mode (recommended for full performance)
cargo run --release -p ironfront_app

# Run the 10,000-unit headless simulation benchmark
cargo test --release -p ironfront_sim -- --nocapture
```

### Controls (Customizable in Settings)

- **Left Click / Drag**: Select unit(s) or inspect visible allied/enemy units; double-click selects all visible units of the same type.
- **Right Click (Tap)**: Move / Attack / Set Rally Point.
- **Right Drag** (or Middle Drag / `WASD` / Arrow Keys): Pan camera; **Mouse Wheel**: Zoom.
- **`Q`**: Attack-Move | **`P`** (+ `Shift` for multi-waypoint loop): Patrol | **`H`**: Hold Position | **`X`**: Stop | **`Space`**: Pause | **`ESC`**: Menu / Settings.

---

<a name="中文"></a>
## 中文

**IRONFRONT RTS** 是一款使用 **Rust + wgpu** 从零打造的高性能 2D 即时战略（RTS）引擎与游戏，灵感源自《铁锈战争（Rusted Warfare）》，支持**万级单位流畅同屏仿真**，并内置**开放式 JSON Bot API**，既适合玩家亲自指挥，也专为让不同 AI 编写 Bot 自动对战观战而设计。

### 核心特性

- **万级单位高性能架构**
  - 纯无头、与渲染完全解耦的 SoA（Structure-of-Arrays）仿真内核（`ironfront_sim`），配合零分配平铺空间哈希网格、Rayon 多线程并行决策与分领域流场寻路。
  - Release 模式实测：**10,000 单位同屏混战（含弹药与点防拦截）平均耗时约 `4.1 ms/tick`**。
  - 基于 `wgpu` 的 GPU 实例化渲染（`ironfront_render`），支持 GPU 双线性平滑战争迷雾、三层地形高程、VSync 与后台低功耗限帧。
- **开放 Bot API（支持 AI 互相打架与人机对战）**
  - 支持最多 **10 阵营**（预设 `1v1 ~ 5v5`、自定义 `X vs Y`、10 人混战或纯 Bot 观战模式）。
  - 外部 Bot 通过标准 `stdin` / `stdout` 的 JSON 行协议通信，可用 Python / Rust / Node.js 等任意语言编写（详见 [`docs/BOT_API.md`](docs/BOT_API.md) 与示例脚本 [`bots/example_bot.py`](bots/example_bot.py)）。
- **深度战斗机制与高度可扩展的数据驱动设计**
  - 所有陆海空单位、建造者、核心建筑与防御塔均通过 `assets/` 下的 TOML 文件配置，支持任意分辨率 PNG 贴图自动缩放。
  - **多炮塔与自定义多炮管错峰齐射**：支持 `mount_offset`、`render_order` 渲染排序、`barrel_fire_order`（如 `[0, 2, 1]` 顺序发射）、`barrel_delay` 发射间隔、以及固定炮塔整车转向（`turret_fixed`）。
  - **丰富武器/弹药机制**：范围溅射（Splash）、蓄能发射（`charge_time`）、护盾穿透（`shield_pierce`）、点防中段拦截与不可拦截磁轨炮、抛物线高抛弹道（`ballistic_arc`）与迫击炮落点散布（`inaccuracy_radius`）。
  - **立体战场与物理细节**：固定翼战机巡航盘旋 vs 垂直起降（VTOL）悬停、潜艇隐蔽层、单位质量防推挤、老兵击杀晋升、建造者远程纳米光束建造/维修、分地形专属运动特效（沙地/雪地/草地/水花/尾流）。
  - **强迫症建筑网格与多格占格系统**：支持在 TOML 中配置 `footprint_tiles = [宽, 高]`（如 `2x2`、`3x2`、`4x2`、`3x3`），省略时自动按碰撞半径推导，支持网格吸附对齐与重叠检测。
- **独立自定义战役房间与战后报表**
  - 全屏自定义房间：实时地图预览与 `1~10` 号出生点标号、6 张官方图 + 6 套自定义种子地形模板、经济倍率（`0.5x ~ 5x`）、开局配置预设、友军视野共享、友军单位控制权共享。
  - 完整胜负/战败淘汰判定，支持**战败后继续观战（上帝视野）**与全阵营**战后数据报表**。

### 快速开始

**环境要求**：Rust 工具链（Stable 1.80+）。

```bash
# 以 Release 模式编译并启动游戏（推荐）
cargo run --release -p ironfront_app

# 运行 10,000 单位无头仿真性能基准测试
cargo test --release -p ironfront_sim -- --nocapture
```

### 常用操作（均可在游戏设置中自定义）

- **左键点选 / 框选**：选择己方/可控单位，或点击任意视野内的友军/敌军查看状态；双击全选屏幕内同类单位。
- **右键短按**：移动 / 攻击 / 设置工厂集结点。
- **右键拖拽**（或中键拖拽 / `WASD` / 方向键）：平移镜头；**鼠标滚轮**：缩放视角。
- **`Q`**：攻击移动 | **`P`**（按住 `Shift` 可设置多点循环巡逻）：巡逻 | **`H`**：原地警戒 | **`X`**：停止 | **`Space`**：暂停 | **`ESC`**：菜单与设置。
