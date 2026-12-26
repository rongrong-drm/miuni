# Miuni 输入法架构草案

> 状态：M1 已实现；M2 罗马字与 Mozc 词典转换、M3 自然码双拼、M4 五笔引擎、M5 三语言加权混合与热重载、U/V 临时模式、个人词库与候选菜单已接入。中文默认使用随应用安装的 MIT 基础词库与万象拼音核心词库（CC BY 4.0），五笔默认使用随应用安装的水杉输入法 98 五笔词库（GPL-3.0 及上游通知），日文默认使用随应用安装的全量 Mozc 词典；这些词库与候选字体作为安装包的数据文件安装到系统目录，不在编译时嵌入二进制。已确定：niri、自然码双拼、同一组字段内的中/日/英混合分词、逐项记录上游与许可证并提供通用导入器。所有东亚文字统一按 Unicode 18.0 CJK 统一表意文字区段处理。

## 1. 目标

- Linux 原生输入法，以 Wayland 为主，第一目标为 niri；XWayland 应用通过内置 XIM 服务适配。
- 不依赖 IBus、Fcitx、Rime 等现有输入法运行时或框架。
- 仅面向美式键盘，但仍通过 `xkbcommon` 解析实际 keymap，不硬编码物理键码。
- Rust 实现，本地词典与规则，轻量、低延迟、可测试。
- 语言/输入方案以模块方式拼装：
  - 初始模块：中文、日文、英文。
  - 中文：自然码双拼、五笔 86。
  - 日文：romaji，不支持假名键盘布局。
  - 英文：直接输入、补全与基础预测。
- 同一拼装中可启用 2–3 种语言，并调整语言权重。
- 支持同一段 preedit 内混合中/日/英，而不只是手动切换语言。
- 单语言模式与传统输入法一样使用。
- 新增语言时只新增模块、词典导入器和配置，不修改组合逻辑，也不枚举语言组合。

## 2. 技术边界

### 2.1 “不依赖输入法框架”不等于“所有 Wayland 桌面通用”

Wayland 核心协议没有让普通客户端全局抓取键盘并向任意应用插入文本的能力。输入法必须由合成器通过 Wayland 输入法协议接入：

- 应用侧：`text-input-unstable-v3` 等协议。
- 输入法侧：`input-method-unstable-v2` 或 `input-method-unstable-v1`。
- 原始按键转发/合成：部分协议组合还需要 `virtual-keyboard-unstable-v1`。

因此：

1. 可以直接用 Rust 实现 Wayland 协议客户端，不需要 IBus/Fcitx。
2. 但目标合成器必须实现相应输入法协议。
3. 不支持 text-input 的应用无法获得完整 preedit/候选体验；部分场景只能做原始按键转发或有限文本注入。
4. `virtual-keyboard` 单独不够：它不能接收原始键盘事件，也不能独立完成 preedit/候选交互。

### 2.2 niri 路线

niri 已实现：

- `zwp_input_method_manager_v2`
- `zwp_text_input_manager_v3`
- `zwp_virtual_keyboard_v1`
- input-method popup surface

因此 Miuni 第一版直接实现 `input-method-unstable-v2` 客户端，不先做 v1 适配。

需要保留版本/行为测试，特别是：

- 输入法通过 virtual keyboard 透传按键时的防循环路径。
- popup 在焦点切换、窗口关闭和屏幕边界处的定位。
- 不同应用对 text-input-v3 的 surrounding text、delete、preedit 支持程度。

niri 历史上有若干 popup 定位问题。UI 层应在失焦时隐藏或销毁 popup，重新激活时创建，避免复用已经失效的 parent surface；其余合成器问题记录为兼容性测试，不污染输入法核心。

### 2.3 键盘抓取中的键码偏移

`zwp_input_method_keyboard_grab_v2.key` 在协议上沿用 `wl_keyboard.key` 的约定，
即 evdev 键码加 8（XKB keycode）。但 niri 26.04 使用的 smithay 实现发送的是
**未加 8 的 evdev 键码**（`KeyboardGrab::input` 中 `keycode.raw() - 8`）。
因此：

- 查询 `xkbcommon` 键符、更新 XKB 状态时必须使用 `evdev + 8`；
- 通过 `zwp_virtual_keyboard_v1.key` 透传时保持原始 evdev 键码，合成器会自行加 8。

两者混用会让所有按键整体偏移 8 位（例如按 `a` 得到 `u`，Shift 被当成 `g`），
表现为“完全无法输入”。日志中的 `keymap ready: layouts [...]` 会打印合成器实际
下发的布局（美式键盘为 `English (US)`），便于确认读取的是当前键盘而非硬编码布局。

## 3. 核心概念

### 3.1 LanguageProfile：语言配置

一个语言配置包含：

- `language_id`：如 `zh`、`ja`、`en`。
- 一个或多个输入方案模块：如自然码双拼、五笔、romaji、latin。
- 词典与规则引用。
- 模块私有设置：双拼键位、五笔版本、romaji 规则、标点、候选数、自动上屏、用户词典等。

语言配置独立存在，不依赖它被如何拼装。

### 3.2 SchemeModule：输入方案模块

最小模块单元，例如：

- `zh-double-pinyin-ziranma`
- `zh-wubi86`
- `ja-romaji`
- `en-latin`

模块不直接拥有组字缓冲区，而是对协调器给出的原始输入片段做分析，输出“格边”：

- 从哪个字符位置消费到哪个字符位置。
- 产生的候选文本或 preedit 文本。
- 模块置信度/对数概率。
- 是完整候选还是尚未完成的解析。
- 可选的读音、注解、语言标签。

