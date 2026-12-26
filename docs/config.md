# Miuni 配置项

由 `miuni-config` 生成（schema v6）。路径即配置文件与前端使用的键。

## profiles

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `profiles.bindings` | string[] | `ctrl+space=cycle` | 已生效 | 否 | 模式 1/2/3 切换按键，格式 trigger=action，默认 Ctrl+Space 循环切换 |
| `profiles.1.kind` | enum(1+1|1+1+1|2+1|mixed) | `1+1+1` | 已生效 | 否 | 模式 1 类型：1+1 双语言混合、1+1+1 三单语言槽位、2+1 双语言混合+单语言、mixed 三语言加权混合 |
| `profiles.1.languages` | string[] | `zh:1.0,ja:0.8,en:1.2` | 已生效 | 否 | 模式 1 的语言与权重（language[:weight]） |
| `profiles.2.kind` | enum(1+1|1+1+1|2+1|mixed) | `2+1` | 已生效 | 否 | 模式 2 类型：1+1、1+1+1、2+1 或 mixed |
| `profiles.2.languages` | string[] | `zh:1.0,en:1.2,ja:0.8` | 已生效 | 否 | 模式 2 的语言与权重（language[:weight]） |
| `profiles.3.kind` | enum(1+1|1+1+1|2+1|mixed) | `mixed` | 已生效 | 否 | 模式 3 类型：1+1、1+1+1、2+1 或 mixed |
| `profiles.3.languages` | string[] | `zh:1.0,ja:0.8,en:1.2` | 已生效 | 否 | 模式 3 的语言与权重（language[:weight]） |

## slots

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `slots.bindings` | string[] | `shift-tap=cycle` | 已生效 | 否 | 模式内部槽位切换按键，格式 trigger=action，例如 shift-tap=cycle、ctrl+space=toggle:0,2 |
| `slots.shift_tap` | enum(forward|swallow) | `forward` | 已生效 | 否 | Shift 单击处理：forward 立即转发；swallow 完全吞掉但组合键有延迟 |

## modes

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `modes.u.enabled` | bool | `true` | 已生效 | 是 | 启用 U 模式（Unicode 码位输入） |
| `modes.u.trigger` | string | `enter+u` | 已生效 | 是 | U 模式触发键，例如 enter+u、ctrl+u、alt+u 或单独的 u |
| `modes.u.cjk_only` | bool | `true` | 已生效 | 是 | U 模式只接受 CJK 统一表意文字，拒绝其他 Unicode 字符 |
| `modes.v.enabled` | bool | `true` | 已生效 | 是 | 启用 V 模式（数字/日期/时间/符号转换） |
| `modes.v.trigger` | string | `enter+v` | 已生效 | 是 | V 模式触发键，例如 enter+v、ctrl+v、alt+v 或单独的 v |
| `modes.v.symbols` | bool | `true` | 已生效 | 是 | V 模式输入单个数字 1–9 时显示符号组 |

## anti_mistouch

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `anti_mistouch.enabled` | bool | `true` | 已生效 | 否 | 防误触：开启后长按数字或字母键不会连续输入（仅适用于数字和字母） |

## zh

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `zh.schemes` | string[] | `pinyin` | 已生效 | 是 | 启用的中文方案：pinyin、wubi，可同时启用 |
| `zh.traditional` | bool | `false` | 已生效 | 否 | 把中文候选转换成繁体中文（词语级优先，单字回退） |
| `zh.pinyin.double_pinyin` | bool | `false` | 已生效 | 是 | 双拼开关；关闭时为全拼 |
| `zh.pinyin.double_pinyin_scheme` | enum(ziranma) | `ziranma` | 已生效 | 是 | 双拼方案；当前只实现自然码 |
| `zh.pinyin.dictionary` | string | `` | 已生效 | 是 | 额外的拼音 TSV 词库路径；留空使用随应用安装的 MIT + 万象拼音词库，同名条目覆盖默认词库 |
| `zh.wubi.version` | enum(98) | `98` | 已生效 | 是 | 五笔版本；当前实现 98 版 |
| `zh.wubi.table` | string | `` | 已生效 | 是 | 五笔 98 TSV 码表路径；留空使用随应用安装的水杉输入法 98 五笔词库 |

## ja

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `ja.romaji.standard` | enum(hepburn|kunrei|nihon) | `hepburn` | 已生效 | 是 | 罗马字标准；输入同时兼容平文式、训令式、日本式拼写 |
| `ja.katakana_on_shift` | bool | `true` | 已生效 | 是 | 大写锁定或按住 Shift 时输出全角片假名 |
| `ja.kyujitai` | bool | `false` | 已生效 | 否 | 把日文汉字候选转换成旧字体（kyūjitai），例如 広 → 廣 |
| `ja.dictionary` | string | `` | 已生效 | 是 | Mozc TSV 日语词典路径（假名读音 → 汉字/假名）；留空使用随应用安装的全量 Mozc 词库 |

## user_dict

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `user_dict.enabled` | bool | `true` | 已生效 | 是 | 启用个人词库；候选框右键可删除或置顶个人词条 |
| `user_dict.dir` | string | `` | 已生效 | 是 | 个人词库根目录；留空为 $XDG_DATA_HOME/miuni/dicts |
| `user_dict.default` | string | `personal` | 已生效 | 是 | 右键操作写入的个人词库名称 |

