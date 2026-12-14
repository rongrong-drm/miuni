# Miuni

> **初期测试版，几乎不可用。** 本项目重在展示“模块化混合输入”的理念：中文、日文、
> 英文模块与词典在同一段 preedit 内竞争和联合分词。当前绝大多数使用流程仍很粗糙，
> **不建议作为日常输入法**。目标环境仅为 Wayland + niri；ARM64 构建未经真机测试。

一个不依赖 IBus、Fcitx、Rime 运行时的 Rust Wayland 输入法项目。

当前阶段：**英文、中文全拼/自然码双拼、五笔 98 引擎、日文罗马字与 Mozc 词典转换、中文简繁转换、日文旧字体、中/日分字体候选、三语言加权混合、配置/词典热重载、U/V 临时模式、多个人词库与候选菜单均已接入**。中文内置 MIT 基础词库与万象拼音词库，五笔默认使用内置水杉输入法 98 五笔词库，日文内置全量 Mozc 词典，都随应用一起分发。

## 已确定方向

- 目标合成器：niri。
- Wayland 输入法协议：`input-method-unstable-v2`。
- 美式键盘。
- 初始语言：中文、日文、英文。
- 中文：自然码双拼、五笔 86。
- 日文：romaji，不支持假名键盘布局。
- 混合方式：同一段 preedit 内联合分词。
- 词典：宽松许可优先，逐项记录上游、提交与许可证；中文默认万象拼音（CC BY 4.0），
  五笔默认水杉输入法 98 五笔词库（GPL-3.0 及上游通知），日文默认 Mozc，同时提供通用导入器。

完整架构见 [`docs/design.md`](docs/design.md)。

## 构建与测试

```sh
cargo test --workspace
cargo check --workspace
```

## 设置前端

GTK4 + libadwaita 的图形化配置/词库前端，只支持 Wayland，针对 niri 平铺布局做了
响应式适配：

```sh
cargo run -p miuni-settings
```

- 页面：概览、语言、中文、日文、输入模式、候选与配色、个人词库、高级。
- 配置保存写回 `miuni/config.toml`，守护进程在下一次按键时热重载。
- 方案见 [`docs/settings-frontend.md`](docs/settings-frontend.md)；
  实测、截图与自查表见
  [`docs/settings-frontend-verification.md`](docs/settings-frontend-verification.md)。
- 改 `.blp` 后运行 `tools/regenerate-settings-ui.sh` 同步
  `resources/ui-prebuilt`（没有 blueprint-compiler 的机器会用这份回退）。

## 运行 standalone

```sh
cargo run -p miuni-daemon
```

默认槽位是 `zh,ja,en`，Shift 单击轮换。中文默认全拼，日文默认平文式罗马字。

调试选项：

```sh
# 打印按键、keysym、候选 popup 和提交信息
cargo run -p miuni-daemon -- --verbose

# 激活时按当前槽位注入示例组字（zh=nihao, ja=kani, en=hel）
cargo run -p miuni-daemon -- --demo
```

然后焦点移到任意支持 `text-input-v3` 的输入框：

- 字母：组字并显示候选。
- `Space`：提交当前候选；未知输入提交原文。
- `Tab`：轮换候选。
- `1`–`9`：选择对应候选并提交。
- `Enter`：提交原始输入。
- `Esc`：取消当前组字。
- `Backspace`：删除原始字符；缓冲区为空时透传。
- `Ctrl` / `Alt` / `Super` 组合键：透传。
- 密码/敏感字段：禁用组字、候选和学习，仅透传按键。

> **只保留一个输入法。** 系统若还自动启动了 fcitx5/ibus，niri 会让 Miuni 收到
> `input method unavailable` 后退出，看起来就是“完全无法输入”。启动前先停止它们，
> 例如 `pkill -x fcitx5`。Miuni 不在代码里硬编码 108 键美式键盘，而是读取 niri
> 下发的 XKB keymap；启动后日志会打印 `keymap ready: layouts [English (US)]`，
> 可用来确认当前布局。

