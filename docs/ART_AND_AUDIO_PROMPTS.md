# Ironfront RTS — 外部美术与音效素材规格清单 & GPT 生图提示词

本引擎已完全解耦美术与音效资源：
- **贴图放置路径**：`E:\Rust projects\ironfront\assets\sprites\custom\<文件名>.png`
- **音效放置路径**：`E:\Rust projects\ironfront\assets\audio\<文件名>.wav`（同样支持 `.ogg` / `.mp3`）
- **热加载**：放入素材后，直接在游戏主界面进入「🧩 模组与资产管理」点击 **🔄 重新加载配置与贴图**（或重启游戏）即可立即生效！

---

## 一、 像素美术统一硬性规范（发给 GPT 时务必附上）

1. **视角**：严格 **90° 正顶视图（Strict 90-degree top-down orthographic view）**，不要斜视角/透视畸变！
2. **朝向**：所有单位与独立炮塔 **严格朝向正右方（Facing RIGHT / +X）**！
3. **背景**：**纯透明背景 PNG（Transparent background, NO drop shadow）**（引擎会自动根据地面/飞行高度生成实时动态阴影）。
4. **分辨率**：引擎支持 **任意分辨率无损打包**！推荐给 GPT 生成 **256×256 或 512×512**（或者 128×128 像素风），游戏内会自动严格按 TOML 里的 `visual_size` 缩放到合适大小，不会丢画质！
5. **自动阵营换色规则（可选但强烈推荐）**：
   - 如果希望单位在蓝方/红方阵营自动换色，把装甲上的**小面积阵营条纹/徽记**涂成 **纯品红色系（`#C800C8` ~ `#FF00FF`，即 R=B 且 G=0）**，引擎 GPU Shader 会自动保留明暗渐变并替换成对应阵营色！
   - 机身主体保持 **写实军工深灰/炭黑/暗钢/橄榄绿**，带 1px 深黑描边与金属高光做旧质感（参考《铁锈战争 / 命令与征服》风格）。

### 通用风格前缀（每张图可直接粘贴在最前面）
> `Strict 90-degree top-down orthographic view, facing RIGHT (+X), gritty realistic military pixel art RTS game sprite in the style of Rusted Warfare and Command & Conquer, dark gunmetal steel and weathered olive military armor with panel lines, rivets, directional top-left metallic lighting, crisp 1px dark outline, small bright magenta (#E000E0) team-color accent stripes only, centered on square canvas, completely transparent background, no ground shadow, no text, no UI.`

---

## 二、 全部贴图文件清单与专属提示词

> **注意**：带独立旋转炮塔的单位分为 **底盘（无炮塔）** + **独立炮塔（中心对齐旋转轴）** 两张 PNG！

### A. 建造单位（3 张）
| 文件名（放入 `assets/sprites/custom/`） | 推荐尺寸 | GPT 专属主体描述（接在通用前缀后） |
| :--- | :--- | :--- |
| `combat_engineer.png` | 256×256 | `6-wheeled amphibious military combat engineer armored vehicle chassis WITHOUT crane turret, front yellow-and-black hazard striped steel dozer blade, armored cockpit glass, dark weathered steel hull` |
| `engineer_crane.png` | 256×256 | `compact top-down rotating mechanical construction crane arm and welding emitter turret, yellow hazard stripes, pivot centered at middle of canvas, arm pointing right` |
| `naval_engineer.png` | 256×256 | `compact military naval construction barge ship, twin front yellow crane arms with glowing blue welding tips, dark naval steel deck, armored bridge` |