这种方式让多个模块可以并行分析同一段输入，并支持同一段内混合分词。

### 3.3 Assembly：拼装

Assembly 只引用现有 LanguageProfile，并附加：

- 语言权重。
- 可选的启用/禁用状态。
- 可选的临时上下文修正。

### 3.3.1 语言池与选择

- **语言池**是安装的语言模块集合，会持续增长，上限不设。
- **Assembly** 是从池中选出的 1 到 3 种语言，可带权重。
- 上限 3 是产品约束（“选 3 种拼装”），不是架构约束。

### 3.3.2 拼装是组合，不是排列

Assembly 不是“固定 3 个槽位”，而是一棵加权组合树：

```text
1           一种语言
1+1         两种语言
2+1         一个已有的二元组合 + 一种语言
1+1+1       三种语言（等价于 2+1 的扁平形式）
```

叶子是语言，内部节点是带权重的组。组可以保存、复用、整体调权，也可以再和别的部分组合。
因此实现里没有 `C(N,3)` 的组合枚举，只有“树 + 扁平化”。

权重沿路径相乘得到有效权重，例如：

```text
(zh 1.0 + ja 1.0) × 0.8, 再与 en 1.0 组成 × 2.0
=> zh 1.6, ja 1.6, en 2.0
```

扁平化按叶子首次出现顺序生成槽位顺序，这个顺序就是每个位置评分向量的下标顺序。
语言池增长不会移动已有槽位。

示例：

```toml
[profiles.zh]
language = "zh"
schemes = ["double_pinyin_ziranma", "wubi86"]

[profiles.ja]
language = "ja"
schemes = ["romaji"]

[profiles.en]
language = "en"
schemes = ["latin"]

# 1
[assemblies.zh_standalone]
slots = [{ profile = "zh", weight = 1.0 }]

# 1+1
[assemblies.zh_ja]
slots = [
  { profile = "zh", weight = 1.0 },
  { profile = "ja", weight = 0.8 },
]

# 2+1：引用上面已保存的二元组合，再拼一段英文
[assemblies.zh_ja_en]
parts = [
  { assembly = "zh_ja", weight = 1.0 },
  { profile = "en", weight = 1.2 },
]
```

语言权重作用于该语言的所有方案，方案内部仍保留自己的优先级和设置。自然码双拼与五笔可以同时参与中文候选，也可以配置为 only-primary。

### 3.3.3 加语言的成本

- 加语言 = 池里多一个 profile + 该语言自己的评分器/词典/音节表。
- 不需要重训其他语言，不需要新增组合配置，不需要改解码器。
- 已有 assembly 可以原样保留，也可以把某个槽位替换成新语言。
- 评分器按语言独立存在；换选择只改变“问哪几个评分器”，不改模型。
- 评分器有两层输出：每字节语言概率（n-gram）和片段结构证据（音节表/词表）。
  后者按格边生效，不参与字节级概率，避免把“片段合法性”错当成“单字节语言概率”。

## 3.4 1+1+1 模式

三种语言也可以不混排，而是作为三个独立槽位，用按键显式切换。这是“像传统输入法一样用”的形态：

```text
slot a (zh)  ─┐
slot b (ja)   ├─ 只有 active 槽位参与组字
slot c (en)  ─┘
```

- 每个槽位是独立的单语言 assembly，不共享候选。
- 三个槽位语言可自定义，允许重复（例如两个槽位都是中文、不同方案）。
- 切换时先把候选框当前选中的候选（默认 1 号）提交，再切换；没有候选则提交原始输入。
- Shift 单击的协议处理有两种模式，默认 `forward`，见 3.4.1。
- 切换后清空组字缓冲，避免把上一个语言的编码带过去。
- 与 mixed 模式互不依赖：mixed 用组合树，1+1+1 用单语言槽位。

默认按键是 **Shift 单击**（按下与松开之间没有其他按键）轮换 `a → b → c → a`。

按键与目标都可配置：

```sh
miuni-daemon --slots zh,ja,en
miuni-daemon --slots zh,ja,en --slot-binding shift-tap=toggle:0,1
miuni-daemon --slots zh,ja,en \
  --slot-binding shift-tap=toggle:0,1 \
  --slot-binding ctrl+space=toggle:0,2
```

规则：

- 触发写法：`<modifier>-tap` 或 `<modifier>+...+<key>`。
- 动作写法：`cycle`、`activate:N`、`toggle:N,M`。
- 和弦要求修饰键**完全匹配**，`ctrl+space` 不会匹配 `ctrl+alt+space`。
- 多条绑定按顺序匹配，第一条生效。
- `toggle` 从第三个槽位触发时跳到 `second`。
- Shift 单击在松开时判定；按住 Shift 输入大写或组合键不算单击。

注意：槽位只决定“用哪个语言”，具体能力仍取决于是否装载了该语言的模块。

### 3.4.1 Shift 单击的两种协议处理
Shift 是否单击只能在**松开**时确认，所以存在两种实现：

| 模式 | 行为 | 应用看到 | 代价 |
| --- | --- | --- | --- |
| `forward`（默认） | 按下/松开立即转发，松开时判定并切换 | 一次空按 Shift | 几乎无害；零延迟 |
| `swallow` | 扣住 Shift 与修饰键状态，松开判定 | 单击完全不可见 | Shift 组合键有延迟 |

`swallow` 的细节：

- 按住 Shift 时，`Key` 和 `Modifiers` 事件都先缓存，不转发。
- 出现其它按键 → 判定为组合键，按“修饰键状态 → Shift 按下 → 该键”顺序补发。
- 只松开 Shift → 丢弃缓存并切换语言，应用完全看不到这次 Shift。