候选窗口使用 niri 原生 input-method popup，不依赖 GTK/Qt。候选按语言选择字体：中文使用**内置 MiSans Medium**（`candidates.font`），日文使用**内置 Noto Sans CJK JP**（`candidates.japanese_font`），这样同一个 Unicode 字在中日字形标准不同时不会混淆。MiSans 或 Noto 缺少的汉字会逐字回退到**内置落尘无衬（Lorchin Sans）P0/P2**，不再显示为空白。这些字体文件随守护进程编译进二进制，启动时不再查找系统字体；仍可用 `--font PATH` / `--ja-font PATH` 或配置项覆盖。若内置字体解析失败，才退回 ASCII 位图字体。

## 1+1+1 模式

三个独立单语言槽位，按键切换，不混排：

```sh
# 默认：Shift 单击轮换 zh -> ja -> en
cargo run -p miuni-daemon -- --slots zh,ja,en

# Shift 在 a/b 之间切换，Ctrl+Space 在 a/c 之间切换
cargo run -p miuni-daemon -- --slots zh,ja,en \
  --slot-binding shift-tap=toggle:0,1 \
  --slot-binding ctrl+space=toggle:0,2

# 跳到指定槽位
cargo run -p miuni-daemon -- --slots zh,ja,en --slot-binding alt+1=activate:1
```

- 触发：`shift-tap`、`ctrl+space`、`alt+1` 等；修饰键需完全匹配。
- 动作：`cycle`、`toggle:0,2`、`activate:1`。
- 槽位语言可自定义，允许重复。
- 切换槽位时先提交候选框当前选中的候选（默认 1 号），再切换；没有候选则提交原始输入。
- 切换后清空组字缓冲。

Shift 单击的两种处理方式（高级设置）：

```sh
# 默认：立即转发 Shift，零延迟；应用可能看到一次空按
miuni-daemon --slots zh,ja,en --shift-tap forward

# 完全吞掉单击；代价是 Shift 组合键有延迟
miuni-daemon --slots zh,ja,en --shift-tap swallow
```

## 中文

```sh
# 全拼（默认）
cargo run -p miuni-daemon -- --zh-scheme pinyin

# 自然码双拼
cargo run -p miuni-daemon -- --zh-scheme pinyin --double-pinyin
cargo run -p miuni-daemon -- --zh-scheme pinyin --shuangpin ziranma

# 五笔 98（默认使用内置水杉 98 五笔词库）
cargo run -p miuni-daemon -- --zh-scheme wubi

# 拼音和五笔同时参与同一段组字
cargo run -p miuni-daemon -- --zh-scheme pinyin+wubi

# 使用自定义五笔码表替换内置词库
cargo run -p miuni-daemon -- --zh-scheme wubi \
  --wubi-table data/local/my-wubi.tsv

# 候选输出繁体中文
cargo run -p miuni-daemon -- --traditional
```

- 全拼词库内置 MIT 基础词库 72,994 行（单字读音 + 20,000 条高频词），并合并
  万象拼音核心词库 173 万行；覆盖 Unicode 18.0 全部 CJK 统一表意文字区段。
- `--traditional`（配置 `zh.traditional = true`）把中文候选转换成繁体中文。
  内置词库中的词语按整词转换（`头发` → `頭髮`、`干净` → `乾淨`），词库外的
  单字和词语回退到逐字表；转换表来自 OpenCC，随项目内置，运行时不依赖 OpenCC。
- 中文默认使用内置 **万象拼音** 核心词库（CC BY 4.0，署名 amzxyz，来源与转换
  方式见 [`data/README.md`](data/README.md)）。需要更新或追加时，用
  `miuni-dict import -l zh` 导入后设置 `zh.pinyin.dictionary`，会合并到内置
  词库之上。
- 双拼当前只实现自然码；`DoublePinyinScheme` 是独立接口，新增小鹤/微软/搜狗
  只需加一个 scheme 实现和注册项，词库仍按完整拼音存储，互不影响。
