# Miuni

> **Early test build, almost unusable.** Miuni exists to demonstrate modular
> mixed input: Chinese, Japanese and English modules plus their dictionaries
> compete and jointly segment inside one preedit. Most workflows are still rough,
> so it is **not recommended as a daily input method**. Target environment is
> Wayland + niri only; ARM64 builds are untested on real hardware.

A Rust Wayland input method that does not depend on the IBus, Fcitx, or Rime runtimes.

Current stage: **English, Chinese full Pinyin / Ziran double Pinyin, the Wubi 98 engine, Japanese romaji and Mozc dictionary conversion, Simplified/Traditional Chinese conversion, Japanese kyūjitai, per-language fonts for Chinese/Japanese candidates, three-language weighted mixing, config/dictionary hot reload, U/V temporary modes, and multiple user dictionaries with the candidate menu are all wired in**. Chinese ships with the MIT base lexicon plus Wanxiang Pinyin, Wubi uses the bundled Shuishan Wubi 98 dictionary by default, and Japanese ships with the full Mozc dictionary, all distributed with the app.

## Decisions

- Target compositor: niri.
- Wayland input method protocol: `input-method-unstable-v2`.
- US keyboard layout.
- Initial languages: Chinese, Japanese, English.
- Chinese: Ziran double Pinyin, Wubi 86.
- Japanese: romaji; kana keyboard layouts are not supported.
- Mixing: joint segmentation within a single preedit.
- Dictionaries: permissive licenses preferred, with upstream, commit and license
  recorded per source; Chinese defaults to Wanxiang Pinyin (CC BY 4.0), Wubi to
  Shuishan's Wubi 98 dictionary (GPL-3.0 plus upstream notices), and Japanese to
  Mozc, with a generic importer as well.

See [`docs/design.md`](docs/design.md) for the full architecture.

## Build and Test

```sh
cargo test --workspace
cargo check --workspace
```

## Settings Frontend

A GTK4 + libadwaita graphical config/user-dictionary frontend. Wayland only, with
responsive adaptations for niri's tiling layout:

```sh
cargo run -p miuni-settings
```

- Pages: Overview, Language, Chinese, Japanese, Input Mode, Candidates & Colors, User Dictionaries, Advanced.
- Saving writes back to `miuni/config.toml`, and the daemon hot-reloads it on the next key press.
- The design is documented in [`docs/settings-frontend.md`](docs/settings-frontend.md);
  test results, screenshots, and the self-check list are in
  [`docs/settings-frontend-verification.md`](docs/settings-frontend-verification.md).
- After editing `.blp`, run `tools/regenerate-settings-ui.sh` to sync
  `resources/ui-prebuilt` (machines without blueprint-compiler fall back to this copy).

## Running standalone

```sh
cargo run -p miuni-daemon
```

The default slots are `zh,ja,en`, cycled with a Shift tap. Chinese defaults to full Pinyin; Japanese defaults to Hepburn romanization.

Debug options:

```sh
# 打印按键、keysym、候选 popup 和提交信息
cargo run -p miuni-daemon -- --verbose

# 激活时按当前槽位注入示例组字（zh=nihao, ja=kani, en=hel）
cargo run -p miuni-daemon -- --demo
```

Then move focus to any input field that supports `text-input-v3`:

- Letters: compose and show candidates.
- `Space`: commit the current candidate; unknown input is committed verbatim.
- `Tab`: cycle through candidates.
- `1`–`9`: select the corresponding candidate and commit it.
- `Enter`: commit the raw input.
- `Esc`: cancel the current composition.
- `Backspace`: delete raw characters; passes through when the buffer is empty.
- `Ctrl` / `Alt` / `Super` combinations: passed through.
- Password/sensitive fields: composition, candidates, and learning are disabled; key presses are passed through only.

> **Run only one input method.** If fcitx5/ibus is also auto-started, niri tells Miuni
> `input method unavailable` and Miuni exits, which looks like "the keyboard does not
> work at all". Stop it first, e.g. `pkill -x fcitx5`. Miuni does not hard-code a
> 108-key US layout: it reads the XKB keymap niri sends, and logs
> `keymap ready: layouts [English (US)]` so the active layout is visible.