默认选 `forward`：主流输入法都避免延迟修饰键，因为那会拖慢所有大写输入，
而单独的 Shift 在文本框中通常没有任何效果。

配置方式（当前是高级命令行选项，后续可放进设置界面）：

```sh
miuni-daemon --slots zh,ja,en --shift-tap forward
miuni-daemon --slots zh,ja,en --shift-tap swallow
```

### 3.4.2 三种可自定义输入模式

`[profiles]` 定义三个输入模式，`profiles.bindings` 默认 `ctrl+space=cycle` 在
模式 1/2/3 之间循环切换。每种模式由 `kind` 和 `languages` 组成：

```toml
[profiles]
bindings = ["ctrl+space=cycle"]

[profiles.1]
kind = "1+1+1"          # 三单语言槽位
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[profiles.2]
kind = "2+1"            # 中英混合，Shift 切换对/单
languages = ["zh:1.0", "en:1.2", "ja:0.8"]

[profiles.3]
kind = "mixed"          # 最多三语言同段加权混合
languages = ["zh:1.0", "ja:0.8", "en:1.2"]
```

- `kind = "1+1"`：恰好 2 种不同语言在同一段 preedit 内混合。
- `kind = "1+1+1"`：3 个独立单语言槽位，`slots.bindings`（默认 Shift 单击）轮换，允许重复语言。
- `kind = "2+1"`：前两种语言组成二元混合对，第三种为单独语言；`slots.bindings` 在
  混合对与单独语言之间切换（逻辑槽位 `0` 为混合对，`1` 为单独语言）。
- `kind = "mixed"`：最多 3 种不同的加权语言在同一段 preedit 内混合。
- 切换模式或内部槽位时先把候选框当前选中的候选（默认 1 号）提交，再切换并清空组字缓冲。
- 1+1 与 mixed 模式没有内部槽位，忽略 `slots.bindings`。

## 3.5 CJK 统一表意文字标准

所有东亚文字模块（中文、日文汉字、韩文汉字、越南喃字、方块壮字等）只按
Unicode 18.0 的 **CJK 统一表意文字**区段判定字符，不使用 GB2312、Big5、
JIS 等国家子集：

- 基本区 `U+4E00–9FFF`。
- 扩展 A `3400–4DBF`、B `20000–2A6DF`、C `2A700–2B73F`、D `2B740–2B81F`、
  E `2B820–2CEAF`、F `2CEB0–2EBEF`、I `2EBF0–2EE5F`、G `30000–3134F`、
  H `31350–323AF`、J `323B0–3347F`。
- 兼容表意文字 `F900–FAFF`、`2F800–2FA1F` 不纳入：它们是统一字的呈现变体。

实现集中在 `miuni-cjk`，词库导入器逐字校验，非统一表意文字直接丢弃。统一
范围表让新增语言只增加词库和方案，不改字符判定，也不会因 Unicode 新增扩展区
而重写模块。

## 3.6 配置项

所有用户可设置项集中在 `miuni-config`，它是运行时代码、配置文件和设置界面的共同来源：

- `Config`：带默认值的类型化配置。
- `OPTION_SPECS`：每个选项的路径、类型、范围、默认值、说明、状态、是否需重启。
- `schema_json()`：给前端生成表单。
- `schema_markdown()`：生成 `docs/config.md`。
- `validate()`：范围与枚举校验，未知语言只警告。
- `Config::load_file()` / `apply_toml()`：读取 TOML 配置文件；未知键、未知
  section、类型错误和未知枚举值直接报错，数值范围只警告。
- `Config::default_config_path()`：`$MIUNI_CONFIG` → `$XDG_CONFIG_HOME/miuni/config.toml`
  → `~/.config/miuni/config.toml`。

约定：

- 选项用点分路径寻址，例如 `slots.shift_tap`。
- 优先级：内置默认值 < 配置文件 < 命令行；`--no-config` 跳过文件。
- `status = active` 表示运行时已读取；`reserved` 表示已预留、尚未接线，前端可先展示。
- 新增可配置项时，同时改 `Config` 字段、默认值、校验和 `OPTION_SPECS`，测试会检查覆盖与唯一性。

## 3.7 混合拼装与热重载

`profiles.*.kind` 有四种形态，三个模式各自独立配置并共享同一个按需加载的模块集合：

- `1+1`：两种语言在同一段 preedit 内竞争；成员作为 `LanguageSlot` 交给
  `Assembly::try_new`，权重沿解码代价生效。
- `1+1+1`：独立单语言槽位，内部 `slots.bindings` 切换，只有 active 槽位参与解码。
- `2+1`：前两种语言混合成一个二元拼装，第三种语言为单独状态，由 `slots.bindings` 切换。
- `mixed`：最多 3 种不同语言在同一段 preedit 内竞争，权重由 language-run prior 和
  switch penalty 生效。

`profiles.bindings` 切换模式；1+1 与 mixed 模式没有内部槽位，忽略 `slots.bindings`。

热重载采用**按键/激活时检查 mtime**，而不是单独的 inotify 线程：

- 监听配置文件、拼音词典、五笔码表、日文词典和候选字体。
- 任一文件变化时，提交当前候选、重建模块与协调器、重新应用命令行覆盖。
- 配置解析失败时保留旧配置并打印错误，不会让输入法退出。
- 启动时配置文件不存在也可以，之后创建会被加载。
- `reload.enabled = false` 或 `--no-reload` 关闭。

这样不引入事件循环线程，也不需要把 inotify fd 接进 Wayland 的 poll 集合；代价是
变化最多延迟到下一次按键或焦点激活。