- 五笔当前实现 98 版；默认使用内置的 **水杉输入法 98 五笔词库**
  （GPL-3.0 及上游通知，详见 [`data/README.md`](data/README.md)）。
  `WubiVersion` 同样是独立接口，其他版本只需加版本实现和码表。
- `zh.wubi.table` 非空时替换内置五笔词库；自定义码表格式为
  `code<TAB>surface<TAB>weight`。

## 日文

```sh
# 平文式（默认）
cargo run -p miuni-daemon -- --slots ja,ja,ja

# 训令式 / 日本式
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji kunrei
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji nihon

# 汉字候选输出旧字体（kyūjitai）
cargo run -p miuni-daemon -- --slots ja,ja,ja --kyujitai
```

- 输入表同时接受平文式、训令式、日本式的拼写：`shi/si`、`chi/ti`、`tsu/tu`、
  `fu/hu`、`ja/zya` 都可用，切换标准不会让肌肉记忆失效。
- `--kyujitai`（配置 `ja.kyujitai = true`）把日文汉字候选转换成旧字体：
  `広島` → `廣島`、`学校` → `學校`。假名、长音和标点保持原样。
- 小写输出平假名：`kani` → `かに`。
- 按住 Shift 或开启 Caps Lock 输出全角片假名：`KANI` → `カニ`。XKB 在两种
  情况下都上报大写键符，因此不需要额外的协议状态。
- `--no-katakana-shift` 可关闭片假名模式。
- 日文默认使用内置 **Mozc** OSS 全量词典（BSD-3-Clause + IPAdic 等通知），
  因此开箱即做假名 → 汉字转换；`ja.dictionary` 非空时用你自己的导入结果替换。
- 当前仍是逐段/逐词转换，不做假名 → 汉字的整句转换。

## 词典导入

中文和日文词库已经内置，正常安装后不需要再导入。`miuni-dict` 用于更新、
替换或导入自己的数据，默认格式按语言选择：

```sh
# 中文：Rime 风格 YAML（可选，合并到内置词库之上）
cargo run -p miuni-dict-cli -- import -l zh \
  -i zi.dict.yaml -o data/local/zh-wanxiang.tsv

# 日文：Mozc（可选，替换内置 Mozc 词库）
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary00.txt -o data/local/ja-mozc.tsv

# Mozc 的 dictionary00..09 可以直接给目录
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary_oss/ -o data/local/ja-mozc.tsv
```

- `-l zh` 默认 `rime` 格式 + CJK 统一表意文字过滤。
- `-l ja` 默认 `mozc` 格式 + 汉字/假名过滤。
- 也支持 `--format generic-tsv`、`--filter none`。
- 导入结果就是 Miuni 的 TSV：`code<TAB>surface<TAB>weight`。
- 导入器本身不下载数据；内置词库的上游、提交和许可证记录在
  [`data/README.md`](data/README.md)。

在配置文件中覆盖内置词库：

```toml
[zh.pinyin]
# 合并到内置 MIT + 万象拼音词库之上
dictionary = "data/local/zh-wanxiang.tsv"

[zh.wubi]
version = "98"
# 留空 = 内置水杉 98 五笔词库；非空时替换
table = "data/local/my-wubi.tsv"

[ja]
# 非空时替换内置 Mozc 词库；留空 = 内置全量 Mozc
dictionary = "data/local/ja-mozc.tsv"
```

内置 Mozc 词库启用后，小写 romaji 会先转假名再查词典：`kani` → `蟹`（候选里仍保留
`かに`）；按住 Shift/Caps Lock 仍强制输出片假名，不查汉字。

## 个人词库

可以创建多个命名个人词库，分别导入，互不覆盖：

