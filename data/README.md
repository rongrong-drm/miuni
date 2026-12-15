# 数据目录

这里只放**可再分发**的词典与规则数据。所有第三方数据都保留原始许可证全文，
并记录来源、版本和生成方式。运行时不依赖任何现有输入法。

中文、五笔 98 和日文的主词库随发行包一起安装到 `/usr/share/miuni/dicts/`（源码运行时使用本目录 `data/`），守护进程默认自动加载，不需要用户先导入，也不需要在配置里填写路径。词库不会被编译进守护进程二进制。

运行时数据查找顺序（`miuni-data`）：

1. 环境变量 `MIUNI_DATA_DIR`（词库）与 `MIUNI_FONT_DIR`（字体）；
2. 用户目录 `$XDG_DATA_HOME`（默认 `~/.local/share`）下的 `miuni/dicts`、`miuni/fonts` 与 `fonts/miuni`；
3. `$XDG_DATA_DIRS` 下的 `miuni/dicts`、`miuni/data`、`miuni/fonts` 与标准 `fonts/miuni`；
4. 安装包路径 `/usr/share/miuni/dicts/`、`/usr/share/fonts/miuni/`（以及 `/usr/local/share` 对应目录）；
5. 源码目录：当前目录或其祖先、可执行文件祖先中的 `data/` 与 `data/fonts/`（供 `cargo run` 与测试使用）。

以下表格列出主要数据文件：