## composition

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `composition.max_candidates` | int 1..1024 | `256` | 已生效 | 否 | 格解码产生的候选数量上限；按 candidates.page_size 翻页，调大可翻更长的候选列表 |
| `composition.language_weight` | float 0..10 | `1` | 已生效 | 否 | 语言权重先验的强度 |
| `composition.switch_penalty` | float 0..10 | `0.15` | 已生效 | 否 | 同一段组字内切换语言的代价；越大越倾向单一语言 |
| `composition.partial_penalty` | float 0..10 | `0.75` | 已生效 | 否 | 末尾仍是半成品的额外代价 |
| `composition.prior_weight` | float 0..10 | `1` | 已生效 | 否 | 学习型逐字节语言先验的权重；0 表示关闭 |
| `composition.span_evidence_weight` | float 0..10 | `1` | 已生效 | 否 | 音节表/词典片段证据的权重；0 表示关闭 |

## candidates

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `candidates.page_size` | int 1..10 | `5` | 已生效 | 否 | 候选窗口每页显示数量 |
| `candidates.font` | string | `` | 已生效 | 是 | 中文字体路径（也是其他文字的兜底）；留空使用随应用安装的 MiSans Medium，缺字回退到落尘无衬 |
| `candidates.japanese_font` | string | `` | 已生效 | 是 | 日文字体路径；留空使用随应用安装的 Noto Sans CJK JP，缺字回退到落尘无衬 |

## popup

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `popup.theme` | enum(auto|light|dark) | `auto` | 已生效 | 否 | 深色/浅色主题：auto 跟随桌面，或强制 light / dark |
| `popup.char_width` | int 6..32 | `12` | 已生效 | 否 | 候选窗口字符步进宽度（像素） |
| `popup.line_height` | int 12..64 | `22` | 已生效 | 否 | 候选行高（像素） |
| `popup.max_width` | int 120..2048 | `640` | 已生效 | 否 | 候选窗口最大宽度（像素） |
| `popup.padding` | int 0..32 | `8` | 已生效 | 否 | 候选窗口内边距（像素） |
| `popup.corner_radius` | int 0..32 | `16` | 已生效 | 否 | Material 3 候选面板圆角半径（像素） |
| `popup.background` | color 0xAARRGGBB | `0x00000000` | 已生效 | 否 | 候选窗口背景色覆盖，0xAARRGGBB；0 跟随主题 |
| `popup.border` | color 0xAARRGGBB | `0x00000000` | 已生效 | 否 | 候选窗口边框色覆盖，0xAARRGGBB；0 跟随主题 |
| `popup.selected` | color 0xAARRGGBB | `0x00000000` | 已生效 | 否 | 选中行背景色覆盖，0xAARRGGBB；0 跟随主题 |
| `popup.text` | color 0xAARRGGBB | `0x00000000` | 已生效 | 否 | 候选文本颜色覆盖，0xAARRGGBB；0 跟随主题 |

## reload

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `reload.enabled` | bool | `true` | 已生效 | 否 | 配置文件或词典变化后，在下次按键/激活时热重载 |

## debug

| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `debug.verbose` | bool | `false` | 已生效 | 是 | 把按键、候选、提交信息打印到 stderr |
| `debug.demo` | bool | `false` | 已生效 | 是 | 激活时注入示例组字，用于协议自检 |

## 配置文件

默认路径：`$MIUNI_CONFIG`，否则 `$XDG_CONFIG_HOME/miuni/config.toml`，否则 `~/.config/miuni/config.toml`。用 `--config PATH` 指定文件，`--no-config` 忽略配置文件。

优先级：内置默认值 < 配置文件 < 命令行。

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

[anti_mistouch]
enabled = true

[reload]
enabled = true

[candidates]
font = ""               # 留空 = 随应用安装的 MiSans Medium（缺字回退落尘无衬）
japanese_font = ""      # 留空 = 随应用安装的 Noto Sans CJK JP（缺字回退落尘无衬）

[zh]
schemes = ["pinyin"]
traditional = true

[zh.pinyin]
double_pinyin = true
double_pinyin_scheme = "ziranma"
# 留空 = 随应用安装的 MIT + 万象拼音词库；非空时合并覆盖
dictionary = ""

[zh.wubi]
version = "98"
# 留空 = 随应用安装的水杉输入法 98 五笔词库；非空时替换
table = "~/miuni/wubi-98.tsv"

[ja]
katakana_on_shift = true
kyujitai = true
# 留空 = 随应用安装的全量 Mozc 词库；非空时替换
dictionary = ""

[ja.romaji]
standard = "hepburn"

[user_dict]
enabled = true
dir = "~/miuni/dicts"
default = "personal"

[popup]
background = "0xff20242c"
selected = "0xff3b82f6"
```

未知键、未知 section、类型错误和未知枚举值会让启动失败；数值超出范围只报警告。路径字段（`candidates.font`、`candidates.japanese_font`、`zh.pinyin.dictionary`、`zh.wubi.table`、`ja.dictionary`）支持 `~/`。

## 触发布局

`profiles.bindings` 和 `slots.bindings` 都使用 `trigger=action`：

- trigger: `shift-tap`，或 `ctrl+space` / `alt+1` 这类精确修饰键和弦
- action: `cycle`、`toggle:N,M`、`activate:N`
- `profiles.bindings` 默认 `ctrl+space=cycle`，在模式 1/2/3 之间切换；`slots.bindings` 负责 1+1+1 / 2+1 模式内部的槽位切换，1+1 与 mixed 模式下忽略。