```sh
# 创建
cargo run -p miuni-dict-cli -- user create 工作

# 导入已有 TSV（多个 --input 可合并）
cargo run -p miuni-dict-cli -- user import 工作 -i my-words.tsv -l zh
# 也可以导入 Rime 风格 YAML / Mozc
cargo run -p miuni-dict-cli -- user import 工作 -i zi.dict.yaml -l zh -f rime

# 单条添加
cargo run -p miuni-dict-cli -- user add 工作 nihao 你好

# 查看 / 删除 / 改名 / 删除整个词库
cargo run -p miuni-dict-cli -- user list
cargo run -p miuni-dict-cli -- user delete 工作 你好
cargo run -p miuni-dict-cli -- user rename 工作 新名字
cargo run -p miuni-dict-cli -- user remove 工作
```

每个词库是独立目录：

```text
~/.local/share/miuni/dicts/工作/
  meta.toml   # name / language / priority / enabled
  dict.tsv    # code<TAB>surface<TAB>weight
```

配置：

```toml
[user_dict]
enabled = true
dir = ""              # 留空 = $XDG_DATA_HOME/miuni/dicts
default = "personal"  # 右键操作写入这个词库
```

候选框操作：

- **右键候选词**打开菜单：`删除「词」`、`置顶「词」`。
- 左键候选词直接提交。
- **在候选窗上滚动鼠标滚轮**：上下滚轮逐项移动高亮，左右滚轮不会改变候选。
  指针在候选窗上时滚轮不会传给下面的应用；Wayland 不支持客户端全局抓取指针，
  指针离开候选窗后滚轮仍属于应用。
- 若环境没有把指针事件送给输入法候选窗，可用 `Menu` 键或 `Shift+F10` 打开同一个菜单。
- **系统词库中已有的词不会被删除、也不会被置顶**，会提示“属于系统词库”。
- 删除只影响个人词库；置顶会把当前原始编码和候选词写入 `user_dict.default`，并给最高权重。
- 个人词库会自动热重载；修改或删除文件后，在下一次按键/激活时生效。

## 三语言加权混合

`assembly.mode = "mixed"` 时，1–3 种语言在同一段 preedit 里竞争，权重沿解码代价生效：

```toml
[assembly]
mode = "mixed"
members = ["zh:1.0", "ja:0.8", "en:1.2"]
```

或命令行：

```sh
cargo run -p miuni-daemon -- --mixed zh:1.0,ja:0.8,en:1.2
```

- 成员格式 `language[:weight]`，最多 3 种，不允许重复。
- 权重越大，该语言越容易获胜；`composition.language_weight` 控制权重的整体强度。
- `composition.switch_penalty` 控制同段内切换语言的代价。
- mixed 模式下 Shift 槽位切换被禁用，因为所有成员已经在同一段里参与解码。
- `--assembly slots` 可切回原来的 1+1+1 模式。

## 热重载

默认开启。修改配置文件、拼音/五笔/日文词典或字体后，**下一次按键或重新激活输入框**时自动重载，无需重启：

- 监听：配置文件、`zh.pinyin.dictionary`、`zh.wubi.table`、`ja.dictionary`、`candidates.font`、`candidates.japanese_font`。
- 命令行参数在重载后会重新应用，因此 `--mixed` 等启动参数不会被配置文件意外覆盖。
- 重载时会先提交当前候选，再重建协调器，避免丢字。
- 关闭：`--no-reload` 或配置 `reload.enabled = false`。
- 配置文件在启动时不存在也没关系；它出现后会被热加载。

## U / V 模式

两种临时模式，默认用组合键进入，触发键可改成其他组合或单独按键：

```toml
[modes.u]
enabled = true
trigger = "ctrl+u"   # 也可 alt+u、单独的 u
cjk_only = true

[modes.v]
enabled = true
trigger = "ctrl+v"   # 也可 alt+v、单独的 v
symbols = true
```

- **U 模式**：输入 Unicode 码位。`Ctrl+U` 后输入 `4e00`，候选为 `一`；Space/Enter 提交，Esc 退出，Backspace 删除。
  - `cjk_only = true` 时只接受 CJK 统一表意文字；设为 false 可输入任意 Unicode 字符。
  - 也接受 `u+4e00` 这种写法。
