# Miuni

[English](README.md) | [日本語](README.jp.md)

一个不依赖 IBus、Fcitx、Rime 运行时的 Rust Wayland 输入法项目。

支持中文、日文、英文模块；三种可自定义输入模式通过 `Ctrl+Space` 切换（`1+1`、`1+1+1`、`2+1` 与加权 `mixed`）；中文全拼/自然码双拼/五笔 98、日文罗马字与 Mozc 词典转换、中文简繁转换、日文旧字体、中/日分字体候选、方向键候选翻页与选词、长按退格连续删除、防误触（默认开启，长按数字或字母不连续输入）、配置/词典热重载、U/V 临时模式、多个人词库与候选菜单以及 GTK4/libadwaita 设置前端。目标环境为 Wayland + niri，并内置 XIM 服务适配 XWayland 应用（纯 Wayland 下无额外开销，可用 `--no-xwayland` 关闭）。

中文默认使用随应用安装的 MIT 基础词库与万象拼音词库，五笔默认使用随应用安装的水杉输入法 98 五笔词库，日文默认使用随应用安装的全量 Mozc 词典。安装包会把这些字体和词库放进系统数据目录，守护进程安装后自动作为默认数据加载，不编译进二进制。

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
- 概览页顶部的“启用 Miuni 输入法”图形开关会立即启动/停止 `miuni-daemon`；安装包带有 systemd 用户服务 `miuni-daemon.service` 时，启用开关还会持久化到后续登录（没有 systemd 时回退为写入 XDG 自启动项）。
- 安装包会把 `miuni-settings` 及其桌面入口、图标与输入法一起装进 `/usr/share/applications`，在应用菜单中显示为“Miuni 设置”。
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

默认模式 1 为 `1+1+1`（`zh`、`ja`、`en`，Shift 单击轮换内部槽位）；`Ctrl+Space` 在模式 1/2/3 之间切换。中文默认全拼，日文默认平文式罗马字。

调试选项：

```sh
# 打印按键、keysym、候选 popup 和提交信息
cargo run -p miuni-daemon -- --verbose

# 激活时按当前槽位注入示例组字（zh=nihao, ja=kani, en=hel）
cargo run -p miuni-daemon -- --demo

# 禁用 XIM（XWayland 应用支持），或指定 XIM 服务器名
cargo run -p miuni-daemon -- --no-xwayland
cargo run -p miuni-daemon -- --xim-name miuni
# 可选：自动为 Steam 游戏写入完全禁用 XIM 的启动选项（默认关闭）
cargo run -p miuni-daemon -- --steam-auto-config
```

然后焦点移到任意支持 `text-input-v3` 的输入框：

- 字母：组字并显示候选。
- `Space`：提交当前候选；未知输入提交原文。
- `↑` / `↓`：在当前页候选之间移动选中项。
- `←` / `→`：向前/向后翻页（每页数量由 `candidates.page_size` 控制，默认 5）。
- `Tab`：轮换候选。
- `1`–`9`：选择当前页对应编号的候选并提交。
- `Enter`：提交原始输入。
- `Esc`：取消当前组字。
- `Backspace`：删除原始字符；长按连续删除，缓冲区为空时透传到应用继续连续删除。
- `Ctrl` / `Alt` / `Super` 组合键：透传。
- 密码/敏感字段：禁用组字、候选和学习，仅透传按键。

> **只保留一个输入法。** 系统若还自动启动了 fcitx5/ibus，niri 会让 Miuni 收到
> `input method unavailable` 后退出，看起来就是“完全无法输入”。启动前先停止它们，
> 例如 `pkill -x fcitx5`。Miuni 不在代码里硬编码 108 键美式键盘，而是读取 niri
> 下发的 XKB keymap；启动后日志会打印 `keymap ready: layouts [English (US)]`，
> 可用来确认当前布局。

### XWayland / XIM 应用

Miuni 内置基于 XIM 协议的 XWayland 适配，不依赖 fcitx/ibus 守护进程。守护进程检测到 `DISPLAY` 时会在 X11 中注册 `@server=miuni`；纯 Wayland 会话（未设置 `DISPLAY`）不会创建 X11 连接，保持零额外开销。X11 socket 直接并入主循环的 `poll()`，不新增线程或轮询定时器；XIM 候选窗按需懒创建，Wayland 输入路径不增加逐键开销。