## 3.8 U / V 临时模式

两者都是**临时输入模式**，不改变当前 assembly，只接管下一次组字：

- **U 模式**：Unicode 码位输入。输入 1–6 位十六进制码位，候选是该码位对应的字符；
  `modes.u.cjk_only = true` 时只接受 CJK 统一表意文字，否则接受任意 Unicode 标量。
  支持 `u+4e00` 的写法。
- **V 模式**：数字/日期/时间/符号转换。整数同时给出小写和大写中文数字，小数按
  逐位读法，`YYYY-MM-DD` 转中文日期，`HH:MM[:SS]` 转中文时间；单个数字 1–9
  显示符号组（标点、序号、数学、货币、箭头、希腊字母、西里尔字母、带调拉丁、
  制表符）。

触发键：

- `modes.u.trigger` / `modes.v.trigger`，默认 `enter+u` / `enter+v`（按住 Enter 再按 U/V）。
- 支持组合键、双键 leader 组合（如 `enter+u`）和单独按键；单独按键只在组字缓冲为空时生效，避免打断拼音。
- 触发键必须能解析成 chord，`shift-tap` 这类修饰键单击不能用于模式。
- U/V 不能使用同一个触发键。
- 模式触发优先于普通按键和槽位绑定；进入模式时先提交当前候选。
- 模式的 preedit 显示 `U+xxxx` 或 `V<buffer>`，候选窗口与普通候选共用。

模式状态由 daemon 持有，纯转换函数在 `apps/miuni-daemon/src/modes.rs`，不依赖
Wayland，便于单测。新增模式只需加一个 `InputMode` 变体、候选函数和配置项。

## 3.9 个人词库与候选菜单

个人词库是**多个命名词库**，每个词库一个目录：

```text
~/.local/share/miuni/dicts/工作/
  meta.toml   # name, language, priority, enabled
  dict.tsv    # code<TAB>surface<TAB>weight
```

- 根目录：`user_dict.dir`，留空为 `$XDG_DATA_HOME/miuni/dicts`。
- 语言：`zh`、`ja`（或 `any`）；加载时按 priority 合并。
- 合并时个人词条统一加 `USER_WEIGHT_BOOST`，因此优先于系统词库；同码同词以后
  加载的词库覆盖先加载的。
- CLI：`miuni-dict user create/import/add/list/delete/rename/remove`。
- 热重载监听根目录、每个 `dict.tsv` 和 `meta.toml`。

候选窗口与按键：

- 候选按 `candidates.page_size` 分页显示（默认 5 条/页），编号从当前页 1 开始。
- `↑` / `↓` 在当前页内移动选中项，`←` / `→` 翻到上一页/下一页并选中首页候选；
  组字时这些方向键被输入法消费，不移动应用光标。
- 长按 `Backspace` 根据 grab 的 `repeat_info` 连续删除；组字清空后剩余重复按键继续透传
  到应用，实现连续退格。

候选菜单：

- 右键候选词打开两行菜单：删除、置顶；左键候选词直接提交。
- 指针事件通过 `wl_seat.get_pointer` 接收，行号由 popup 内边距和行高计算。
- 候选窗上的上下滚轮（`wl_pointer.axis` 垂直轴）逐项移动高亮；水平轴忽略，
  不会改变候选。高分辨率滚轮按 `POINTER_AXIS_STEP` 累积后再步进。
- HiDPI：监听每个 `wl_output` 的 `scale` 和 `wl_surface.preferred_buffer_scale`，
  用整数倍缓冲渲染并 `set_buffer_scale`；1.25/1.5 等分数缩放由合成器降采样，
  字号和行高保持逻辑像素不变，避免 1x 缓冲放大导致的模糊。
- Wayland 不允许客户端全局抓取指针，因此滚轮只在指针位于候选窗上时由输入法
  消费；指针离开候选窗后，滚动仍属于应用。
- 如果合成器不把指针事件送给 `input_popup` surface，可用 `Menu` 或 `Shift+F10`
  打开同一菜单。
- 删除：从所有个人词库移除该 surface。
- 置顶：把当前原始编码和候选 surface 写入 `user_dict.default`，权重
  `USER_TOP_WEIGHT`。
- **系统词库保护**：`collect_system_surfaces()` 汇总随应用安装的拼音词库（MIT + 万象）、
  安装或配置的水杉/自定义五笔码表、安装或配置的 Mozc 词库和英文词表；只要 surface 在其中，删除和置顶都
  拒绝执行，只打印提示。这样系统词条不会被个人词库“删掉”或强行置顶。
- 操作后重建协调器并重新分析当前缓冲区，删除的候选立即消失，置顶的候选立即
  升到首位。

## 4. 总体架构

```text
                  niri / Wayland
                          |
             input-method v2 + virtual-keyboard
                          |
              Session / Composition Coordinator
              - 原始输入缓冲区
              - 按键仲裁
              - 格构建
              - 多语言联合解码
              - 权重、上下文与切换代价
              - 用户历史/词典
                          |
                    ImeModule trait
        +-----------------+-----------------+
        |                 |                 |
   中文模块           日文模块           英文模块
 自然码双拼/五笔       romaji             latin
        |                 |                 |
        +-----------+-----+-----------------+
                    |
            Dictionary / Rule Store
          编译后的本地词典、规则、用户词典
```

候选窗口作为独立 UI 模块：使用 niri 的 input-method popup，不参与输入法逻辑。
候选按语言选择字体：中文默认使用随应用安装的 MiSans，日文默认使用 Noto Sans CJK JP，MiSans/Noto
缺字时逐字回退到落尘无衬（Lorchin Sans）P0/P2；字体文件安装在 `/usr/share/fonts/miuni/`，
由 `miuni-data` 在运行时定位，不编译进二进制；避免同一个
Unicode 码位在中日字形标准下混淆。