- **V 模式**：数字/日期/时间/符号转换。
  - `123` → `一百二十三` / `壹佰贰拾叁`
  - `123.45` → `一百二十三点四五`
  - `2026-12-13` → `二〇二六年十二月十三日`
  - `12:30` → `十二点三十分`
  - 单个数字 `1`–`9` → 符号组（`v1` 标点、`v3` 数学符号等）
  - Space/Enter 提交，Tab 切换候选，Esc 退出。
- 单独按键触发（例如 `trigger = "u"`）只在组字缓冲为空时生效，避免打断拼音/英文输入；代价是无法在段首直接输入该字母。
- 默认的 `ctrl+u` / `ctrl+v` 会被输入法吞掉；如果与应用快捷键（如粘贴）冲突，改成 `alt+u` / `alt+v` 或单独按键。
- 修改触发键后热重载即生效。

## niri 协议探针

```sh
# 查看当前 Wayland 会话暴露的全局接口
cargo run -p miuni-probe -- --list

# 启动输入法探针，然后焦点移到任意支持 text-input-v3 的输入框
cargo run -p miuni-probe
```

探针会：

1. 绑定 `zwp_input_method_manager_v2`。
2. 创建输入法与 virtual keyboard。
3. 在文本输入激活时请求 keyboard grab。
4. 将物理按键和修饰键原样转发，验证防循环路径。
5. 打印 surrounding text、content type、serial 等状态。

`--once` 在收到第一个完整的激活帧后退出。

## CJK 统一表意文字标准

所有东亚文字模块共用 `miuni-cjk`，只认 Unicode 18.0 的 **CJK 统一表意文字**
区段（`Blocks-18.0.0.txt`）：

- 基本区 `U+4E00–9FFF`，扩展 A–J（含 `2EBF0–2EE5F`、`323B0–3347F`）。
- 兼容表意文字（`F900–FAFF`、`2F800–2FA1F`）不算：它们是统一字的呈现变体。
- 词库导入时逐字校验，非统一表意文字直接丢弃。

因此中文、日文汉字、韩文汉字、越南喃字、方块壮字都走同一张范围表，新增语言
不需要改字符判定。拼音词库已覆盖全部 11 个区段。

## 语言先验基线

```sh
cargo run --release -p miuni-langid-eval
```

评估器会：

1. 对语言池（当前 `zh, ja, en, ko`）每种语言各训练一个 scorer。
2. 对比三档证据：纯 n-gram、加音节表、再加词典。
3. 枚举池中的三选、二选，用同一批 scorer 自由拼装。
4. 输出每键延迟，并验证 `2+1` 与 `1+1+1` 的扁平化等价。

音节表和词典是**片段级**证据，挂在每语言 scorer 上、按格边生效；
字节级先验只负责语言概率。三者叠加后三选宏平均从 82.18% 提升到 87.72%。

拼装是加权组合树：`1`、`1+1`、`2+1`、`1+1+1` 是同一个结构，不枚举组合。
加语言只需加数据和一个 scorer。

结果见 [`docs/langid-backend.md`](docs/langid-backend.md)。先验尚未默认启用到 daemon。

## 配置项

所有可配置项集中在 `miuni-config`，它是配置文件与设置界面的单一来源：

```sh
# 打印全部可设置项（JSON，供前端生成表单）
cargo run -q -p miuni-config --bin miuni-config-schema -- json

# 打印可读的选项表（docs/config.md 就是它生成的）
cargo run -q -p miuni-config --bin miuni-config-schema -- markdown

# 打印当前生效配置
cargo run -q -p miuni-daemon -- --print-config
```

每个选项都带：点分路径、类型、范围、默认值、说明、是否已生效、是否需要重启。
选项表见 [`docs/config.md`](docs/config.md)。

### 配置文件