X11 应用通过 XIM 接入 Miuni，但 `XMODIFIERS=@im=miuni` 和 `GTK_IM_MODULE=xim` **只应逐应用设置给需要 XIM 的 XWayland 程序**，不要全局导出（不要写进 niri 的 `environment` 块或 `environment.d`）：Wine/Proton 等 X11 游戏会继承 `XMODIFIERS`，并且整个游戏窗口只维护一个聚焦的输入上下文，于是任何按键都会送给输入法，在非输入框也弹出候选窗。`GTK_IM_MODULE=xim` 也不能全局设置，否则原生 GTK3 Wayland 应用会改用 XIM 而失去 text-input-v3：

```sh
# 仅 XWayland GTK3/CEF 应用，例如 Steam
XMODIFIERS=@im=miuni GTK_IM_MODULE=xim steam
```

- 支持 XIM 的客户端可直接使用，例如 GTK3、Xlib 程序和 Electron/Chromium；Qt5/Qt6 已移除 XIM 前端，不在此列。
- XIM 路径默认对每个聚焦 IC 保持**透传**，普通按键、修饰键和游戏快捷键原样交给程序，不进入组字也不弹候选。客户端上报真实文本光标锚点（`SetIcValues` 的 spot/area），或使用 Position/Area 输入样式时自动开启组字；Wine/Proton 这类整个窗口共用一个 IC、且不上报光标的应用，在输入框内用 **Super+Space** 手动开关当前聚焦 IC 的输入，离开焦点或 reset 后自动恢复透传。Super+Space 本身被完全吞掉，不会漏成单独 Super 键。原生 Wayland 输入不受影响。
- 原生 Wayland 应用（例如 Qt6 的微信、原生 GTK3/CEF 游戏）走 `text-input-v3`，不需要设置上述变量。
- Steam 等 XWayland GTK/CEF 应用可用桌面入口或启动包装脚本单独带上两个变量。XIM 默认透传后，从 Steam 启动的游戏即使继承 `XMODIFIERS` 也不会在非输入框唤起输入法，因此**不需要**再批量禁用游戏 XIM。仍可选择启用 `--steam-auto-config` 或 `MIUNI_STEAM_AUTO_CONFIG=1`：它会扫描 Steam 库和 `localconfig.vdf`，为已安装及之后新安装的游戏幂等追加 `XMODIFIERS=@im=none %command%`（保留其他启动参数和其他 `XMODIFIERS=` 设置，Steam 运行时不改文件，手动删除不写回，状态存于 `~/.local/state/miuni/steam-auto-config.state`）；`--no-steam-auto-config` / `MIUNI_NO_STEAM_AUTO_CONFIG=1` 可强制关闭。启用该选项会完全禁用对应游戏的 XIM，游戏内聊天框也无法使用 Miuni，需要时删除该游戏的该启动选项即可。
- XIM 候选窗使用 XWayland 内的 override-redirect 窗口，复用候选主题与中/日字体，在 Position/Nothing 风格下同时绘制 preedit，支持鼠标点选、右键菜单与滚轮。
- X11 连接断开（如 XWayland 重启）后会自动退避重连；若同名 XIM 服务器已被其他输入法占用，Miuni 不会抢占。
- `--xim-name NAME` 或 `MIUNI_XIM_NAME` 可修改服务器名（客户端 `XMODIFIERS=@im=NAME` 需一致）；`--no-xwayland` 或 `MIUNI_NO_XWAYLAND=1` 可完全禁用 XIM。

候选窗口使用 niri 原生 input-method popup，不依赖 GTK/Qt。候选按语言选择字体：中文默认使用**随应用安装的 MiSans Medium**（`candidates.font`），日文默认使用**随应用安装的 Noto Sans CJK JP**（`candidates.japanese_font`），这样同一个 Unicode 字在中日字形标准不同时不会混淆。MiSans 或 Noto 缺少的汉字会逐字回退到**随应用安装的落尘无衬（Lorchin Sans）P0/P2**，不再显示为空白。字体文件作为安装包数据文件安装到 `/usr/share/fonts/miuni/`，不编译进守护进程；配置项留空时会自动找到这些默认字体。仍可用 `--font PATH` / `--ja-font PATH`、`MIUNI_FONT_DIR` 或配置项覆盖；找不到任何可用字体时才退回 ASCII 位图字体。