## 5. 模块接口方向

```rust
pub trait ImeModule {
    fn descriptor(&self) -> ModuleDescriptor;

    /// 分析从 start 开始的输入片段，返回零个或多个格边。
    fn analyze(
        &self,
        input: &str,
        start: BytePos,
        ctx: &ModuleContext,
    ) -> Vec<LatticeEdge>;
}

pub struct LatticeEdge {
    pub start: BytePos,
    pub end: BytePos,
    pub module: ModuleId,
    pub language: LanguageId,
    pub surface: String,
    pub cost: f32, // 负对数概率，越小越优
    pub completion: Completion,
    pub reading: Option<String>,
    pub annotations: Vec<Annotation>,
}

pub enum Completion {
    Complete,
    Partial,
    LiteralFallback,
}
```

协调器负责：

- 接收按键并维护原始缓冲区。
- 为每个位置调用各模块的 `analyze`。
- 构建 DAG/格。
- 运行 top-K 解码。
- 将完整路径转换为 preedit 和候选。
- 提交、取消、退格和切换语言权重。

第一版采用编译期模块注册，不做动态 Rust 插件。Rust 的动态库 ABI 不稳定，不值得在早期引入；后续如需第三方模块，再评估稳定 C ABI 或 WASM。

## 6. 同一段内混合分词

### 6.1 输入模型

原始缓冲区是一段 ASCII 按键序列，例如：

```text
woyongrust
```

每个模块可以从不同位置开始产生不同长度的边：

```text
中文：woyong -> 我用
英文：rust  -> Rust
日文：...    -> ...
```

最终路径必须覆盖整个输入缓冲区，但每一段可以来自不同模块。

### 6.2 格构建

设缓冲区长度为 N：

- 节点：`0..=N`。
- 边：模块产生的 `(start, end, surface, cost, language)`。
- 英文额外提供逐字 literal fallback，保证未知字符串始终可输入。
- 中文双拼主要产生偶数长度音节边界。
- 五笔产生 1–4 码及词典匹配边。
- 日文 romaji 根据音节边界产生变长边，并处理 `n`、促音、长音等。

### 6.3 top-K 解码

使用动态规划保留每个位置、每个末语言状态的前 K 条路径：

```text
path_cost =
  Σ edge.cost
  + Σ language_run ( -lambda * log(weight_language) )
  + switch_penalty * language_switch_count
  + context_bias
  + partial_penalty * incomplete_edge_count
```

说明：

- `edge.cost` 是模块内部的负对数概率。
- 语言权重作为“连续语言段”的先验，每段只加一次，避免长词因 token 多而获得额外偏置。
- `weight = 0` 表示该语言不参与自动竞争，但英文 literal fallback 仍可用。
- `weight = 1` 为中性。
- `switch_penalty` 防止轻微分数波动造成语言频繁跳变；过大则会阻止真实混输。
- `partial_penalty` 区分“已可提交的完整转换”和“仍在组字的半成品”。

最终候选是若干完整路径，每条路径包含：

- 提交文本。
- 每个 token 的起止位置、来源语言、读音和注解。
- 路径总分。
- 是否包含未完成的尾段。

### 6.4 候选展示

候选窗口显示融合后的完整字符串，并用颜色或小标签区分语言段。例如：

```text
1. 我用Rust     [中][英]
2. 我用rust     [中][英]
3. ...
```

第一版允许选择整条路径。后续再增加逐 token 锁定、单独改写和语言标签切换。

### 6.5 边界信号

以下信息用于降低歧义：

- 大写字母：提高英文边概率，可作为软边界。
- 空格、标点：常见的段边界。
- 光标前后的 surrounding text。
- 当前主导语言的小幅稳定性奖励。
- 应用内容用途：URL、邮箱、代码场景提高英文权重。

不要求用户手动指定语言，但保留临时英文输入、语言锁定和强制模块选择等逃生口。

### 6.6 为什么不能只加权候选列表

三个模块各自生成候选再取最高分，无法表达“我用 + Rust”这种跨模块路径。联合格解码可以把中文前缀和英文后缀组合成一条完整解，这是同段混合分词的核心。

## 7. 初始模块范围

### 7.1 中文自然码双拼

- 首版实现自然码（已实现，`miuni-pinyin`）；全拼与双拼共用一个完整拼音词库。
- 双拼方案是独立接口 `DoublePinyinScheme`，新增小鹤/微软/搜狗只加实现和注册项。
- 无声调输入优先。
- 支持零声母、韵母映射、音节边界；基础简拼待做。
- 模糊音、辅助码、整句模型后续增加。
- 双拼规则独立于词典，使用数据表描述。
- 默认不捆绑 GPL 规则文件；使用独立实现或经审计的宽松许可数据，并保留来源说明。

### 7.2 中文五笔（98 版）

- 实现 98 版五笔引擎（已实现，`miuni-wubi`）。
- 支持单字全码、前缀匹配、候选选择。
- 词组编码按五笔词组规则生成或导入（引擎支持词条，词组码表待做）。
- 五笔 86、98 等作为独立版本文案和数据，不改变核心模块接口；`WubiVersion`
  只描述最大码长等版本属性，码表是纯数据。
- 默认使用随应用安装的水杉输入法 98 五笔词库（`data/wubi-shuishan.tsv` 安装到
  `/usr/share/miuni/dicts/`，来自 `metasequoiaime/msime-dictionary`，按 GPL-3.0 与上游通知分发）；
  `zh.wubi.table` 非空时替换为自有许可码表。