默认读取 `$MIUNI_CONFIG`，否则 `$XDG_CONFIG_HOME/miuni/config.toml`，否则
`~/.config/miuni/config.toml`。完整示例见 [`config.example.toml`](config.example.toml)：

```sh
# 指定文件
cargo run -p miuni-daemon -- --config ~/.config/miuni/config.toml

# 忽略配置文件，只用默认值
cargo run -p miuni-daemon -- --no-config
```

优先级是 **内置默认值 < 配置文件 < 命令行**。示例：

```toml
schema_version = 5

[slots]
languages = ["zh", "ja", "en"]
bindings = ["shift-tap=cycle"]
shift_tap = "forward"

[assembly]
mode = "mixed"
members = ["zh:1.0", "ja:0.8", "en:1.2"]

[modes.u]
enabled = true
trigger = "ctrl+u"
cjk_only = true

[modes.v]
enabled = true
trigger = "ctrl+v"
symbols = true

[reload]
enabled = true

[zh]
schemes = ["pinyin"]
traditional = true

[zh.pinyin]
double_pinyin = true
double_pinyin_scheme = "ziranma"
dictionary = "data/local/zh-wanxiang.tsv"

[ja]
katakana_on_shift = true
kyujitai = true
dictionary = "data/local/ja-mozc.tsv"

[ja.romaji]
standard = "hepburn"

[user_dict]
enabled = true
dir = ""
default = "personal"

[candidates]
font = ""
japanese_font = ""

[popup]
theme = "auto"
corner_radius = 16
background = "0x00000000"
selected = "0x00000000"
```

候选窗按 Material 3 绘制：浅色/深色配色、圆角面板与选中 pill。浅色模式的重点色为
`#66CCFF`，其余颜色使用与之匹配的冷色表面。候选窗按显示器缩放比渲染（1.25/1.5/2x
等分数缩放下也会用更高分辨率的缓冲，再通过 `set_buffer_scale` 呈现），字体不会发虚。
`theme = "auto"` 跟随桌面（GTK 设置、GNOME color-scheme 或 freedesktop portal；也可用
`MIUNI_POPUP_THEME=light|dark` 覆盖）；颜色留 `0x00000000` 时使用主题颜色。

未知键、未知 section、类型错误和未知枚举值会让启动失败；路径字段支持 `~/`。

运行时也可以通过相同的键覆盖，例如：

```sh
cargo run -p miuni-daemon -- --slots zh,ja,en --shift-tap swallow
```

## workspace

```text
crates/miuni-core       共享类型
crates/miuni-module    输入方案模块接口、格边、LanguagePrior
crates/miuni-lattice   多语言 top-K 格解码
crates/miuni-cjk       CJK 统一表意文字区段（Unicode 18.0）
crates/miuni-dict      TSV 码表/词库、前缀查询、CJK 过滤
crates/miuni-english   英文补全模块
crates/miuni-pinyin    中文全拼与双拼（自然码）
crates/miuni-wubi      中文五笔引擎（98 版）
crates/miuni-romaji    日文罗马字 → 假名/片假名
crates/miuni-variant   汉字变体：简体 ↔ 繁体、日文旧字体
crates/miuni-engine    组字协调器
crates/miuni-langid    CPU n-gram 语言先验与合成数据
crates/miuni-config    可配置项的单一来源、校验与 schema 导出
crates/miuni-ui        候选 popup 渲染（ASCII 位图 + 中/日分字体 CJK）
crates/miuni-protocol  直接 Wayland 协议绑定
apps/miuni-probe       niri/Wayland 协议探针
apps/miuni-daemon      standalone 输入法
apps/miuni-dict        词典导入 CLI（Rime 风格 YAML / Mozc / 通用 TSV）
apps/miuni-keytest     低层 virtual-keyboard 测试工具
apps/miuni-langid-eval 语言先验准确率与延迟评估
data/                  可再分发的词典数据与许可证
tools/                 码表导入脚本
```

协议 XML 来自 wlroots，仅作为协议规范使用，来源与许可见
[`protocols/README.md`](protocols/README.md)。