词库同样作为数据文件安装到 `/usr/share/miuni/dicts/`（源码运行时使用 `data/`）。`zh.pinyin.dictionary`、`zh.wubi.table`、`ja.dictionary` 留空时会自动加载安装好的默认词库，不需要手动指定路径；可用 `MIUNI_DATA_DIR` 指向其他数据目录。

## 输入模式

Miuni 提供三种可自定义输入模式，按 **Ctrl+Space** 在模式 1 → 2 → 3 之间循环切换。每种模式在 `config.toml` 的 `[profiles.1]`、`[profiles.2]`、`[profiles.3]` 中配置，也可在设置前端修改：

| 类型 | 行为 |
| --- | --- |
| `1+1` | 两种语言在同一段组字内混合；需要恰好 2 种不同语言。 |
| `1+1+1` | 三个独立单语言槽位；内部 `slots.bindings` 切换槽位（默认 Shift 单击）。语言允许重复。 |
| `2+1` | 前两种语言混合 + 第三种单语言；内部 `slots.bindings` 在混合对/单独语言之间切换（默认 Shift 单击）。 |
| `mixed` | 最多 3 种语言加权混合输入。 |

默认配置：

```toml
[slots]
bindings = ["shift-tap=cycle"]
shift_tap = "forward"

[profiles]
bindings = ["ctrl+space=cycle"]

[profiles.1]
kind = "1+1+1"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[profiles.2]
kind = "2+1"
languages = ["zh:1.0", "en:1.2", "ja:0.8"]   # 中英混合，Shift 切到日文

[profiles.3]
kind = "mixed"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]
```

- `languages` 使用 `language[:weight]`；权重作用于 `mixed`、`1+1` 以及 `2+1` 的混合对。
- 切换模式或内部槽位时先提交候选框当前选中候选（无候选则提交原始输入），再清空组字缓冲。
- `1+1` 与 `mixed` 模式没有内部槽位，`slots.bindings` 在这些模式下忽略。
- `profiles.bindings` 默认 `ctrl+space=cycle`；`slots.bindings` 默认 `shift-tap=cycle`。
- 触发写法：`shift-tap`、`ctrl+space`、`alt+1` 等（修饰键需完全匹配）；动作：`cycle`、`toggle:N,M`、`activate:N`。
- Shift 单击处理方式：`slots.shift_tap = "forward"`（立即转发、零延迟）或 `"swallow"`（完全吞掉单击，组合键有轻微延迟）。
- 命令行可配置模式 1：`--assembly 1+1|1+1+1|2+1|mixed`、`--slots zh,en,ja`、`--mixed zh:1.0,en:1.2`、`--mode-binding ...`、`--slot-binding ...`。

## 中文

```sh
# 全拼（默认）
cargo run -p miuni-daemon -- --zh-scheme pinyin

# 自然码双拼
cargo run -p miuni-daemon -- --zh-scheme pinyin --double-pinyin
cargo run -p miuni-daemon -- --zh-scheme pinyin --shuangpin ziranma

# 五笔 98（默认使用随应用安装的水杉 98 五笔词库）
cargo run -p miuni-daemon -- --zh-scheme wubi

# 拼音和五笔同时参与同一段组字
cargo run -p miuni-daemon -- --zh-scheme pinyin+wubi

# 使用自定义五笔码表替换默认词库
cargo run -p miuni-daemon -- --zh-scheme wubi \
  --wubi-table data/local/my-wubi.tsv

# 候选输出繁体中文
cargo run -p miuni-daemon -- --traditional
```

- 全拼词库随应用安装 MIT 基础词库 72,994 行（单字读音 + 20,000 条高频词），并合并
  万象拼音核心词库 173 万行；覆盖 Unicode 18.0 全部 CJK 统一表意文字区段。
- `--traditional`（配置 `zh.traditional = true`）把中文候选转换成繁体中文。
  词库中的词语按整词转换（`头发` → `頭髮`、`干净` → `乾淨`），词库外的
  单字和词语回退到逐字表；转换表来自 OpenCC，随项目内置，运行时不依赖 OpenCC。
- 中文默认使用随应用安装的 **万象拼音** 核心词库（CC BY 4.0，署名 amzxyz，来源与转换
  方式见 [`data/README.md`](data/README.md)）。需要更新或追加时，用
  `miuni-dict import -l zh` 导入后设置 `zh.pinyin.dictionary`，会合并到默认
  词库之上。
- 双拼当前只实现自然码；`DoublePinyinScheme` 是独立接口，新增小鹤/微软/搜狗
  只需加一个 scheme 实现和注册项，词库仍按完整拼音存储，互不影响。