### B. 陆军（5 种，含履带/步兵双帧可选）
| 文件名 | 推荐尺寸 | GPT 专属主体描述 |
| :--- | :--- | :--- |
| `shock_trooper.png` | 128×128 | `single top-down armored sci-fi military rifleman soldier, dark olive ballistic helmet and armor vest, holding a realistic dark assault rifle on the right side pointing right` |
| `shock_trooper_m.png` | 128×128 | `same top-down military rifleman soldier in walking stride frame (boots shifted slightly), holding assault rifle pointing right` |
| `scout_buggy.png` | 256×256 | `fast 4-wheel military reconnaissance armored buggy hull WITHOUT turret, rugged off-road tires, sloped olive-gray armor hood, tinted armored windshield` |
| `main_battle_tank.png` | 256×256 | `heavy modern main battle tank armored hull WITHOUT turret, realistic dark steel caterpillar treads on top and bottom edges, sloped front glacis armor, rear engine exhaust vents, weathered olive-gray steel` |
| `main_battle_tank_m.png` | 256×256 | `identical main battle tank hull with caterpillar tread lugs shifted slightly forward for rolling animation frame 2` |
| `rocket_artillery.png` | 256×256 | `tracked military MLRS rocket artillery vehicle hull WITHOUT launcher pod, forward armored cab, rear flat mounting deck, weathered dark olive steel` |
| `rocket_artillery_m.png` | 256×256 | `identical MLRS rocket artillery hull with treads shifted slightly for rolling animation frame 2` |
| `aegis_mech.png` | 256×256 | `heavy bipedal sci-fi siege walker mech lower torso and armored legs WITHOUT upper turret, wide heavy mechanical feet, glowing blue energy core in center, weathered gunmetal armor` |

### C. 海军（5 种）
| 文件名 | 推荐尺寸 | GPT 专属主体描述 |
| :--- | :--- | :--- |
| `patrol_gunboat.png` | 256×256 | `sleek fast V-hull military naval patrol gunboat WITHOUT turret, dark slate naval steel deck, compact armored wheelhouse, twin stern engines` |
| `missile_destroyer.png` | 256×256 | `modern guided-missile naval destroyer warship hull WITHOUT main turret, sharp bow, foredeck vertical launch missile hatches, stern helipad with H marking, weathered naval gray steel` |
| `heavy_battleship.png` | 512×512 | `massive dreadnought heavy military battleship hull WITHOUT main turret, wide armored naval deck, central superstructure bridge tower, secondary side guns, rivets and deck planking, dark slate steel` |
| `attack_submarine.png` | 256×256 | `sleek dark charcoal stealth military attack submarine, streamlined teardrop hull, central conning tower sail, diving planes and stern rudder` |
| `aegis_cruiser.png` | 512×512 | `futuristic faceted stealth Aegis shield naval cruiser hull WITHOUT railgun turret, glowing cyan energy shield ring generator embedded midship, phased-array radar superstructure, dark naval steel` |

### D. 空军（5 种）
| 文件名 | 推荐尺寸 | GPT 专属主体描述 |
| :--- | :--- | :--- |
| `interceptor.png` | 256×256 | `sleek supersonic swept-wing military interceptor fighter jet, dark charcoal stealth fuselage, glossy tinted cockpit canopy, twin wingtip missile rails, metallic panel lines` |
| `assault_gunship.png` | 256×256 | `armored military attack helicopter gunship fuselage WITHOUT main rotor blades, tandem cockpit glass, stub wings loaded with rocket pods, tail boom and tail fin, dark olive-gray steel` |
| `heavy_bomber.png` | 512×512 | `wide stealth flying-wing heavy strategic military bomber aircraft, dark charcoal composite armor, quad jet exhaust nozzles at rear, recessed cockpit, panel seams` |
| `shield_frigate.png` | 256×256 | `futuristic twin-hull catamaran aerial shield support frigate airship, large central glowing cyan shield dome emitter, armored steel nacelles` |
| `flying_fortress.png` | 512×512 | `colossal heavy armored aerial flying fortress gunship hull WITHOUT top turret, massive wide wings, four heavy turbine engine nacelles, dark steel armor plating` |

