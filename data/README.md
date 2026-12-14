# 数据目录

这里只放**可再分发**的词典与规则数据。所有第三方数据都保留原始许可证全文，
并记录来源、版本和生成方式。运行时不依赖任何现有输入法。

字体目录是例外说明：MiSans 允许嵌入软件使用，但单独再分发字体文件前需要
确认小米的许可条款；详见 `fonts/README.md`。

字体：

- `fonts/MiSans-Medium.ttf`：中文/兜底候选字体。
- `fonts/NotoSansCJKjp-Regular.otf`：日文候选字体（Noto Sans CJK JP）。
- 两者由 `miuni-ui` 用 `include_bytes!` 编译进守护进程，详见
  [`fonts/README.md`](fonts/README.md) 与 `licenses/`。

词典导入对用户开放：

- 中文默认 **Rime**（`*.dict.yaml`）。
- 日文默认 **Mozc**（`dictionary*.txt`）。
- 也支持 Miuni 通用 TSV。

```sh
# Rime -> 中文
cargo run -p miuni-dict-cli -- import -l zh \
  -i luna_pinyin.dict.yaml -o data/local/zh-rime.tsv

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

## 日文：Mozc 导入

推荐源是 [google/mozc](https://github.com/google/mozc) 的
`src/data/dictionary_oss/dictionary00.txt` 等文件（BSD-3-Clause，保留 IPAdic
等通知）。格式为：

```text
reading<TAB>lid<TAB>rid<TAB>cost<TAB>surface
かに	1	1	100	蟹
```

导入后是 Miuni TSV，`weight = 1_000_000 - cost`，因此 Mozc 中更常用的词权重更高：

```sh
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary_oss/ -o data/local/ja-mozc.tsv
```

运行时通过 `ja.dictionary` 指向该文件。词典键是平假名读音，候选是汉字/假名；
按住 Shift 或 Caps Lock 时不查词典，直接输出片假名。

## 五笔：不内置码表

新世纪版五笔码表的版权属于王码公司，上游明确“所有权利保留、禁止商用”，
与 Miuni 的 MIT/Apache-2.0 不兼容，因此仓库**不附带**任何五笔码表。

引擎和数据格式已经实现，加载任意符合下面格式的码表即可：

```sh
tools/import_wubi06.py --output data/local/wubi-new-century.tsv
cargo run -p miuni-daemon -- --zh-scheme wubi \
  --wubi-table data/local/wubi-new-century.tsv
```

`import_wubi06.py` 从 [CNMan/UnicodeCJK-WuBi06](https://github.com/CNMan/UnicodeCJK-WuBi06)
导入单字全码，覆盖 Unicode 18.0 的全部 CJK 统一表意文字区段。该脚本只是
下载/转换工具，是否使用请自行确认上游许可；商用需要向王码公司取得授权。
`data/local/` 已被 `.gitignore` 忽略。脚本会用 `data/zh-pinyin.tsv` 的频率给
码表排序，让常用字排在生僻字前面。

如果你有自有的、许可清晰的码表，直接写成同样的 TSV 即可：

```text
code<TAB>surface<TAB>weight
ggll	一	1
sgh	丁	1
```

## 字体

候选字体已经内置，不再依赖系统查找：

- `fonts/MiSans-Medium.ttf`：中文（也是其他文字的兜底）
- `fonts/NotoSansCJKjp-Regular.otf`：日文（Noto Sans CJK JP 单字面）

`miuni-ui` 用 `include_bytes!` 把它们编进守护进程。覆盖顺序：

1. `candidates.font` / `candidates.japanese_font`
2. `MIUNI_FONT` / `MIUNI_JA_FONT` 或 `--font` / `--ja-font`
3. 内置字体
4. 系统常见字体路径（仅作兜底）

字体文件与许可证见 [`fonts/README.md`](fonts/README.md)。
内置字体解析失败时才退回 ASCII 位图字体。
