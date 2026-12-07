# Ironfront RTS — Modder 细节与手感制作指南 (V0.8)

本指南面向希望为 **Ironfront RTS** 制作精细军事单位、特色武器手感、自定义特效与音效的 MOD 作者。  
引擎遵循**零代码纯数据驱动**理念：修改或新增 `assets/` 目录下的 TOML、PNG 与音频文件，在游戏中按 **`F9`** 打开调试器并点击 **「🔄 热重载全部资源」** 即可秒级预览，无需重新编译 Rust 源码。

---

## 目录
1. [坐标系约定（最重要！）](#1-坐标系约定最重要)
2. [可复用特效库 (`assets/effects/*.toml`)](#2-可复用特效库-assetseffectstoml)
3. [挂点粒子发射器 (`[[emitters]]`)](#3-挂点粒子发射器-emitters)
4. [机械挂件与灯光 (`[[attachments]]`)](#4-机械挂件与灯光-attachments)
5. [武器打击感：后坐力、车体后仰、抛壳与尾迹](#5-武器打击感后坐力车体后仰抛壳与尾迹)
6. [多帧履带/行走动画 (`sprite_move_frames`)](#6-多帧履带行走动画-sprite_move_frames)
7. [事件驱动自定义音效 (`sfx_fire` / `sfx_impact` / `sfx_death`)](#7-事件驱动自定义音效-sfx_fire--sfx_impact--sfx_death)
8. [建筑网格占地 (`footprint_tiles`)](#8-建筑网格占地-footprint_tiles)
9. [游戏内 `F9` 挂点可视化调试器与一键热重载](#9-游戏内-f9-挂点可视化调试器与一键热重载)
10. [性能守则（为什么 10,000 单位依然流畅）](#10-性能守则为什么-10000-单位依然流畅)

---

## 1. 坐标系约定（最重要！）

所有单位与炮塔的局部偏移量统一使用 **`[forward, lateral]`**（单位：世界像素）：

- **`forward`（前/后）**：正值朝**车头/炮口方向**，负值朝**车尾方向**。
  - 例如：`[-15.0, 0.0]` 表示车尾正中（适合柴油排气管、散热格栅）；`[18.0, 0.0]` 表示炮口前方。
- **`lateral`（左/右）**：正值朝**右侧（右舷）**，负值朝**左侧（左舷）**。
  - 例如：`[-14.5, -5.5]` 和 `[-14.5, 5.5]` 表示车尾左右对称的双排气管；`[-1.5, -11.5]` 和 `[-1.5, 11.5]` 表示左红右绿的翼尖航行灯。
- **`dir_angle_deg`（粒子喷射方向角，度）**：
  - `0.0` = 朝前喷射
  - `180.0` = 朝车尾向后喷射（排烟/尾焰）
  - `90.0` = 朝右侧喷出（右侧抛壳口）
  - `-90.0` = 朝左侧喷出（左侧抛壳口）

> 提示：所有贴图素材均默认**朝右（+X 方向）**绘制，引擎会自动按单位朝向旋转。

---

## 2. 可复用特效库 (`assets/effects/*.toml`)

在 `assets/effects/` 下新建任意 `.toml` 文件，即可定义一个全局可复用的粒子/地面贴花模板。任何单位的 `[[emitters]]` 或 `[[weapons]]` 均可通过 `id` 引用它。

### 官方内置特效 ID 一览
| 特效 ID | 用途说明 |
| :--- | :--- |
| `diesel_exhaust` | 装甲车/战列舰柴油排烟（灰黑柔和烟团） |
| `heat_vent` | 怠速/工业设施散热热气（极淡灰白薄雾） |
| `damage_smoke` | 战损浓黑烟（HP 低于阈值触发） |
| `damage_sparks` | 重伤跳动电火花（HP 低于 30% 触发） |
| `brass_casing` | 抛出的黄铜弹壳（定向细长矩形） |
| `missile_trail` | 火箭弹/导弹高密度白灰尾烟 |
| `shell_trail` | 重型穿甲弹/舰炮飞行气浪轨迹 |
| `torpedo_wake` | 鱼雷水下气泡尾迹 |
| `weld_sparks` | 工程车建造建筑时的焊接电弧火花 |
| `railgun_vent` | 电磁炮蓄能/射击后的高温冷却蒸汽 |

### 自定义特效模板示例 (`assets/effects/my_custom_smoke.toml`)
```toml
id = "my_custom_smoke"
shape = "soft_circle"          # soft_circle | ring | rect | shield_rim | muzzle_cone
color_start = [0.22, 0.22, 0.24, 0.48]   # 初始 RGBA (0.0 ~ 1.0)
color_end   = [0.35, 0.35, 0.37, 0.0]    # 结束 RGBA（可省略，默认淡出 alpha 至 0）
size = [4.5, 4.5]              # 初始 [长, 宽]（世界像素）
grow = 9.0                     # 膨胀速率（像素/秒，负数则缩小）
speed = 18.0                   # 喷射初速度（像素/秒）
speed_jitter = 6.0             # 随机速度浮动 (+/-)
spread_deg = 22.0              # 随机喷射锥角 (+/- 度)
life = 0.65                    # 存活时间（秒）
life_jitter = 0.15             # 随机寿命浮动 (+/- 秒)
count = 1                      # 每次触发生成的粒子数量
decal = false                  # true = 绘制在地面贴花层；false = 空中粒子层
terrain_tinted = false         # true = 自动混入脚下地形颜色（沙地黄尘/雪地白雾）
```

---

## 3. 挂点粒子发射器 (`[[emitters]]`)

在任意单位/建筑 TOML 末尾追加 `[[emitters]]`，即可为车体或炮塔挂上冒烟、散热、战损起火、蓄能排气等细节。

```toml
# 坦克车尾左侧散热格栅：行驶时冒柴油烟
[[emitters]]
name = "rear_exhaust_left"
offset = [-14.5, -5.5]         # [forward, lateral]
# attach_to_turret = 0         # 可选：挂载到第 0 号炮塔上，随炮塔一起旋转
trigger = "moving"             # always | moving | idle | damaged_below | charging | taking_off_or_landing | under_construction
min_speed = 8.0                # 仅 moving 模式生效：低于此速度不排放
interval = 0.18                # 发射间隔（秒）
dir_angle_deg = 180.0          # 向车尾喷出
effect = "diesel_exhaust"      # 引用 assets/effects/*.toml 的 id
scale = 0.95                   # 缩放系数
min_zoom = 0.45                # 镜头拉远到 zoom < 0.45 时自动休眠，保证万人战场零开销！

# 怠速时的微弱散热气
[[emitters]]
name = "radiator_idle_vent"
offset = [-14.0, 0.0]
trigger = "idle"
interval = 0.48
dir_angle_deg = 180.0
effect = "heat_vent"
scale = 0.85
min_zoom = 0.60

# 血量低于 55% 冒战损黑烟
[[emitters]]
name = "hull_damage_smoke"
offset = [-6.0, 2.0]
trigger = "damaged_below"
hp_threshold = 0.55
interval = 0.20
dir_angle_deg = 160.0
effect = "damage_smoke"
scale = 1.0
min_zoom = 0.30
```

### 支持的触发器 (`trigger`)
| 触发器 | 触发条件 | 典型用途 |
| :--- | :--- | :--- |
| `always` | 建造完成后持续发射 | 发电厂/采集器排热口、反应堆冷却蒸汽 |
| `moving` | 单位速度超过 `min_speed` | 坦克柴油尾烟、战列舰烟囱、履带扬尘 |
| `idle` | 单位静止时 | 坦克怠速散热格栅热气、锅炉待机烟 |
| `damaged_below` | `hp / max_hp < hp_threshold` | 半血冒黑烟（`0.55`）、濒死冒电火花（`0.30`） |
| `charging` | 主武器正在蓄力 | 电磁炮/激光炮蓄能散热气与电弧 |
| `taking_off_or_landing` | 飞行器起飞或降落阶段 | 垂直起降喷口下洗气流 |
| `under_construction` | 建筑尚未建造完成 | 施工火花与尘雾 |

---

## 4. 机械挂件与灯光 (`[[attachments]]`)

用于给单位和建筑挂载**旋转雷达、旋转钻头、闪烁航行灯、跑道顺序引导灯、战损贴图覆盖层**，无需写任何动画代码。

- 若不填写 `sprite_key`，引擎会根据 `shape_color` 自动用 GPU 渲染高清程序化灯光或雷达杆；
- 若填写了 `sprite_key`（如 `"radar_dish"`），引擎会从 `assets/sprites/` 加载对应 PNG 贴图并应用旋转/闪烁/显隐动画！

```toml
# 示例 1：舰桥 / 基地旋转雷达
[[attachments]]
name = "bridge_radar"
offset = [4.0, 0.0]
size = [9.5, 2.0]
render_order = 4               # 渲染层级（越高越靠上）
mode = "spin"                  # static | spin | blink | damage_overlay
spin_speed = 2.3               # 旋转角速度（弧度/秒，负值逆时针）
shape_color = [0.78, 0.82, 0.86, 0.92]
# sprite_key = "my_radar_dish" # 可选：使用自定义 PNG 贴图

# 示例 2：左红右绿交替闪烁的翼尖航行灯
[[attachments]]
name = "port_nav_light"
offset = [-1.5, -11.5]
size = [3.2, 3.2]
render_order = 4
mode = "blink"
blink_freq = 1.4               # 闪烁频率（Hz）
blink_phase = 0.0              # 相位偏移（0.0 ~ 1.0），用于错开闪烁节奏
shape_color = [1.0, 0.22, 0.18, 0.95]

[[attachments]]
name = "starboard_nav_light"
offset = [-1.5, 11.5]
size = [3.2, 3.2]
render_order = 4
mode = "blink"
blink_freq = 1.4
blink_phase = 0.5              # 与左侧反相闪烁
shape_color = [0.22, 1.0, 0.38, 0.95]

# 示例 3：血量低于 50% 显示的战损焦痕贴图
[[attachments]]
name = "scorch_overlay"
sprite_key = "tank_damaged_decal"
offset = [0.0, 0.0]
size = [36.0, 36.0]
render_order = 2
mode = "damage_overlay"
hp_threshold = 0.50
```

---

## 5. 武器打击感：后坐力、车体后仰、抛壳与尾迹

在 `[[weapons]]` 下新增以下可选字段，即可让每一门火炮都有截然不同的厚重手感：

```toml
[[weapons]]
name = "120mm Smoothbore"
damage = 115.0
range = 250.0
cooldown = 1.65
# ... 常规武器属性 ...

# ── 打击感与特效扩展字段 ──
recoil_distance = 4.2          # 开火瞬间炮塔沿炮管反方向后缩距离（像素）
recoil_recover_speed = 11.5    # 炮管复位速度（像素/秒）
hull_kick = 1.8                # 开火时整个车体轻微向后顿挫的距离（像素）

eject_casing_offset = [-4.0, 4.5]  # 炮塔局部抛壳口 [forward, lateral]（正 lateral 自动向右抛，负向左抛）
casing_effect = "brass_casing"     # 抛壳特效模板 ID

trail_effect = "shell_trail"       # 弹药飞行途中持续拖曳的尾迹特效 ID（导弹/重炮/鱼雷）
impact_effect = "railgun_vent"     # 命中目标时额外叠加的自定义特效 ID
```

> 技巧：对于多炮塔单位（如重型战列舰的前后双三联装主炮），每个 `[[weapons]]` 的 `recoil_distance` 独立追踪，互不干扰！

---

## 6. 多帧履带/行走动画 (`sprite_move_frames`)

如果你为坦克履带或机甲双足绘制了多张帧贴图（放在 `assets/sprites/` 下），只需在单位顶层字段声明：

```toml
sprite_key = "main_battle_tank"
sprite_move_frames = [
    "main_battle_tank_f0",
    "main_battle_tank_f1",
    "main_battle_tank_f2",
]
```

单位静止时渲染默认 `sprite_key`；移动时引擎会根据行驶速度和相位自动循环切换 `sprite_move_frames` 中的贴图帧，履带/步态自然连贯。

---

## 7. 事件驱动自定义音效 (`sfx_fire` / `sfx_impact` / `sfx_death`)

将任意 `.wav`、`.ogg` 或 `.mp3` 音频文件放入 `assets/audio/` 目录（支持子文件夹扫描，以**不含扩展名的文件名**作为音效名）。例如放入 `assets/audio/120mm_cannon_boom.wav`，即可在 TOML 中直接绑定：

- **武器开火音效**（写在 `[[weapons]]` 下）：
  ```toml
  sfx_fire = "120mm_cannon_boom"
  ```
- **弹药命中音效**（写在 `[[weapons]]` 下）：
  ```toml
  sfx_impact = "armor_ricochet_heavy"
  ```
- **单位摧毁音效**（写在单位顶层字段，注意须位于所有 `[table]` / `[[weapons]]` 之前）：
  ```toml
  sfx_death = "tank_ammo_rack_explode"
  ```

> 若未配置或对应音频文件不存在，引擎会自动平滑回退到内置程序化军工合成音效，绝不会报错或静音。

---

## 8. 建筑网格占地 (`footprint_tiles`)

所有建筑采用 `32 × 32` 世界像素为一格的标准建造网格：

```toml
is_building = true
footprint_tiles = [3, 3]   # [宽格数, 高格数]，例如指挥中心/机场为 [3, 3]，采集器为 [2, 2]，炮塔为 [1, 1] 或 [2, 2]
```

该占地同时用于：
1. 玩家建造时的网格吸附与绿色/红色占位预览；
2. 鼠标左键拖拽连续建造（以及按住 `Shift` 连续排布）的步进间距；
3. 模拟层 `SimCommand::BuildStructure` 的权威防重叠校验（玩家与外部 AI Bot 统一受约束）。

---

## 9. 游戏内 `F9` 挂点可视化调试器与一键热重载

调挂点坐标不再靠盲猜！进入任意对局或沙盒测试：

1. 按下快捷键 **`F9`**（或在顶部 HUD 调试抽屉中点击 **`🔧 F9 挂点`**）。
2. 选中任意单位或建筑，屏幕将实时叠加高精度矢量辅助线：
   - **青色十字 + 箭头**：单位中心原点与 `forward` 正前方朝向；
   - **黄色空心圆**：每个武器炮塔的旋转枢轴 (`mount_offset`)；
   - **橙红色星点**：每个炮口发射点 (`muzzle_points` / `muzzle_offset`)；
   - **亮绿色圆点 + 方向箭头**：每个 `[[emitters]]` 粒子挂点位置及喷射方向 (`dir_angle_deg`)；
   - **亮紫色小框**：每个 `[[attachments]]` 机械挂件/灯光位置。
3. 屏幕左侧同步弹出 **「🔧 Modder 挂点与特效调试器 (F9)」** 浮动面板，完整列出当前选中单位的：
   - `visual_size`、特效库加载数量；
   - 所有 `[[weapons]]` 的 `recoil` / `hull_kick` / `trail` / `casing` / `sfx_fire`；
   - 所有 `[[emitters]]` 的坐标、触发器、特效 ID、缩放与 `min_zoom`；
   - 所有 `[[attachments]]` 的坐标、模式（`Spin`/`Blink`/`Static`/`DamageOverlay`）与尺寸。
4. 在外部编辑器改完 `.toml`、特效文件、PNG 贴图或音频后，直接点击面板里的 **「🔄 热重载全部资源 (TOML + 特效 + 贴图 + 音效)」**，战场上的单位会立刻按最新配置生效！

---

## 10. 性能守则（为什么 10,000 单位依然流畅）

Ironfront RTS 的细节引擎专为大规模万人战场设计，Modder 遵循以下实践即可在极高画面精细度下保持满帧：

1. **所有装饰性粒子发射器纯渲染端驱动**：`[[emitters]]` 不参与模拟层计算，自动享受**视口裁剪 + 战争迷雾裁剪 + 缩放 LOD (`min_zoom`)**。镜头拉远俯瞰全局时，车尾排烟和散热气自动休眠，零性能损耗。
2. **合理设置 `min_zoom`**：
   - 微小细节（怠速热气、小排气管）：建议 `min_zoom = 0.50 ~ 0.65`；
   - 中等特征（柴油尾烟、电火花）：建议 `min_zoom = 0.35 ~ 0.45`；
   - 战术关键反馈（战损浓烟）：建议 `min_zoom = 0.25 ~ 0.30`。
3. **避免将 `interval` 设得过小**：单发射器建议 `interval >= 0.14` 秒；若要更厚重的效果，优先调大特效的 `size` 与 `grow`，而非疯狂提高发射频率。


---

# V1.0 全沙盒 Mod 引擎扩展指南（多 Mod 覆写 / 全局规则 / 多资源 / 主动技能 / 自定义 UI / Rhai 脚本）

从 **V1.0** 起，Modder 无需修改一行 Rust 代码，即可掌控从全局数值公式、自定义多资源经济、单位主动技能到自定义 HUD 面板与事件脚本的**整套 RTS 沙盒**。官方仓库自带完整示范 Mod：`mods/tactical_command_demo/`，打开主菜单 **「模组管理」** 勾选并点击 **「💾 应用并热重载全部 Mod」** 即可体验。

---

## 11. 多 Mod 分层包结构与局部补丁 (`mods/<mod_id>/mod.toml`)

```text
mods/my_mod/
├── mod.toml                  # 模组清单 (id, name, version, author, description, load_order)
├── rules.toml                # 可选：全局战斗/老兵/经济/胜负规则（支持只写想改的字段！）
├── resources.toml            # 可选：自定义多资源（资金/电力/石油/人口/战术点，最多 8 种）
├── units/*.toml              # 可选：新增单位 或 用同 id 对官方单位做局部补丁合并！
├── buildings/*.toml          # 可选：新增建筑 或 局部补丁
├── effects/*.toml            # 可选：自定义粒子/烟雾模板
├── sprites/*.png             # 可选：覆盖任意单位/弹药/爆炸贴图或新增自定义贴图
├── audio/*.wav|.ogg|.mp3     # 可选：覆盖或新增自定义音效
├── ui/theme.toml             # 可选：全游戏 HUD 与菜单皮肤颜色/圆角定制
├── ui/panels/*.toml          # 可选：新建任意声明式自定义 HUD 面板与按钮
└── scripts/*.rhai            # 可选：沙盒化 Rhai 实时事件脚本
```

- **深度补丁合并（Deep Overlay Merge）**：若 Mod 中放置的 `units/main_battle_tank.toml` 只写了 `id = "main_battle_tank"` 与 `max_hp = 800.0`，引擎会自动保留官方坦克的全部武器、贴图与挂点，仅覆写你改动的字段！

---

## 12. 全局底层规则 (`rules.toml`)

```toml
[combat]
armor_mitigation_factor = 8.0        # 护甲减伤公式系数
highland_range_bonus = 0.12          # 高地射程加成
highland_sight_bonus = 0.20          # 高地视野加成
friendly_fire = false                # 是否允许误伤友军

[veterancy]
xp_per_kill_cost_ratio = 0.25        # 击杀经验占比
rank_thresholds = [75.0, 200.0, 450.0]
hp_bonus_per_rank = 0.12
fire_rate_bonus_per_rank = 0.12
regen_per_rank = 2.5

[economy]
sell_refund_ratio = 0.75             # 拆除回收比例
blueprint_refund_ratio = 1.00        # 刚放置蓝图取消退款比例
cancel_queue_refund_ratio = 1.00     # 取消待产队列退款比例

[victory]
mode = "annihilation"                # annihilation | scripted（交由脚本 declare_victory 判定）
```

---

## 13. 自定义多资源经济 (`resources.toml`)

支持三种资源类型（`kind`）：
- `stockpile`：累积型货币（如资金、石油、铀矿、战术点数），可存可花；
- `balance`：实时供需平衡型（如红警电力 MW），净值为负时自动触发 `low_balance_penalty`（降低全基地生产与火力效率并在顶栏标红警告！）；
- `cap`：上限占用型（如人口/补给），显示 `已用/上限`，达到上限时阻止生产新单位。

在任意单位/建筑 TOML 中通过以下三个表接入多资源：
```toml
[extra_costs]               # 建造/生产额外消耗（Cap 资源自动计入人口占用）
oil = 40.0
pop = 2.0

[resource_production]       # 完工后持续产出或提供电力/人口上限
power = 60.0
command_pts = 0.05

[resource_upkeep]           # 持续耗电或持续消耗维护费
power = 25.0
```

---

## 14. 单位主动技能 (`[[abilities]]`)

在任意单位/建筑 TOML 追加 `[[abilities]]`，即可在右侧指挥面板自动生成带冷却条的技能按钮：

```toml
[[abilities]]
id = "tank_overdrive"
display_name = "紧急超频推进"
description = "6 秒内移速 +45%、射速 +35%、装甲 +6"
target_mode = "instant"       # instant（瞬发）| point_target（点击后在战场标定坐标）
cooldown = 16.0
buff_duration = 6.0
buff_speed_mult = 1.45
buff_fire_rate_mult = 1.35
buff_armor_bonus = 6.0
heal_amount = 0.0             # 可选：瞬时回复血量
area_damage = 0.0             # 可选：范围伤害打击
area_radius = 0.0
area_armor_pen = 0.0
# transform_to = "siege_tank" # 可选：原地变形为另一个单位 ID！
trigger_script = true

[abilities.resource_costs]
credits = 60.0
```

---

## 15. 自定义 UI 换肤与声明式面板 (`ui/theme.toml` & `ui/panels/*.toml`)

- **全游戏换肤** (`ui/theme.toml`)：修改 `panel_bg`、`header_bg`、`border`、`card_bg`、`card_hover`、`text`、`accent_primary`、`accent_warning`、`accent_danger`、`rounding` 即可一键更换整套军工/沙漠/冷战/科幻皮肤。
- **新建自定义 HUD 面板** (`ui/panels/my_panel.toml`)：支持 `anchor`（`top_center` / `bottom_center` / `left_center` / `right_center` / `top_left` / `bottom_left`）和控件 `label` / `progress_bar` / `button` / `separator`。
- 按钮点击后自动走确定性指令 `SimCommand::ModUiAction`（天然兼容存档、回放与未来联机！）并回调脚本 `on_ui_action`。

---

## 16. 沙盒化 Rhai 事件脚本 API (`scripts/*.rhai`)

引擎内置纯 Rust 沙盒化的 Rhai 脚本运行时（无文件/网络权限，强制单次 50,000 操作上限防死循环，确定性 RNG 保证回放 100% 一致）。

### 可实现的事件钩子函数
| 钩子签名 | 触发时机 |
| :--- | :--- |
| `fn on_match_start(api)` | 对局第 1 帧启动时触发一次 |
| `fn on_timer(api, timer_id)` | 注册的周期/单次计时器到期时触发 |
| `fn on_unit_spawned(api, def_name, faction, x, y)` | 工厂生产出新单位时 |
| `fn on_unit_killed(api, victim_def, victim_fac, killer_fac, x, y)` | 任意单位/建筑被摧毁时 |
| `fn on_building_completed(api, def_name, faction, x, y)` | 工兵建成建筑时 |
| `fn on_ability_cast(api, faction, ability_id, x, y)` | 单位施放主动技能时 |
| `fn on_ui_action(api, faction, panel_id, action_id, x, y)` | 玩家点击 Mod 自定义 UI 按钮时 |

### `api` 沙盒方法速查
- **查询**：`tick()`、`world_width()`、`world_height()`、`spawn_x(fac)`、`spawn_y(fac)`、`get_resource(fac, res_id)`、`count_units(fac, def_name)`、`get_var(key)` / `set_var(key, val)`、`get_str(key)` / `set_str(key, val)`、`rand_range(lo, hi)`
- **世界操控**：`add_resource(fac, res_id, amt)`、`spend_resource(fac, res_id, amt)`、`spawn_unit(def_name, fac, x, y)`、`deal_area_damage(src_fac, x, y, radius, dmg, ap)`、`spawn_explosion(x, y, radius)`、`push_alert(fac, msg, x, y)`、`declare_victory(team)`、`set_timer(id, seconds, repeat)`
- **实时改 UI**：`ui_set_panel_visible(pid, vis)`、`ui_set_text(pid, wid, txt)`、`ui_set_progress(pid, wid, val)`、`ui_set_visible(pid, wid, vis)`、`ui_show_toast(txt, seconds)`