### E. 独立旋转炮塔 & 旋翼（8 张，中心对齐旋转轴，炮口严格朝正右方 +X）
| 文件名 | 推荐尺寸 | GPT 专属主体描述 |
| :--- | :--- | :--- |
| `turret_mg.png` | 256×256 | `top-down compact rotating twin-barrel 20mm rotary autocannon turret, two parallel dark gunmetal barrels pointing RIGHT, pivot centered` |
| `turret_tank.png` | 256×256 | `top-down realistic main battle tank armored turret with single long 120mm cannon barrel and muzzle brake pointing RIGHT, commander hatch, weathered olive-gray steel, pivot centered` |
| `turret_mlrs.png` | 256×256 | `top-down rotating multi-tube rocket launcher pod turret with 4 rows of red-tipped missiles pointing RIGHT, pivot centered` |
| `turret_mech.png` | 256×256 | `top-down heavy sci-fi mech upper weapon mount with wide twin heavy plasma cannon arms on top and bottom pointing RIGHT, glowing blue plasma coils, pivot centered` |
| `turret_battleship.png` | 256×256 | `top-down heavy naval battleship armored turret with TRIPLE parallel long 406mm cannon barrels pointing RIGHT, weathered steel, pivot centered` |
| `turret_railgun.png` | 256×256 | `top-down heavy futuristic electromagnetic railgun turret with twin parallel steel rails and glowing cyan energy core gap pointing RIGHT, pivot centered` |
| `turret_pd_emitter.png` | 256×256 | `top-down compact sci-fi point-defense laser emitter lens turret pointing RIGHT, metallic housing and glowing cyan optic core, pivot centered` |
| `rotor_blades.png` | 256×256 | `top-down 4-blade military helicopter main rotor assembly, dark metallic hub in exact center with 4 sleek dark rotor blades` |

### F. 建筑与防御塔底座（9 张）
| 文件名 | 推荐尺寸 | GPT 专属主体描述 |
| :--- | :--- | :--- |
| `command_center.png` | 512×512 | `massive octagonal military command center HQ bunker on reinforced concrete pad, four corner armored bastions, radar dish, glowing cyan central command dome, weathered steel` |
| `resource_extractor.png` | 256×256 | `industrial military resource drill extractor building on concrete pad, rotating heavy mechanical drill head, yellow hazard stripes, storage tanks` |
| `land_factory.png` | 512×512 | `heavy military tank and vehicle assembly factory building, concrete exit ramp facing RIGHT with yellow hazard markings, industrial ribbed steel roof with skylights and exhaust stacks` |
| `naval_shipyard.png` | 512×512 | `U-shaped naval drydock shipyard floating structure open to the RIGHT, twin yellow overhead gantry cranes, dark naval steel piers` |
| `airfield.png` | 512×512 | `military concrete airfield runway tarmac pad oriented horizontally with white runway dashes, armored control tower and hangar on top-left corner` |
| `turret_base.png` | 256×256 | `octagonal reinforced concrete and steel military turret bunker base with circular mounting ring in center, sandbag/armor trim` |
| `turret_pd_base.png` | 256×256 | `high-tech circular armored concrete point-defense laser tower base with glowing cyan power conduits around center ring` |
| `turret_heavy_base.png` | 256×256 | `heavy square reinforced concrete fortress artillery bunker foundation with thick steel turret ring in center` |
| `shield_generator.png` | 256×256 | `military area energy shield generator structure on concrete pad, heavy steel coils surrounding a bright glowing cyan central projector orb` |

---

## 三、 外部真实音效文件清单（放入 `E:\Rust projects\ironfront\assets\audio\`）

推荐直接在 **Pixabay / Freesound.org / Kenney / OpenGameArt (CC0 免费商用)** 搜索下载真实军事音效，重命名为以下文件名（`.wav` / `.ogg` / `.mp3` 均可）直接放入 `assets/audio/` 目录即可生效：

| 文件名（不含后缀） | 用途 | 推荐搜索关键词 |
| :--- | :--- | :--- |
| `rifle.wav` | 步兵步枪 / 轻机炮开火 | `assault rifle single shot dry` / `machine gun crisp` |
| `cannon.wav` | 坦克 120mm 主炮 / 战列舰重炮 | `tank cannon fire heavy boom` |
| `missile.wav` | 火箭炮 / 驱逐舰 / 战机导弹发射 | `missile launch whoosh rocket` |
| `laser.wav` | 点防御拦截激光 / 等离子炮 | `sci-fi laser zap short crisp` |
| `railgun.wav` | 磁轨炮超高速发射 | `railgun sci-fi heavy cannon crack` |
| `shield_hit.wav` | 护盾吸收伤害受击 | `energy shield impact deflect` |
| `explosion_land.wav` | 陆地单位/建筑爆炸 | `military artillery explosion rumble` |
| `explosion_water.wav` | 海军/水面爆炸水柱 | `water explosion splash heavy` |
| `ui_click.wav` | 选中单位 / 菜单点击 | `tactical ui click metallic` |
| `order_ack.wav` | 下达移动/攻击/建造指令 | `military radio beep confirm` |