- 字根拆分规则可用于扩展，但第一版不必先实现完整拆分引擎。

### 7.3 日文 romaji

- 默认平文式 romaji（已实现，`miuni-romaji`），可配置训令式/日本式。
- 输入表是三种标准的超集，切换标准不改变已记住的拼写。
- 处理 `n`、促音、长音、小写假名和常见扩展音节。
- 小写输出平假名；Shift 或 Caps Lock 输出全角片假名。
- romaji 先转换为假名读音，再执行假名/汉字候选转换；汉字转换待词典阶段。
- “不支持假名”理解为不支持直接假名键盘布局；输出仍然包含假名和汉字。
- 默认词典候选来源为 Mozc OSS 数据；保留其 BSD 与 IPAdic 等通知。

### 7.4 英文

- 美式键盘直接输入。
- 前缀补全、基础拼写纠正和用户词频。
- 不先引入大型语言模型。
- URL、邮箱、代码等场景提高英文优先级，并关闭标点自动转换。
- 默认词表可考虑 Unlicense 词表配合 MIT 频率数据，具体来源在导入时锁定。

## 8. 词典、规则与导入器

### 8.1 不复用现有输入法运行时

可以使用现有项目的词典和规则数据，但需要离线转换：

- Rime 词典/方案数据 -> Miuni 编译词典与规则表。
- Mozc TSV -> 日文读音与候选词典。
- SKK 词典 -> 日文候选词典。
- 英文词表/频率表 -> 英文补全词典。
- JSON/TOML 双拼键位表 -> 编译后的音节映射规则。

不在运行时依赖 librime、libskk、Mozc、Fcitx 或 IBus。

### 8.2 通用导入器

提供独立 CLI，不绑定某一种词库：

```text
miuni-dict import --input source.tsv --format generic-tsv --output zh.miudict
miuni-dict import --input rime.dict.yaml --format rime-dict --output zh.miudict
miuni-dict import --input dictionary00.txt --format mozc-tsv --output ja.miudict
miuni-dict import --input words.txt --format word-list --output en.miudict
```

当前已落地（`apps/miuni-dict`）：

- `miuni-dict import -l zh -i *.dict.yaml -o ...`：Rime，`-l zh` 的默认格式。
- `miuni-dict import -l ja -i dictionary*.txt -o ...`：Mozc，`-l ja` 的默认格式。
- `miuni-dict import --format generic-tsv ...`：通用 TSV。
- 输入可以是文件或目录；目录按文件名排序合并。
- 导入时按 `--filter chinese|japanese|none` 过滤；默认按语言选择。
- 输出统一为 `code<TAB>surface<TAB>weight`，可被 daemon 热加载。

Rime/Mozc 解析器已经实现；Rime 支持 `columns` 重排、多音节拼音去空格和声调符号，
Mozc 使用 `1_000_000 - cost` 转为权重。其余格式（SKK、Unihan 等）后续按同一
`ImportFormat` 接口添加。

导入器负责：

- 格式识别与严格校验。
- 编码、读音、候选、频率/cost 字段映射。
- 去重、排序、前缀索引。
- 许可证清单检查。
- 生成来源锁文件和 `NOTICE`。
- 拒绝没有明确许可来源的默认捆绑。

### 8.3 自定义编译格式

建议格式：

```text
code -> [Entry { surface, cost, frequency, pos, annotation }]
```

当前运行时直接读取 TSV 并建立 `BTreeMap` 索引（`miuni-dict`），73k 行启动
约几十毫秒，暂不引入二进制格式；需要时再加编译格式和 `mmap`。

运行时：

- 编译后的二进制词典，按编码排序。
- 支持前缀查询和 top-K。
- 可使用 `mmap` 降低加载时间。
- 用户词典使用独立追加日志，定期合并。

### 8.4 默认数据源方向

| 模块 | 候选来源 | 许可方向 |
| --- | --- | --- |
| 自然码双拼 / 全拼 | `mozillazg/pinyin-data` + `phrase-pinyin-data` + jieba 词频 | MIT |
| 全拼（词语） | 万象拼音核心词库（`amzxyz/rime-wanxiang-data` 七份词表合并） | CC BY 4.0，署名 amzxyz，单独文件、保留许可与改动说明 |
| 五笔 98 | 水杉输入法词库（`metasequoiaime/msime-dictionary` 98 五笔主表、Fcitx 补充与词组表） | GPL-3.0 及上游通知，保留原始源文件与许可证 |
| 五笔 86 | KyleBing/rime-wubi86-jidian | 当前上游为 MIT，需固定提交 |
| 日文 | Mozc OSS dictionary（全量随包安装） | BSD-3-Clause，保留 IPAdic 等通知 |
| 英文 | Unlicense 词表 + MIT 频率数据 | Unlicense / MIT |

每个数据源必须单独记录上游仓库、提交、文件哈希、许可证全文和修改说明。不能把不同许可证的词典混在一个文件后只标项目总许可证。

## 9. Wayland 适配

### 9.1 niri / v2 路径

- 绑定 `zwp_input_method_manager_v2`。
- 获取 `zwp_input_method_v2` 与 keyboard grab。
- 接收 activate/deactivate、surrounding text、content type、serial 等状态。
- 通过 `commit_string`、`set_preedit_string`、`delete_surrounding_text` 输出。
- 使用 `zwp_virtual_keyboard_v1` 转发未消费的原始按键。
- 使用 `zwp_input_popup_surface_v2` 显示候选。

### 9.2 能力探测

启动时检测可用协议，并明确报告：