The candidate window uses niri's native input-method popup and does not depend on GTK/Qt. Candidates pick a font per language: Chinese uses the **bundled MiSans Medium** (`candidates.font`) and Japanese uses the **bundled Noto Sans CJK JP** (`candidates.japanese_font`), so the same Unicode character is never confused when the Chinese and Japanese glyph standards differ. Characters missing from MiSans/Noto fall back per glyph to the bundled **Lorchin Sans (落尘无衬) P0/P2** fonts instead of rendering blank. All font files are compiled into the daemon binary, so no system fonts are looked up at startup; they can still be overridden with `--font PATH` / `--ja-font PATH` or config keys. Only if the bundled fonts fail to resolve does it fall back to the ASCII bitmap font.

## 1+1+1 Mode

Three independent single-language slots, switched by key press, with no mixing:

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

- Triggers: `shift-tap`, `ctrl+space`, `alt+1`, etc.; modifier keys must match exactly.
- Actions: `cycle`, `toggle:0,2`, `activate:1`.
- Slot languages are customizable and may repeat.
- When switching slots, the candidate currently selected in the list (default: #1) is committed first, then the slot switches; with no candidates, the raw input is committed.
- The composition buffer is cleared after switching.

Two ways to handle a Shift tap (advanced settings):

```sh
# 默认：立即转发 Shift，零延迟；应用可能看到一次空按
miuni-daemon --slots zh,ja,en --shift-tap forward

# 完全吞掉单击；代价是 Shift 组合键有延迟
miuni-daemon --slots zh,ja,en --shift-tap swallow
```

## Chinese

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

- The bundled MIT base lexicon has 72,994 lines (single-character readings and 20,000
  high-frequency words); it is merged with about 1.73 million lines of the Wanxiang
  Pinyin core lexicon, covering all CJK Unified Ideograph blocks of Unicode 18.0.
- `--traditional` (config `zh.traditional = true`) converts Chinese candidates to Traditional Chinese.
  Words in the bundled lexicon are converted whole (`头发` → `頭髮`, `干净` → `乾淨`); anything not
  in the lexicon falls back to a per-character table. The OpenCC tables are bundled with the project, so there is no runtime OpenCC dependency.
- Chinese uses the bundled **Wanxiang Pinyin** core lexicon by default (CC BY 4.0,
  attributed to amzxyz; see [`data/README.md`](data/README.md) for source and
  conversion). To update or extend it, import with `miuni-dict import -l zh` and set
  `zh.pinyin.dictionary`; it is merged on top of the bundled lexicon.
- Double Pinyin currently implements only Ziranma; `DoublePinyinScheme` is a standalone interface —
  adding Xiaohe/Microsoft/Sogou only needs a new scheme implementation and a registration entry; the lexicon stays full-Pinyin, so the two do not interfere.
- Wubi currently implements the 98 version; by default it uses the
  bundled **Shuishan Wubi 98 dictionary** (GPL-3.0 plus upstream notices; see
  [`data/README.md`](data/README.md)). `WubiVersion` is likewise a standalone interface,
  so other versions only need a version implementation and a code table.
- A non-empty `zh.wubi.table` replaces the bundled Wubi dictionary; custom tables use
  `code<TAB>surface<TAB>weight`.

## Japanese

```sh
# 平文式（默认）
cargo run -p miuni-daemon -- --slots ja,ja,ja

# 训令式 / 日本式
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji kunrei
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji nihon

# 汉字候选输出旧字体（kyūjitai）
cargo run -p miuni-daemon -- --slots ja,ja,ja --kyujitai
```

- The input table accepts Hepburn, Kunrei-shiki, and Nihon-shiki spellings alike: `shi/si`,
  `chi/ti`, `tsu/tu`, `fu/hu`, and `ja/zya` all work, so switching standards never breaks your muscle memory.
- `--kyujitai` (config `ja.kyujitai = true`) converts Japanese kanji candidates to old-style forms:
  `広島` → `廣島`, `学校` → `學校`. Kana, long vowel marks, and punctuation stay unchanged.
- Lowercase output produces hiragana: `kani` → `かに`.
- Holding Shift or enabling Caps Lock outputs full-width katakana: `KANI` → `カニ`. XKB reports
  an uppercase keysym in both cases, so no extra protocol state is needed.
- `--no-katakana-shift` turns off katakana mode.
- Japanese uses the bundled full **Mozc** OSS dictionary by default (BSD-3-Clause plus
  IPAdic and other notices), so kana → kanji conversion works out of the box.
  A non-empty `ja.dictionary` replaces it with your own import.
- Conversion is still segment/word based; whole-sentence kana → kanji conversion is not
  implemented yet.

## Dictionary Import

Chinese and Japanese dictionaries are already bundled, so a normal install needs no
import. `miuni-dict` is for updating, replacing or importing your own data; the default
format is chosen per language:

```sh
# Chinese: Rime-style YAML (optional, merged on top of the bundled lexicon)
cargo run -p miuni-dict-cli -- import -l zh \
  -i zi.dict.yaml -o data/local/zh-wanxiang.tsv

# Japanese: Mozc (optional, replaces the bundled Mozc lexicon)
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary00.txt -o data/local/ja-mozc.tsv

# Mozc dictionary00..09 can be passed as a directory
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary_oss/ -o data/local/ja-mozc.tsv
```

- `-l zh` defaults to the `rime` format plus a CJK Unified Ideograph filter.
- `-l ja` defaults to the `mozc` format plus a kanji/kana filter.
- `--format generic-tsv` and `--filter none` are also supported.
- The import result is Miuni's TSV: `code<TAB>surface<TAB>weight`.
- The importer itself downloads nothing; the bundled data's upstream, commit and
  licenses are recorded in [`data/README.md`](data/README.md).

Override the bundled dictionaries in the config file:

```toml
[zh.pinyin]
# merged on top of the bundled MIT + Wanxiang Pinyin lexicon
dictionary = "data/local/zh-wanxiang.tsv"

[zh.wubi]
version = "98"
# empty = bundled Shuishan Wubi 98 dictionary; non-empty replaces it
table = "data/local/my-wubi.tsv"

[ja]
# non-empty replaces the bundled Mozc lexicon; empty = bundled full Mozc
dictionary = "data/local/ja-mozc.tsv"
```

With the bundled Mozc lexicon, lowercase romaji is first converted to kana and then looked up: `kani` → `蟹` (`かに` is still kept among the candidates);
holding Shift/Caps Lock still forces katakana output and skips the kanji lookup.

## User Dictionaries

You can create multiple named user dictionaries, import into them separately, and they never overwrite each other:

```sh
# 创建
cargo run -p miuni-dict-cli -- user create 工作

# 导入已有 TSV（多个 --input 可合并）
cargo run -p miuni-dict-cli -- user import 工作 -i my-words.tsv -l zh
# Rime-style YAML / Mozc can also be imported
cargo run -p miuni-dict-cli -- user import 工作 -i zi.dict.yaml -l zh -f rime

# 单条添加
cargo run -p miuni-dict-cli -- user add 工作 nihao 你好

# 查看 / 删除 / 改名 / 删除整个词库
cargo run -p miuni-dict-cli -- user list
cargo run -p miuni-dict-cli -- user delete 工作 你好
cargo run -p miuni-dict-cli -- user rename 工作 新名字
cargo run -p miuni-dict-cli -- user remove 工作
```

Each dictionary is a standalone directory:

```text
~/.local/share/miuni/dicts/工作/
  meta.toml   # name / language / priority / enabled
  dict.tsv    # code<TAB>surface<TAB>weight
```

Configuration:

```toml
[user_dict]
enabled = true
dir = ""              # 留空 = $XDG_DATA_HOME/miuni/dicts
default = "personal"  # 右键操作写入这个词库
```

Candidate list operations:

- **Right-clicking a candidate** opens a menu: `删除「词」`, `置顶「词」`.
- Left-clicking a candidate commits it directly.
- **Scroll the mouse wheel over the candidate window** to move the highlight row
  by row; the horizontal wheel never changes the selection. While the pointer
  is over the popup the wheel does not reach the application underneath.
  Wayland does not let a client capture the pointer globally, so once the
  pointer leaves the popup the wheel belongs to the application again.
- If your environment does not deliver pointer events to the input method's candidate window, press `Menu` or `Shift+F10` to open the same menu.
- **Words already in the system dictionary are neither deleted nor pinned**; a message notes that they "belong to the system dictionary".
- Deletion only affects user dictionaries; pinning writes the current raw code and candidate word to `user_dict.default` and gives it the highest weight.
- User dictionaries hot-reload automatically; after editing or deleting a file, the change takes effect on the next key press/activation.

## Three-Language Weighted Mixing

With `assembly.mode = "mixed"`, 1–3 languages compete within the same preedit segment, and the weights take effect along the decoding costs:

```toml
[assembly]
mode = "mixed"
members = ["zh:1.0", "ja:0.8", "en:1.2"]
```

Or on the command line:

```sh
cargo run -p miuni-daemon -- --mixed zh:1.0,ja:0.8,en:1.2
```

- Member format is `language[:weight]`, up to 3 members, no duplicates allowed.
- The higher the weight, the more likely that language wins; `composition.language_weight` controls the overall strength of the weights.
- `composition.switch_penalty` controls the cost of switching languages within a segment.
- In mixed mode, Shift slot switching is disabled, because all members already take part in decoding within the same segment.
- `--assembly slots` switches back to the original 1+1+1 mode.

## Hot Reload

Enabled by default. After you edit the config file, the Pinyin/Wubi/Japanese dictionaries, or the fonts, everything is **reloaded automatically on the next key press or when the input field is reactivated**, with no restart needed:

- Watches: the config file, `zh.pinyin.dictionary`, `zh.wubi.table`, `ja.dictionary`, `candidates.font`, `candidates.japanese_font`.
- Command-line arguments are re-applied after a reload, so startup options like `--mixed` are not accidentally overridden by the config file.
- On reload, the current candidate is committed first and then the coordinator is rebuilt, so no characters are lost.
- Disable with `--no-reload` or the config key `reload.enabled = false`.
- It is fine if the config file does not exist at startup; it will be hot-loaded once it appears.

## U / V Modes

Two temporary modes, entered with a key combo by default; the trigger can be changed to another combo or to a standalone key:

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

- **U mode**: enter a Unicode code point. After `Ctrl+U`, type `4e00` and the candidate is `一`; Space/Enter commits, Esc exits, Backspace deletes.
  - With `cjk_only = true` only CJK Unified Ideographs are accepted; set it to false to enter any Unicode character.
  - The `u+4e00` spelling is also accepted.
- **V mode**: number/date/time/symbol conversion.
  - `123` → `一百二十三` / `壹佰贰拾叁`
  - `123.45` → `一百二十三点四五`
  - `2026-12-13` → `二〇二六年十二月十三日`
  - `12:30` → `十二点三十分`
  - A single digit `1`–`9` → symbol groups (`v1` punctuation, `v3` math symbols, etc.)
  - Space/Enter commits, Tab cycles candidates, Esc exits.
- A standalone-key trigger (e.g. `trigger = "u"`) only takes effect when the composition buffer is empty, so it does not interrupt Pinyin/English input; the trade-off is that you cannot type that letter directly at the start of a segment.
- The default `ctrl+u` / `ctrl+v` are swallowed by the input method; if they clash with an application shortcut (such as paste), change them to `alt+u` / `alt+v` or to a standalone key.
- Changing the trigger takes effect via hot reload.

## niri Protocol Probe

```sh
# 查看当前 Wayland 会话暴露的全局接口
cargo run -p miuni-probe -- --list

# 启动输入法探针，然后焦点移到任意支持 text-input-v3 的输入框
cargo run -p miuni-probe
```

The probe will:

1. Bind `zwp_input_method_manager_v2`.
2. Create the input method and a virtual keyboard.
3. Request a keyboard grab while text input is active.
4. Forward physical keys and modifiers verbatim, verifying the anti-loop path.
5. Print state such as surrounding text, content type, and serial.

`--once` exits after receiving the first complete activation frame.

## CJK Unified Ideograph Criteria

All East Asian script modules share `miuni-cjk`, which recognizes only the **CJK Unified Ideograph**
blocks of Unicode 18.0 (`Blocks-18.0.0.txt`):

- The BMP block `U+4E00–9FFF` plus Extensions A–J (including `2EBF0–2EE5F` and `323B0–3347F`).
- Compatibility Ideographs (`F900–FAFF`, `2F800–2FA1F`) are excluded: they are presentation variants of unified characters.
- Every character is validated during dictionary import; anything that is not a unified ideograph is discarded.

So Chinese, Japanese kanji, Korean hanja, Vietnamese Chữ Nôm, and Square Zhuang all go through the same
range table, and adding a language requires no change to character classification. The Pinyin lexicon already covers all 11 blocks.

## Language Prior Baseline

```sh
cargo run --release -p miuni-langid-eval
```

The evaluator will:

1. Train one scorer per language in the language pool (currently `zh, ja, en, ko`).
2. Compare three tiers of evidence: plain n-grams, plus the syllable table, plus the dictionary.
3. Enumerate three-way and two-way choices from the pool, freely assembling them from the same set of scorers.
4. Output per-key latency and verify the flattening equivalence of `2+1` and `1+1+1`.

The syllable table and dictionary are **segment-level** evidence, attached to each language's scorer and
effective along lattice edges; the byte-level prior only supplies language probability. With all three combined, the three-way macro average rises from 82.18% to 87.72%.

Assembly is a weighted composition tree: `1`, `1+1`, `2+1`, and `1+1+1` are the same structure;
combinations are not enumerated. Adding a language only needs data and one scorer.

See [`docs/langid-backend.md`](docs/langid-backend.md) for results. The prior is not yet enabled in the daemon by default.

## Configuration Options

All configurable options live in `miuni-config`, the single source of truth for the config file and the settings UI:

```sh
# 打印全部可设置项（JSON，供前端生成表单）
cargo run -q -p miuni-config --bin miuni-config-schema -- json

# 打印可读的选项表（docs/config.md 就是它生成的）
cargo run -q -p miuni-config --bin miuni-config-schema -- markdown

# 打印当前生效配置
cargo run -q -p miuni-daemon -- --print-config
```

Every option carries: dotted path, type, range, default value, description, whether it is already in effect, and whether a restart is required.
See [`docs/config.md`](docs/config.md) for the option table.

### Config File

By default it reads `$MIUNI_CONFIG`, otherwise `$XDG_CONFIG_HOME/miuni/config.toml`, otherwise
`~/.config/miuni/config.toml`. See [`config.example.toml`](config.example.toml) for a complete example:

```sh
# 指定文件
cargo run -p miuni-daemon -- --config ~/.config/miuni/config.toml

# 忽略配置文件，只用默认值
cargo run -p miuni-daemon -- --no-config
```

Precedence is **built-in defaults < config file < command line**. Example:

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

The candidate popup is drawn in Material 3: light/dark palettes, a rounded panel,
and a tonal pill for the selected row. The light theme's accent is `#66CCFF`,
with the remaining surface colours tuned to match. The popup renders at the
display's scale (including fractional 1.25/1.5x): a higher-resolution buffer is
presented with `set_buffer_scale`, so text stays sharp. `theme = "auto"` follows
the desktop (GTK settings, the GNOME `color-scheme` key, or the freedesktop
portal; `MIUNI_POPUP_THEME=light|dark` overrides it). Leaving a colour at
`0x00000000` uses the theme colour.

Unknown keys, unknown sections, type errors, and unknown enum values make startup fail; path fields support `~/`.

The same keys can also override things at runtime, for example:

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

The protocol XML comes from wlroots and is used solely as the protocol specification; its source
and license are documented in [`protocols/README.md`](protocols/README.md).