| 文件 | 内容 | 上游 | 许可证 |
| --- | --- | --- | --- |
| `zh-pinyin.tsv` | 拼音单字与常用词基础词库 | pinyin-data / phrase-pinyin-data / jieba | MIT |
| `zh-wanxiang.tsv` | 万象拼音核心词库（七份词表合并） | [rime-wanxiang-data](https://github.com/amzxyz/rime-wanxiang-data) | CC BY 4.0（署名 amzxyz / 万象拼音） |
| `wubi-shuishan.tsv` | 水杉输入法 98 五笔词库 | [msime-dictionary](https://github.com/metasequoiaime/msime-dictionary) | GPL-3.0 及上游通知（见 `licenses/shuishan-wubi-NOTICE.txt`） |
| `ja-mozc.tsv` | 日文假名 → 汉字/假名候选 | [Mozc OSS dictionary](https://github.com/google/mozc/tree/master/src/data/dictionary_oss) | BSD-3-Clause + IPAdic/ICOT/Okinawa 通知 |

`zh-wanxiang.tsv`、`wubi-shuishan.tsv` 与 `ja-mozc.tsv` 由
`tools/build_bundled_dicts.sh` 从固定上游提交下载并转换。Wanxiang 的署名、改动说明
和 CC BY 4.0 全文在 `licenses/wanxiang-NOTICE.txt`、`licenses/wanxiang-CC-BY-4.0.txt`；
Shuishan 五笔的上游原文件保存在 `upstream/shuishan-wubi/`，许可与通知在
`licenses/shuishan-wubi-*.txt`；Mozc 的完整通知在
`licenses/mozc-dictionary-NOTICE.txt`。

这些第三方数据按各自许可证分发，不改变 Miuni 代码本身的 MIT / Apache-2.0 许可。
二进制发行包同时携带 `licenses/`、`upstream/shuishan-wubi/`（上游源文件）和
`build_bundled_dicts.sh`（生成脚本），保留署名、改动说明和许可证全文，并把词库安装到
`/usr/share/miuni/dicts/`、字体安装到 `/usr/share/fonts/miuni/`。

字体目录是例外说明：MiSans 允许嵌入软件使用，但单独再分发字体文件前需要
确认小米的许可条款；详见 `fonts/README.md`。

字体：

- `fonts/MiSans-Medium.ttf`：中文/兜底候选字体。
- `fonts/NotoSansCJKjp-Regular.otf`：日文候选字体（Noto Sans CJK JP）。
- `fonts/LorchinSansP0_merge_glyphs.ttf`、`fonts/LorchinSansP2_merge_glyphs.ttf`：主字体缺字时的回退字体。
- 字体文件随安装包安装到 `/usr/share/fonts/miuni/`，由 `miuni-ui` 在运行时读取，不编译进二进制。详见
  [`fonts/README.md`](fonts/README.md) 与 `licenses/`。

默认词库仍可被用户自己的数据覆盖或追加：

- 中文：`zh.pinyin.dictionary` 会合并到默认的 MIT + 万象拼音词库之上，同名条目覆盖。
- 五笔：`zh.wubi.table` 留空时使用安装的水杉 98 五笔词库，非空时替换为自定义码表。
- 日文：`ja.dictionary` 非空时替换安装的 Mozc 词库。
- 各语言都支持 Miuni 通用 TSV；导入器支持 Rime 风格 YAML（`*.dict.yaml`）与
  Mozc（`dictionary*.txt`）。

```sh
# Rime 风格词表 -> 中文（用于更新或追加）
cargo run -p miuni-dict-cli -- import -l zh \
  -i zi.dict.yaml -o data/local/zh-wanxiang.tsv

# Mozc -> 日文（目录会按文件名顺序读取）
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary_oss/ -o data/local/ja-mozc.tsv
```

导入器只做格式转换和字符过滤，不下载数据；是否可再分发由上游许可证决定。
`data/local/` 已被 `.gitignore` 忽略。

## 拼音：`zh-pinyin.tsv`

格式：

```text
code<TAB>surface<TAB>weight
wo	我	328841
```

- `code`：无调、无空格的拼音；`ü` 写作 `v`。多音字按多个读音各一行。
- `surface`：提交文本，只包含 CJK 统一表意文字（含全部扩展区）。
- `weight`：词频，用于候选排序。越高越靠前。

生成来源（均为 MIT）：

| 来源 | 用途 | 许可证 |
| --- | --- | --- |
| [mozillazg/pinyin-data](https://github.com/mozillazg/pinyin-data) | 单字读音，覆盖全部 CJK 区段 | MIT |
| [mozillazg/phrase-pinyin-data](https://github.com/mozillazg/phrase-pinyin-data) | 词语拼音 | MIT |
| [fxsjy/jieba](https://github.com/fxsjy/jieba) `dict.txt` | 词频排序 | MIT |

许可证全文在 `licenses/`。生成过程：

1. 读取 `pinyin-data` 的 `U+XXXX: 读音`，去掉声调，`ü -> v`。
2. 读取 `phrase-pinyin-data` 的 `词语: 音节`，拼接成完整拼音。
3. 用 jieba 词频作为 weight；未命中的条目 weight = 1。
4. 只保留 CJK 统一表意文字；全部单字保留，词语取词频最高的 20000 条。

当前共 72,994 行、423 个音节。用 `tools/build_pinyin.py` 可重新生成：

```sh
tools/build_pinyin.py                       # 下载并重建 data/zh-pinyin.tsv
tools/build_pinyin.py --input-dir DIR       # 使用本地副本
```

字符判定覆盖全部 11 个区段，但上游 `pinyin-data`/Unihan 尚未给 Unicode 18.0
新增的扩展 J 提供读音，所以扩展 J 暂时没有拼音条目；有读音数据后重新生成即可，
模块和范围表不用改。

## 默认万象拼音词库：`zh-wanxiang.tsv`

中文候选默认合并两层词库：

1. `zh-pinyin.tsv`：MIT 许可的单字与高频词基础词库，补齐扩展区读音与基础覆盖；
2. `zh-wanxiang.tsv`：万象拼音（Wanxiang Pinyin）核心词库，CC BY 4.0。

两层从安装的数据文件读取，在内存里合并，不写回同一个文件，因此许可证保持独立。重复的
`code + surface` 保留较高 weight，让万象的词频参与排序，同时基础词库继续兜底
扩展区和未收录读音。`zh.pinyin.dictionary` 指向的额外词库最后合并并覆盖同名条目。

上游固定为 [amzxyz/rime-wanxiang-data](https://github.com/amzxyz/rime-wanxiang-data)
`wanxiang` 分支 commit `f9aca0d3e2c578fc1d471454d6ff06832f124e55`
（2026-12-13），使用默认方案 `wanxiang.dict.yaml` 导入的七份词库：

- `dicts/zi.dict.yaml`（字表）
- `dicts/jichu.dict.yaml`（基础词库）
- `dicts/cuoyin.dict.yaml`（错音错字）
- `dicts/duoyin.dict.yaml`（兼容词库）
- `dicts/diming.dict.yaml`（地名）
- `dicts/mingren.dict.yaml`（名人）
- `dicts/yiren.dict.yaml`（艺人）

署名作者 amzxyz，数据源自万象词库（amzxyz/RIME-LMDG），按
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 许可分发；署名、来源、
改动说明与许可证全文见 `licenses/wanxiang-NOTICE.txt` 和
`licenses/wanxiang-CC-BY-4.0.txt`。转换过程：

1. 修正上游 `jichu.dict.yaml` 第 1555279 行一处畸形权重 `10s` → `10`；
2. 用 `miuni-dict import -l zh` 去掉声调、拼接音节并转成 TSV；
3. 合并重复的 `code + surface` 取最大 weight，只保留 CJK 统一表意文字。

重新生成：

```sh
tools/build_bundled_dicts.sh
```

脚本会构建 `miuni-dict`，下载固定提交的上游文件并重写
`data/zh-wanxiang.tsv`、`data/wubi-shuishan.tsv`、`data/ja-mozc.tsv` 和
`data/upstream/shuishan-wubi/`。需要 `curl`、Python 3 和 Rust 工具链。

## 汉字变体：`zh-hans-hant.tsv`、`ja-shinjitai-kyujitai.tsv`

两个表都是 `source<TAB>target`，运行时按最长匹配替换，未命中的字符原样保留：

- `zh-hans-hant.tsv`：简体中文 → 繁体中文。单字来自 OpenCC `s2t`；词语来自
  `zh-pinyin.tsv` 的全部 surface，用 OpenCC 整词转换，解决 `头发` → `頭髮`
  这类多对一问题（只做逐字转换会得到 `頭發`）。
- `ja-shinjitai-kyujitai.tsv`：日文新字体 → 旧字体。单字来自
  `JPShinjitaiCharacters`，词语来自 `JPShinjitaiPhrases`，后者解决 `弁`
  这类一字多形：`弁護士` → `辯護士`、`花弁` → `花瓣`。例如 `広` → `廣`、
  `学` → `學`、`鉄` → `鐵`；假名和标点不在表内。

两者来自 [OpenCC](https://github.com/BYVoid/OpenCC) 1.4.2，Apache-2.0，
许可证全文在 `licenses/opencc-APACHE-2.0.txt`。用 `tools/build_variants.py`
可重新生成（需要 Python `opencc` 包；日文词语表默认从 OpenCC 源码下载）：

```sh
tools/build_variants.py          # 重写两个表
tools/build_variants.py --check  # 只检查表是否需要更新
# 离线时使用本地 JPShinjitaiPhrases.txt
tools/build_variants.py --opencc-phrases /path/to/JPShinjitaiPhrases.txt
```

## 个人词库

个人词库放在 `~/.local/share/miuni/dicts/`（可用 `$MIUNI_USER_DICT_DIR` 或
`[user_dict].dir` 改），每个词库一个子目录：

```text
personal/
  meta.toml
  dict.tsv
```

用 CLI 管理：

```sh
miuni-dict user create 工作
miuni-dict user import 工作 -i my-words.tsv -l zh
miuni-dict user list
miuni-dict user delete 工作 你好
miuni-dict user rename 工作 新名字
```

`dict.tsv` 仍是 `code<TAB>surface<TAB>weight`。加载时个人词条权重会整体提升，
优先于系统词库；右键“置顶”会写入最高权重。候选框右键删除只会修改个人词库；
如果同一个词也在系统词库中，则拒绝删除和置顶。

## 日文：`ja-mozc.tsv`

日文默认使用随应用安装的 [google/mozc](https://github.com/google/mozc)
`src/data/dictionary_oss/dictionary00.txt` 到 `dictionary09.txt` 全量数据
（commit `40437a0731f6b358a5478b74f346e8c121c37342`）。上游格式为：

```text
reading<TAB>lid<TAB>rid<TAB>cost<TAB>surface
かに	1	1	100	蟹
```

导入后是 Miuni TSV，`weight = 1_000_000 - cost`，因此 Mozc 中更常用的词权重更高。
默认文件约 107 万行、41MB；daemon 首次构建日文模块时解析一次并常驻。
`ja.dictionary` 留空时使用安装的词库，非空时用自己的导入结果替换它：

```sh
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary_oss/ -o data/local/ja-mozc.tsv
```

词典键是平假名读音，候选是汉字/假名；按住 Shift 或 Caps Lock 时不查词典，
直接输出片假名。Mozc 本体是 BSD-3-Clause，词典数据另含 IPAdic、ICOT 和
Okinawa 词典的通知，全文在 `licenses/mozc-*.txt`。

## 默认水杉 98 五笔词库：`wubi-shuishan.tsv`

五笔默认（`zh.wubi.version = "98"`、`zh.wubi.table = ""`）使用随应用安装的水杉输入法
98 版五笔词库。上游固定为
[metasequoiaime/msime-dictionary](https://github.com/metasequoiaime/msime-dictionary)
commit `864af0c905534cedc4643e21c9f7f69c085d0499`，使用其中三份文件：

- `sources/wubi/wubi98.txt`：来自
  [yanhuacuo/98wubi-tables](https://github.com/yanhuacuo/98wubi-tables) commit
  `6b8b6fb9d3c34e0d5e3b17211e1f1c100e7eb697` 的
  `98五笔含词表-【单义】.txt`（UTF-16LE 带 BOM、无权重），Unlicense；
- `sources/wubi/wubi98-fcitx.txt`：来自
  [fcitx/fcitx5-table-extra](https://github.com/fcitx/fcitx5-table-extra) commit
  `dbc7154a7f0b9fc04313160ae8066ed4d8cbc446` 的 `tables/wubi98.txt`，
  GPL-3.0-or-later；
- `sources/wubi/wubi98-supplement.txt`：水杉生成的 98 五笔词组表，按其文件头
  列出的上游项目（rime-ice、98 五笔表、Fcitx5 table-extra、jidian 86、区划表、
  人工词条等）以 GPL-3.0 与 Apache-2.0 / Unlicense / WTFPL 等许可组合；完整
  来源和通知见 `licenses/shuishan-wubi-NOTICE.txt`。

转换由 `tools/import_shuishan_wubi.py` 完成，复现水杉构建器的 98 版表结构：
`wubi98.txt` 按文件顺序保留同码先后并给 10 的倍数权重；`wubi98-fcitx.txt` 中
主表没有的 `(code, surface)` 以权重 1 追加；最后并入
`wubi98-supplement.txt` 的词组；所有候选过滤为 CJK 基本区汉字，重复的
`code + surface` 取最大 weight。合并结果写入 `data/wubi-shuishan.tsv`
（约 74.4 万行、14MB）。未修改的三份上游文件保存在
`data/upstream/shuishan-wubi/`，许可证与通知在
`licenses/shuishan-wubi-GPL-3.0.txt`、`licenses/shuishan-wubi-APACHE-2.0.txt`、
`licenses/shuishan-wubi-UNLICENSE.txt`、`licenses/shuishan-wubi-NOTICE.txt`。

`zh.wubi.table` 非空时替换默认词库。自定义码表直接写成同样的 TSV 即可：

```text
code<TAB>surface<TAB>weight
ggll	一	1
sgh	丁	1
```

## 字体

候选字体随安装包安装到 `/usr/share/fonts/miuni/`，配置项留空时会自动作为默认字体使用，不再只依赖系统通用字体查找：

- `fonts/MiSans-Medium.ttf`：中文主字体（也是其他文字的兜底）
- `fonts/LorchinSansP0_merge_glyphs.ttf`、`fonts/LorchinSansP2_merge_glyphs.ttf`：
  落尘无衬（Lorchin Sans）P0/P2，MiSans/Noto 缺字时的回退字体，覆盖
  CJK 扩展 A–J 等全部 Unicode 汉字区段（WTFPL）
- `fonts/NotoSansCJKjp-Regular.otf`：日文（Noto Sans CJK JP 单字面）

`miuni-ui` 在运行时按 `miuni-data::font_path` 读取这些文件，不使用 `include_bytes!`。覆盖顺序：

1. `candidates.font` / `candidates.japanese_font`
2. `MIUNI_FONT` / `MIUNI_JA_FONT` 或 `--font` / `--ja-font`
3. 随应用安装的默认字体（`MIUNI_FONT_DIR` 可覆盖目录）
4. 系统常见字体路径（仅作兜底）

字体文件与许可证见 [`fonts/README.md`](fonts/README.md)。
找不到任何可用字体或解析失败时才退回 ASCII 位图字体。