- 是否支持输入法接入。
- 是否支持 keyboard grab。
- 是否支持原始按键转发。
- 是否支持候选 popup。
- 是否支持 surrounding text。

不支持时给出明确错误，不静默退化成不可用状态。

### 9.3 后续协议

KWin 等合成器需要 `input-method-unstable-v1` 适配，但不在第一版关键路径。GNOME/Mutter 通常通过 IBus D-Bus 集成，不暴露通用 Wayland 输入法接口；在坚持“不依赖 IBus”的前提下，不把 GNOME 列为无条件支持目标。

### 9.4 XWayland / XIM 适配

XWayland 应用通过内置的 XIM 协议服务（`crates/miuni-xim`）接入，不引入 IBus/Fcitx/Rime 运行时，也不链接 libX11/libxcb（仅使用纯 Rust 的 `x11rb` 连接）：

- 仅当环境存在 `DISPLAY` 时懒连接 X11 并注册 `@server=<name>` selection；纯 Wayland 会话不创建 X11 连接、线程或定时器，Wayland 输入路径零额外开销。
- X11 socket 与 Wayland socket 一起放进守护进程现有 `poll()`；XIM 候选窗为按需创建的 override-redirect 窗口，复用 Material 3 主题、候选中/日字体与分数缩放（读取 `Xft.dpi`，缺省回退 Wayland 输出缩放），支持鼠标点选、右键菜单与滚轮。
- 处理 XIM 的 Connect/Open/QueryExtension/EncodingNegotiation（COMPOUND_TEXT 或 UTF8_STRING）/CreateIc/SetIcFocus/ForwardEvent/Preedit/Commit 等请求；input style 支持 Preedit Position/Callbacks/Nothing/None 与 Status Nothing/None。提交与转发事件带同步帧控制，保证快速连打时的提交顺序；只有当前聚焦（`SetIcFocus`）的 IC 才进入组字流程，未聚焦 IC 转发的 `ForwardEvent` 原样回传（同步请求回 `SyncReply`），不会触发 preedit 或候选窗。
- XIM 客户端通过 `XMODIFIERS=@im=miuni` 选择服务器，只给需要 XIM 的 XWayland 应用逐应用设置，不通过 `environment.d` 或 niri `environment` 全局导出：Wine/Proton 等 X11 游戏会继承 `XMODIFIERS` 并为整个游戏窗口聚焦一个 IC，导致非输入框的按键也被输入法拦截并弹出候选。XWayland 下的 GTK3/CEF 应用还需要逐应用设置 `GTK_IM_MODULE=xim`，不能全局设置，否则原生 GTK3 Wayland 应用会失去 `text-input-v3`。Steam 启动的 Wine/Proton 游戏可在 Steam 启动选项中用 `XMODIFIERS=@im=none %command%` 清除继承的 XIM 设置。
- XIM 聚焦 IC 默认是透传态：所有按键原样回传，不组字、不弹候选；`Super+Space` 经延迟判定开关当前聚焦 IC 的组字，并完全吞掉该和弦（含自动重复与释放）。当客户端通过 `SetIcValues` 上报 spot/area，或输入样式为 `PREEDIT_POSITION`/`PREEDIT_AREA` 时自动进入组字态；失焦、reset、切换聚焦 IC 时恢复透传。这样 Wine/Proton/SDL 等整个顶层窗口只有一个 IC 的 XWayland 游戏不再于非输入框唤起输入法，同时支持 GTK/CEF 等会上报光标锚点的输入框自动启用；不上报锚点的 Wine/Proton 输入框可用 `Super+Space` 手动启用。原生 Wayland 路径不受影响。
- 可选的 Steam 启动选项管理（`--steam-auto-config` / `MIUNI_STEAM_AUTO_CONFIG=1`，默认关闭）启动轻量后台线程：扫描各 Steam 库（含 `libraryfolders.vdf` 和 `userdata/*/config/localconfig.vdf`），为已安装及新装游戏幂等地追加 `XMODIFIERS=@im=none %command%`，保留其他启动参数，不覆盖已有的其他 `XMODIFIERS=` 设置，并跳过 Proton/Steam Runtime 等工具；状态文件记录每个库/账户已处理的 AppID，手动删除不写回，卸载再安装重新配置，Steam 运行时不修改，`--no-steam-auto-config` / `MIUNI_NO_STEAM_AUTO_CONFIG=1` 强制关闭。由于 XIM 默认透传已解决非输入框误唤起，默认无需启用；启用会完全禁用对应游戏的 XIM，游戏内聊天框也不能用 Miuni。
- 键位翻译复用 niri keyboard grab 下发的 XKB keymap（尚无 grab 时回退默认 RMLVO），并在 XIM 路径自行跟踪修饰键（Shift/Ctrl/Alt/Super），以兼容 XTest 等不更新事件 state 的转发源；回传给客户端的 XKeyEvent.state 也使用归一化后的掩码。
- X11 连接断开后指数退避重连（2s 起，最长 30s）；同名 XIM 服务器已被占用时不抢占；`--no-xwayland` / `MIUNI_NO_XWAYLAND=1` 可禁用，`--xim-name` / `MIUNI_XIM_NAME` 可修改服务器名。

## 10. 按键仲裁

建议优先级：

1. 协议与安全相关处理：失焦、reset、密码字段。
2. 明确的输入法控制键：切换模式、Esc、Enter、Space、候选数字键。
3. 原始字符进入缓冲区，触发格重建。
4. Ctrl/Alt/Super 组合键透传。
5. 英文 literal fallback 或原始字符透传。

标点由当前获胜路径的模块标点配置决定，例如中文 `，。`、日文 `、。`、英文 `,.`。标点同时也可以作为组字边界。