- 五笔当前实现 98 版；默认使用随应用安装的 **水杉输入法 98 五笔词库**
  （GPL-3.0 及上游通知，详见 [`data/README.md`](data/README.md)）。
  `WubiVersion` 同样是独立接口，其他版本只需加版本实现和码表。
- `zh.wubi.table` 非空时替换默认五笔词库；自定义码表格式为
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
- 日文默认使用随应用安装的 **Mozc** OSS 全量词典（BSD-3-Clause + IPAdic 等通知），
  因此开箱即做假名 → 汉字转换；`ja.dictionary` 非空时用你自己的导入结果替换。
- 当前仍是逐段/逐词转换，不做假名 → 汉字的整句转换。

## 词典导入

中文和日文词库会随安装包自动安装并作为默认词库，正常安装后不需要再导入，也不用在配置里填写路径。`miuni-dict` 用于更新、替换或导入自己的数据，默认格式按语言选择：

```sh
# 中文：Rime 风格 YAML（可选，合并到默认词库之上）
cargo run -p miuni-dict-cli -- import -l zh \
  -i zi.dict.yaml -o data/local/zh-wanxiang.tsv

# 日文：Mozc（可选，替换默认 Mozc 词库）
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
- 导入器本身不下载数据；默认词库的上游、提交和许可证记录在
  [`data/README.md`](data/README.md)。

在配置文件中覆盖默认词库：

```toml
[zh.pinyin]
# 合并到随应用安装的 MIT + 万象拼音词库之上
dictionary = "data/local/zh-wanxiang.tsv"

[zh.wubi]
version = "98"
# 留空 = 随应用安装的水杉 98 五笔词库；非空时替换
table = "data/local/my-wubi.tsv"

[ja]
# 非空时替换默认 Mozc 词库；留空 = 随应用安装的全量 Mozc
dictionary = "data/local/ja-mozc.tsv"
```

默认 Mozc 词库启用后，小写 romaji 会先转假名再查词典：`kani` → `蟹`（候选里仍保留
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

## 各模式细节

- **`1+1`**：两种语言在同一段 preedit 内混合解码。示例：`kind = "1+1"`、`languages = ["zh:1.0", "en:1.2"]`。
- **`1+1+1`**：三种语言是独立单语言槽位，`Shift`（或自定义 `slots.bindings`）轮换，不混合。
- **`2+1`**：前两种语言混合解码（例如中文 + 英文），第三种是单独语言，`Shift` 在混合对和单独语言间切换；逻辑槽位 `0` 为混合对，`1` 为单独语言。
- **`mixed`**：最多 3 种不同的加权语言在同一段 preedit 内竞争；`composition.language_weight` 控制权重整体强度，`composition.switch_penalty` 控制同段内切换语言的代价。

每种模式的语言和权重都可自定义；`Ctrl+Space` 循环切换模式 1/2/3（可通过 `profiles.bindings` 修改）。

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
trigger = "enter+u"   # 也可 ctrl+u、alt+u、单独的 u
cjk_only = true

[modes.v]
enabled = true
trigger = "enter+v"   # 也可 ctrl+v、alt+v、单独的 v
symbols = true
```

- **U 模式**：输入 Unicode 码位。按住 `Enter` 再按 `U`，然后输入 `4e00`，候选为 `一`；Space/Enter 提交，Esc 退出，Backspace 删除。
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
- 默认的 `enter+u` / `enter+v` 组合会在输入法激活时被吞掉（按住 Enter 再按 U/V，不会向应用提交 Enter）；也可改成 `ctrl+u` / `ctrl+v`、`alt+u` / `alt+v` 或单独按键。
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
schema_version = 6

[slots]
bindings = ["shift-tap=cycle"]
shift_tap = "forward"

[profiles]
bindings = ["ctrl+space=cycle"]

[profiles.1]
kind = "1+1+1"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[profiles.2]
kind = "2+1"
languages = ["zh:1.0", "en:1.2", "ja:0.8"]

[profiles.3]
kind = "mixed"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[modes.u]
enabled = true
trigger = "enter+u"
cjk_only = true

[modes.v]
enabled = true
trigger = "enter+v"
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
crates/miuni-data      运行时定位随应用安装的词库与字体文件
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
crates/miuni-xim       内置 XIM 服务器与 XWayland 候选窗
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