## 11. 建议 workspace

```text
miuni/
  apps/
    miuni-daemon/
    miuni-cli/
    miuni-dict/
  crates/
    miuni-core/
    miuni-lattice/
    miuni-module/
    miuni-cjk/
    miuni-dict/
    miuni-english/
    miuni-pinyin/
    miuni-wubi/
    miuni-romaji/
    miuni-variant/
    miuni-engine/
    miuni-langid/
    miuni-config/
    miuni-wayland/
    miuni-ui/
    miuni-xim/
  modules/
    zh-double-pinyin/   -> crates/miuni-pinyin
    zh-wubi/            -> crates/miuni-wubi
    ja-romaji/          -> crates/miuni-romaji
    en-latin/           -> crates/miuni-english
  data/
    schemas/
    dictionaries/
    licenses/
  docs/
```

可考虑的基础 crate：

- `wayland-client`、`wayland-scanner`：直接协议接入。
- `calloop`：事件循环。
- `xkbcommon`：keymap/keysym。
- 词典索引：先简单排序索引，确有性能需求后再引入 double-array trie。
- UI：原始 Wayland + `wl_shm`。M1 使用内置 5×7 ASCII 位图字体，避免 GTK/Qt 和额外渲染依赖；CJK 后再引入字体栅格化。

## 12. 分阶段实施

### M0：niri 协议探针

- 枚举 Wayland globals。
- 检测 input-method、virtual-keyboard、popup 能力。
- 在 niri 中完成 activate -> preedit -> commit -> deactivate 闭环。
- 验证按键透传不会循环回输入法。

### M1：格核心与英文 standalone（已实现）

- Module trait、格构建、top-K 解码、组字协调器。
- 英文 standalone：字母组字、前缀补全、Space/Tab/Enter/Esc/Backspace。
- 原始按键透传、敏感字段保护、preedit/commit。
- niri 原生 input-method popup + 内置 ASCII 位图字体。
- 嵌套 niri 已验证 activate、keyboard grab、XKB keymap 和 popup 协议路径。
- 配置系统与用户词典留到后续阶段。

### M2：日文与同段混合（已实现）

- 日文 romaji 状态机与假名转换（已实现，三种标准兼容，片假名模式已实现）。
- Mozc 词典与假名 → 汉字候选（已实现，全量词库随包安装为 `ja-mozc.tsv`；`ja.dictionary` 可替换）。
- 英文 + 日文同段混合分词（格解码已支持）。

### M3：自然码双拼（已实现）

- 自然码规则表（已实现）。
- 拼音词典（已实现，随包安装 MIT 基础词库 72,994 行 + 万象拼音核心词库约 173 万行；`miuni-dict -l zh` 可追加）。
- 中文 standalone（已实现）。
- 中文 + 英文同段混合（已实现并测试）。

### M4：五笔 98（引擎已实现）

- 98 版码表与词组规则（已实现：默认使用随包安装的水杉输入法 98 五笔词库，可用
  `zh.wubi.table` 替换）。
- 五笔 standalone（引擎已接入，默认开箱即用）。
- 中文双拼 + 五笔 + 英文混合（格解码已支持，待补黄金用例）。

### M5：三语言加权拼装（已实现）

- 中/日/英同一段混合（`profiles.N.kind = "mixed"`）与三模式 `Ctrl+Space` 切换。
- 语言权重、上下文修正、语言切换代价。
- 2–3 语言拼装与热重载（mtime 检查，按键/激活时应用）。

### M6：体验完善

- U/V 临时模式（已实现：Unicode、数字/日期/时间/符号）。
- 个人词库与候选右键菜单（已实现：多命名词库、删除、置顶、系统词保护）。
- 候选 popup 的 Material 3 配色、圆角与选中 pill（已实现：`popup.theme` 自动跟随深浅色）。
- 语言标签美化。
- 用户词频学习。
- 逐 token 锁定/改写。
- 更多双拼/五笔版本。
- KWin v1 适配。

## 13. 测试策略

- 模块单测：自然码、五笔、romaji、英文的边界用例。
- 格解码单测：所有路径必须完整覆盖输入，top-K 顺序稳定。
- 黄金用例：`woyongrust -> 我用Rust` 等中英混合路径。
- 属性测试：随机按键序列不 panic，UTF-8 边界正确。
- 模糊测试：超长输入、连续退格、焦点快速切换、空 surrounding text。
- niri 集成测试：嵌套 niri + 原生 text-input-v3 客户端。
- 协议测试：preedit、commit、delete、透传、popup 生命周期。
- 性能基准：键到 preedit 延迟、词典加载时间、内存占用。

## 14. 参考

- niri IME support: https://github.com/YaLTeR/niri/issues/22
- niri IME protocols: https://github.com/YaLTeR/niri/pull/29
- niri virtual keyboard 改进: https://github.com/niri-wm/niri/pull/4548
- wlroots input-method v2 API: https://wlroots.pages.freedesktop.org/wlroots/wlr/types/wlr_input_method_v2.h.html
- Wayland input-method v1: https://wayland.app/protocols/input-method-unstable-v1
- Mozc OSS dictionary: https://github.com/google/mozc/tree/master/src/data/dictionary_oss
- 五笔 86 极点码表: https://github.com/KyleBing/rime-wubi86-jidian
- 万象拼音数据: https://github.com/amzxyz/rime-wanxiang-data
- 水杉输入法词库: https://github.com/metasequoiaime/msime-dictionary
- 类似多语言方案的行为参考（不作为运行时依赖）: https://github.com/snomiao/rime-snomiao
